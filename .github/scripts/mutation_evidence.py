#!/usr/bin/env python3
"""Hosted Linux mutation observations. Only the union may judge a whole crate (#1112)."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

import mutants
from mutation_inputs import digests

ROOT = Path(mutants.ROOT)
TOOLS = {"platform": "linux-x86_64", "rust": "1.98.0", "zig": "0.16.0",
         "cargo-mutants": "27.1.0", "jobs": 4, "property-seeds": 2,
         # Bump when the run, cap or retry protocol changes, not for judgment.
         "execution": 1, "retry-jobs": mutants.RETRY_JOBS}
SHARDS = 4
# Run 51939794116: a quarter of the engine alone took up to 149 min;
# grammar up to 137 min, syntax over 52. Don't stack those on one runner.
HEAVY = {"strop-engine", "strop-grammar", "strop-syntax"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def plan(packages, requested):
    names = set(requested or packages)
    require(names and names <= packages.keys(), f"unknown or empty selection: {names - packages.keys()}")
    groups = {}
    for name in sorted(names):
        groups.setdefault(name if name in HEAVY else "other", []).append(name)
    return [{"lane": lane, "part": i, "packages": " ".join(group)}
            for lane, group in groups.items() for i in range(SHARDS)]


def selection(names):
    """Bind the full, unsharded listing, not just the number of results."""
    return hashlib.sha256(json.dumps(sorted(names)).encode()).hexdigest()


def compiler_rejection(path):
    # #952: cargo-mutants calls *any* failed build Unviable. Require a
    # diagnostic from rustc, not just cargo's 'could not compile' wrapper.
    log = re.sub(r"\x1b\[[0-9;]*m", "", path.read_text(errors="replace"))
    # Match the diagnostic, not e.g. libc::SIGKILL in the supervisor diff.
    if re.search(r"No space left on device|out of memory|signal: 9, SIGKILL|internal compiler error|"
                 r"failed to (?:download|fetch|write)|linking with .* failed", log, re.I):
        return False
    # Keep this positive: numbered diagnostics also include corrupt metadata
    # (E0786). Review a new class before counting it as a source rejection.
    source_errors = {"E0061", "E0271", "E0277", "E0282", "E0308", "E0368", "E0369",
                     "E0433", "E0599", "E0658", "E0790"}
    found = False
    for code, message in re.findall(r"^error(?:\[([^]]+)\])?: (.*)", log, re.M):
        if not code and message.startswith("could not compile `"):
            continue
        if code not in source_errors and (code or not message.startswith((
                "expected one of ", "this arithmetic operation will overflow",
                "`<` is interpreted as a start of generic arguments", "invalid const generic expression",
                "this operation will panic at runtime", "`Default` is not yet stable as a const trait"))):
            return False
        found = True
    return found


def compact(name, original, settled, out, listed):
    records = []
    for first, row in zip(original, settled, strict=True):
        retry = first["summary"] == "Timeout" and (
            listed.get(mutants.key_of(first["scenario"])) or {}).get("kind") != "timeout"
        if retry:
            require(row is not first, f"{name}: missing timeout retry: {first['scenario']}")
        folder = out / (name + "-retry" if retry else name) / "mutants.out"
        if row["scenario"] == "Baseline":
            require(row["summary"] == "Success", f"{name}: baseline failed")
            continue
        case = row["scenario"]["Mutant"]
        require(case["package"] == name, f"{name}: foreign outcome")
        if row["summary"] == "Unviable":
            path = folder / row["log_path"]
            require(compiler_rejection(path), f"{name}: suspect build failure in {path}: {case['name']}")
        row, = mutants.account_capped_timeouts([row], listed, folder)
        key = {k: case[k] for k in ("name", "file", "package")}
        key["function"] = {"function_name": (case.get("function") or {}).get("function_name", "")}
        records.append({"scenario": {"Mutant": key}, "summary": row["summary"]})
    return records


def tool_versions():
    for key, cmd in [("rust", ["rustc", "--version"]), ("zig", [os.environ["ZIG"], "version"]),
                     ("cargo-mutants", ["cargo", "mutants", "--version"])]:
        version = subprocess.check_output(cmd, text=True).split()
        require(TOOLS[key] in version, f"{key}: unexpected version {version}")
    require(os.uname().machine == "x86_64" and sys.platform == "linux", "need x86_64 Linux")
    require(shutil.which("prlimit") and "TAUTEN_MUTANTS_TEST_GIB" not in os.environ
            and "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER" not in os.environ,
            "test memory cap missing or overridden")
    os.environ["STROP_PROPERTY_SEEDS"] = str(TOOLS["property-seeds"])
    os.environ["NO_COLOR"] = "1"  # --list names must match the outcome JSON.


def run_part(args, packages):
    tool_versions()
    listed = mutants.load_list(mutants.LIST)
    args.dir, args.jobs, args.timeout, args.in_diff = str(ROOT), TOOLS["jobs"], None, None
    args.shard = f"{args.part}/{SHARDS}"
    result = {}
    for name in args.packages:
        _, paths = packages[name]
        whole = mutants.list_selection(name, paths, args, os.environ)
        require(whole, f"{name}: no full selection")
        outcomes, elapsed = mutants.run_crate(name, paths, args, args.out)
        if outcomes:
            require(outcomes[0]["scenario"] == "Baseline" and outcomes[0]["summary"] == "Success",
                    f"{name}: missing successful baseline")
        settled, extra = mutants.settle_timeouts(name, paths, args, args.out, outcomes, listed)
        records = compact(name, outcomes, settled, args.out, listed)
        print(f"{name} {args.shard}: {len(records)} outcomes in {elapsed + extra:.0f}s", flush=True)
        result[name] = {"selection": selection(whole), "seconds": elapsed + extra, "outcomes": records}
    args.output.write_text(json.dumps({"commit": head(), "part": args.part, "tools": TOOLS, "crates": result}))


def head():
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()


def validate(name, record):
    names = []
    for row in record["outcomes"]:
        case = row["scenario"]["Mutant"]
        require(case["package"] == name and row["summary"] in
                {"CaughtMutant", "MissedMutant", "Timeout", "Unviable"}, f"{name}: invalid outcome")
        names.append(case["name"])
    require(names and selection(names) == record["selection"], f"{name}: incomplete or duplicate selection")


def combine(parts, wanted, inputs, commit):
    by_crate = {name: {} for name in wanted}
    for part in parts:
        require(part["commit"] == commit and part["tools"] == TOOLS, "different commit or toolchain")
        i = part["part"]
        for name, data in part["crates"].items():
            require(name in by_crate and i in range(SHARDS) and i not in by_crate[name],
                    f"{name}: unexpected or duplicate shard {i}")
            by_crate[name][i] = data
    records = {}
    for name, shards in by_crate.items():
        require(len(shards) == SHARDS, f"{name}: missing shards {sorted(set(range(SHARDS)) - shards.keys())}")
        expected = shards[0]["selection"]
        require(all(s["selection"] == expected for s in shards.values()), f"{name}: inconsistent listing")
        record = {"inputs": inputs[name], "selection": expected,
                  "seconds": sum(s["seconds"] for s in shards.values()),
                  "outcomes": [row for i in range(SHARDS) for row in shards[i]["outcomes"]]}
        validate(name, record)
        records[name] = record
    return {"version": 1, "commit": commit, "tools": TOOLS, "crates": records}


def verdict(records, packages, listed):
    failures = []
    for name in sorted(packages):
        record = records[name]
        validate(name, record)
        line, problems = mutants.judge(name, packages[name][0], record["outcomes"], record["seconds"], listed, True)
        print(line)
        for problem in problems:
            print("  error:", problem)
        if problems:
            failures.append(name)
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["plan", "part", "combine"])
    parser.add_argument("--part", type=int, choices=range(SHARDS))
    parser.add_argument("--out", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    packages = mutants.packages(ROOT)
    args.packages = os.environ.get("PACKAGES", "").split() or sorted(packages)
    jobs = plan(packages, args.packages)
    if args.command == "plan":
        print(json.dumps({"include": jobs}, separators=(",", ":")))
    elif args.command == "part":
        require(args.part is not None, "missing shard number")
        run_part(args, packages)
    else:
        parts = [json.loads(p.read_text()) for p in sorted(args.out.glob("*.json"))]
        wanted = {k: packages[k] for k in args.packages}
        evidence = combine(parts, wanted, digests(ROOT, TOOLS), head())
        args.output.write_text(json.dumps(evidence, separators=(",", ":")))
        return int(bool(verdict(evidence["crates"], wanted, mutants.load_list(mutants.LIST))))
    return 0


if __name__ == "__main__":
    sys.exit(main())
