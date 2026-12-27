#!/usr/bin/env python3
"""Interim mutation lane (#527): cargo-mutants judged per crate by tier policy.

This is the stand-in for `cargo tauten mutants` (tauten-dev/tauten#126, RFC
2026-12-09-test-suite-mutation-policy). The policy shape and the file formats
are the RFC's, so that adopting the command is a swap of this runner (#522):

* `[package.metadata.tauten]` `mutants = "strict" | "ratchet"` opts a crate in
  (the command will default it from `tier`; until then absent means not run),
  and `mutant-paths = [globs]` restricts a crate to those files.
* `tauten-mutants.json` at the workspace root is the list of accepted
  survivors, one entry per mutant key (crate, file, function, mutation, no
  line or column) with a count, a `kind` (`equivalent`, `timeout`, `debt`) and
  a `reason`. A `strict` crate accepts only entries with a reason and a kind
  other than `debt`. A `ratchet` crate may carry `debt`, which only shrinks.

A survivor the list does not accept fails the run. A list entry that no
survivor matches, in a crate the run covered in full, fails it too: the list
must shrink in the same change. An unlisted timeout fails. A crate for which
no mutant was selected is reported `not run` and is never reported clean.

Exit 0 every judged crate meets its policy; 1 a problem; 2 could not run.
"""
import argparse
import collections
import json
import os
import re
import shutil
import subprocess
import sys
import time
import tomllib

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LIST = os.path.join(ROOT, "tauten-mutants.json")
POLICIES = ("strict", "ratchet")
# Address space one test process may reserve, in GiB, per crate. A mutant that
# allocates without bound then aborts its test process, which cargo-mutants
# records as a caught mutant like any other failing test (a crash is caught),
# instead of starving the runner (#529: strop-lsp-io shard 0 lost its runner).
# Use the same per-package metadata and override as cargo-tauten 0.10.1.
# Opt in only after the suite passes under the cap: strop-engine's lib tests
# alone reserve more than 16 GiB (thread stacks and lazily touched tables).
TEST_MEMORY_GIB = {}
# Parallel jobs for re-running unlisted timeouts (see settle_timeouts).
RETRY_JOBS = 1


def fail(msg):
    print(f"mutants: {msg}", file=sys.stderr)
    sys.exit(2)


# `mutant-test-args` in [package.metadata.tauten]: the tests that see a crate's
# opted-in paths, when the whole suite (a terminal harness) is too slow per mutant.
TEST_ARGS = {}


def packages(root):
    """Opted-in crates: {name: (policy, paths)} from each Cargo.toml."""
    meta = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"],
            cwd=root, capture_output=True, text=True, check=True,
        ).stdout
    )
    found = {}
    for pkg in meta["packages"]:
        tauten = (pkg.get("metadata") or {}).get("tauten") or {}
        policy = tauten.get("mutants")
        if policy is None:
            continue
        if policy not in POLICIES:
            fail(f"{pkg['name']}: mutants = {policy!r}, expected one of {POLICIES}")
        found[pkg["name"]] = (policy, tauten.get("mutant-paths", []))
        TEST_MEMORY_GIB[pkg["name"]] = tauten.get("mutant-test-gib", 0)
        TEST_ARGS[pkg["name"]] = tauten.get("mutant-test-args", [])
    return found


def key_of(scenario):
    """(crate, file, function, mutation): the mutant without line and column."""
    m = scenario["Mutant"]
    name = re.sub(r"^[^:]+:\d+:\d+: ", "", m["name"])
    return (m["package"], m["file"], (m.get("function") or {}).get("function_name", ""), name)


def load_list(path):
    if not os.path.exists(path):
        return {}
    data = json.load(open(path))
    if data.get("version") != 1:
        fail(f"{path}: unsupported version {data.get('version')!r}")
    entries = {}
    for e in data["entries"]:
        k = (e["crate"], e["file"], e["function"], e["mutation"])
        if k in entries:
            fail(f"{path}: duplicate entry {k}")
        entries[k] = e
    return entries


def cap_test_memory(env, out, name):
    """Run every test binary under `prlimit --as`, through cargo's target
    runner: only the tests are capped, never rustc or the linker. Allocation
    beyond the cap fails inside the test process (Rust aborts), the test
    fails, and the mutant counts as caught, as a crash does."""
    gib = int(os.environ.get("TAUTEN_MUTANTS_TEST_GIB", TEST_MEMORY_GIB[name]))
    if gib <= 0 or shutil.which("prlimit") is None:
        return
    host = next((l.split(": ", 1)[1] for l in subprocess.run(
        ["rustc", "-vV"], capture_output=True, text=True, check=True).stdout.splitlines()
        if l.startswith("host: ")), None)
    if host is None:
        return
    runner = os.path.join(os.path.abspath(out), "capped-runner.sh")
    with open(runner, "w") as f:
        f.write(f'#!/bin/sh\nexec prlimit --as={gib << 30} -- "$@"\n')
    os.chmod(runner, 0o755)
    key = "CARGO_TARGET_" + host.upper().replace("-", "_") + "_RUNNER"
    env.setdefault(key, runner)


def list_selection(name, paths, args, env, shard=None):
    """The mutant names cargo-mutants would select for this crate, listed
    without running anything (`--list` only lists), under the same filters as
    the run; `shard` adds a `k/n` partition. None if the listing failed."""
    cmd = ["cargo", "mutants", "--package", name, "--list", "--no-shuffle"]
    if shard:
        cmd += ["--shard", shard]
    if args.in_diff:
        cmd += ["--in-diff", args.in_diff]
    for p in paths:
        cmd += ["--file", p]
    done = subprocess.run(cmd, cwd=args.dir, env=env, capture_output=True, text=True)
    if done.returncode != 0:
        return None
    return [l for l in done.stdout.splitlines() if l.strip()]


def empty_shard_is_genuine(name, paths, args, env):
    """A shard may legitimately select nothing (strop-fs has nine mutants, so
    shard 3/4 is empty, #951) and cargo-mutants then exits 0 without an
    outcomes file. That is only believed after listing the selection twice:
    the shard is empty and the whole crate, under the same filters, is not.
    An empty whole crate is never a tested one, and a non-empty shard without
    outcomes means the run broke."""
    whole = list_selection(name, paths, args, env)
    part = list_selection(name, paths, args, env, shard=args.shard)
    return bool(whole) and part == []


def run_crate(name, paths, args, outdir, only=None, timeout=None, label=None,
              skip_baseline=False, jobs=None):
    """One cargo-mutants run; `only` re-runs just those mutant names.
    `skip_baseline` is for a re-run whose unmutated tree already passed.
    `jobs` overrides `args.jobs`."""
    out = os.path.join(outdir, label or name)
    os.makedirs(out, exist_ok=True)
    cmd = ["cargo", "mutants", "--package", name, "--output", out,
           "--jobs", str(jobs or args.jobs), "--cargo-arg=--locked", "--no-shuffle"]
    for extra in TEST_ARGS.get(name, []):
        cmd.append(f"--cargo-arg={extra}")
    if only is None:
        if args.shard:
            cmd += ["--shard", args.shard]
        if args.in_diff:
            cmd += ["--in-diff", args.in_diff]
        for p in paths:
            cmd += ["--file", p]
    else:
        for n in only:
            cmd += ["-F", "^" + re.escape(n) + "$"]
        # cargo-mutants 27.1.0 lists every `delete field` mutant whatever -F
        # or -E say (a --file filter does apply), so scope the re-run to the
        # same files or it reports unrelated mutants from other files.
        for p in paths:
            cmd += ["--file", p]
    if timeout:
        cmd += ["--timeout", str(timeout)]
    if skip_baseline:
        cmd += ["--baseline", "skip"]
    # Each parallel job must build in its own copy's target directory: a
    # shared CARGO_TARGET_DIR gave a wrong count (#430).
    env = {k: v for k, v in os.environ.items() if k != "CARGO_TARGET_DIR"}
    # cargo-mutants copies the tree once per job into TMPDIR; /tmp is often a
    # small shared tmpfs, so default to a directory under the cache.
    # strop-syntax's incremental-highlight property test runs 24 seeds a case
    # (about 4 minutes); a mutation run repeats the suite per mutant, so it
    # uses 2. `cargo test` keeps the full count.
    env.setdefault("STROP_PROPERTY_SEEDS", "2")
    if "TMPDIR" not in env:
        env["TMPDIR"] = os.path.join(os.path.expanduser("~"), ".cache", "mutants-tmp")
    os.makedirs(env["TMPDIR"], exist_ok=True)
    cap_test_memory(env, out, name)
    start = time.time()
    status = subprocess.run(cmd, cwd=args.dir, env=env).returncode
    if status == 4:
        # The unmutated tree failed its tests. A test that times out under load
        # (the git jobs) must not cost a whole run: once more, then it counts.
        print(f"mutants: {name}: the unmutated baseline failed; trying once more")
        status = subprocess.run(cmd, cwd=args.dir, env=env).returncode
    seconds = time.time() - start
    outcomes = os.path.join(out, "mutants.out", "outcomes.json")
    # 0 clean, 2 missed mutants, 3 timeouts: complete runs. Any other (4: the
    # unmutated tree fails its tests; 1: bad config; a build error) is a
    # failure to run.
    if status == 0 and not os.path.exists(outcomes) and args.in_diff and only is None:
        # No mutable line in the diff: nothing to judge, which is a result.
        return [], seconds
    if (status == 0 and not os.path.exists(outcomes) and args.shard
            and not args.in_diff and only is None
            and empty_shard_is_genuine(name, paths, args, env)):
        print(f"mutants: {name}: shard {args.shard} is empty (the crate has "
              f"mutants, none in this partition); nothing to judge")
        return [], seconds
    if status not in (0, 2, 3) or not os.path.exists(outcomes):
        fail(f"{name}: cargo-mutants exited {status}; the run does not count")
    with open(outcomes) as stream:
        return json.load(stream)["outcomes"], seconds


def baseline_test_seconds(outcomes):
    """Seconds the unmutated tree's tests took in this run, rounded up; 0 if
    the run has no baseline outcome."""
    for o in outcomes:
        if o.get("scenario") == "Baseline":
            for phase in o.get("phase_results", []):
                if phase.get("phase") == "Test":
                    return int(-(-phase.get("duration", 0) // 1))
    return 0


def settle_timeouts(name, paths, args, outdir, outcomes, listed):
    """Run every timeout the list does not accept once more, with a longer
    limit: on a loaded machine a slow test is not a mutant that cannot
    terminate. Returns the outcomes with the retried ones replaced."""
    def unlisted(o):
        return o["summary"] == "Timeout" and (
            listed.get(key_of(o["scenario"])) or {}).get("kind") != "timeout"
    names = [o["scenario"]["Mutant"]["name"] for o in outcomes if unlisted(o)]
    if not names:
        return outcomes, 0
    # The limit must clear the crate's own test time: the engine's unmutated
    # tests alone took 68 s on a runner, so a flat 60 s timed out even the
    # baseline (#727). The first run's baseline already passed, so skip it.
    limit = max(60, 3 * (args.timeout or 20), 3 * baseline_test_seconds(outcomes))
    # One at a time: an unlisted timeout is a mutant that may fill memory
    # (a stalled loop that keeps pushing into a Vec peaks near the test cap,
    # ~3 GiB), so `--jobs N` of them can need N times the cap and take the
    # hosted runner down with no verdict (#987). The names are printed first,
    # so even a lost runner leaves the mutants it was running in the log.
    print(f"mutants: {name}: re-running {len(names)} unlisted timeout(s) one at a "
          f"time with a {limit} s limit:")
    for n in names:
        print(f"mutants:   {n}")
    sys.stdout.flush()
    again, seconds = run_crate(name, paths, args, outdir, only=names,
                               timeout=limit, label=name + "-retry",
                               skip_baseline=True, jobs=RETRY_JOBS)
    by_name = {o["scenario"]["Mutant"]["name"]: o for o in again if o["scenario"] != "Baseline"}
    return [by_name.get(o["scenario"]["Mutant"]["name"], o) if unlisted(o) else o
            for o in outcomes], seconds


def account_capped_timeouts(outcomes, listed, log_root):
    """A listed runaway can hit the test's address-space cap before its deadline
    (#934, #987). Charge that abort against the same timeout allowance. Never
    infer this from a crash alone: an assertion that catches it retires the debt.
    Unlisted crashes are still caught, and a new timeout still fails the run.
    """
    allocation = re.compile(rb"(?m)^memory allocation of [0-9]+ bytes failed$")
    abort = re.compile(rb"(?m)^  process didn't exit successfully: `[^`\n]*/capped-runner\.sh "
                       rb"[^`\n]+` \(signal: 6, SIGABRT:")
    for outcome in outcomes:
        scenario = outcome["scenario"]
        if outcome["summary"] != "CaughtMutant" or scenario == "Baseline":
            yield outcome
            continue
        entry = listed.get(key_of(scenario))
        if entry and entry["kind"] == "timeout":
            with open(os.path.join(log_root, outcome["log_path"]), "rb") as log:
                data = log.read()
            if allocation.search(data) and abort.search(data):
                print(f"mutants: listed timeout hit the memory cap: {scenario['Mutant']['name']}")
                outcome = dict(outcome, summary="Timeout")
        yield outcome


def survivors(outcomes):
    """{key: (kind, count)} of the missed and timed-out mutants of a run."""
    found = {}
    for o in outcomes:
        if o["scenario"] == "Baseline" or o["summary"] not in ("MissedMutant", "Timeout"):
            continue
        kind = "timeout" if o["summary"] == "Timeout" else "survivor"
        k = key_of(o["scenario"])
        found[k] = (kind, found.get(k, (kind, 0))[1] + 1)
    return found


def write_list(path, entries):
    """One entry per line, sorted by key, so a change reads as a diff."""
    ordered = sorted(entries.values(), key=lambda e: (e["crate"], e["file"], e["function"], e["mutation"]))
    lines = ",\n".join(" " + json.dumps(e, ensure_ascii=False) for e in ordered)
    with open(path, "w") as out:
        out.write('{"version": 1, "entries": [\n' + lines + "\n]}\n")


def record(path, listed, runs, allow_increase):
    """Rewrite the list so each judged crate holds exactly its survivors.
    The list may only shrink: a survivor it does not hold is refused unless
    `allow_increase` (a reviewed local change); it enters as `debt`."""
    entries = dict(listed)
    refused = []
    for name, found in runs.items():
        for k in [k for k in entries if k[0] == name]:
            if k not in found:
                del entries[k]
        for k, (kind, n) in found.items():
            have = entries.get(k)
            if have is None or n > have["count"]:
                if not allow_increase:
                    refused.append(k)
                    continue
            if have is None:
                entries[k] = {"crate": k[0], "file": k[1], "function": k[2], "mutation": k[3],
                              "count": n, "kind": "timeout" if kind == "timeout" else "debt"}
            elif n > have["count"]:
                have["count"] = n
            elif n < have["count"] and have["kind"] != "timeout":
                have["count"] = n
    write_list(path, entries)
    return refused


def judge(name, policy, outcomes, seconds, listed, full):
    counts = collections.Counter()
    missed = collections.Counter()
    timeouts = collections.Counter()
    for o in outcomes:
        if o["scenario"] == "Baseline":
            continue
        summary = o["summary"]
        counts[summary] += 1
        if summary == "MissedMutant":
            missed[key_of(o["scenario"])] += 1
        elif summary == "Timeout":
            timeouts[key_of(o["scenario"])] += 1
    selected = sum(counts.values())
    problems = []
    accepted = 0
    mine = {k: e for k, e in listed.items() if k[0] == name}
    # One entry holds every mutant of its key, and a mutant whose run is slow
    # may land on a timeout or a miss from one run to the next. A timeout is
    # a survivor like a miss, so against a `debt` entry it counts with the
    # misses. An `equivalent` entry that starts to time out still fails: its
    # claim was that the mutant changes nothing, and it now changes something.
    for k in [k for k in timeouts if k in mine and mine[k]["kind"] == "debt"]:
        missed[k] += timeouts.pop(k)
    # And the other way: a mutant listed as a timeout that a run happens to
    # finish (and miss) is the same survivor, not a new one.
    for k in [k for k in missed if k in mine and mine[k]["kind"] == "timeout"]:
        timeouts[k] += missed.pop(k)
    for label, found in (("missed", missed), ("timeout", timeouts)):
        for k, n in sorted(found.items()):
            e = mine.get(k)
            want = (e or {}).get("count", 0)
            if e is None or n > want or (label == "timeout") != (e["kind"] == "timeout"):
                kind = "unlisted" if e is None else "beyond its listed count"
                problems.append(f"{label} mutant {kind}: {k[1]} in {k[2] or '-'}: {k[3]} (x{n})")
            else:
                accepted += n
    for k, e in sorted(mine.items()):
        if policy == "strict" and (not e.get("reason") or e["kind"] == "debt"):
            problems.append(f"strict crate lists a survivor without a reason or as debt: {k[1]}: {k[3]}")
        if full and selected:
            have = missed.get(k, 0) + timeouts.get(k, 0)
            # A loop that cannot terminate is a timeout or, when it fills
            # memory first, a crash: the same mutant lands on either from
            # one run to the next, so such an entry is stale only when no
            # run of it times out at all.
            if have < (1 if e["kind"] == "timeout" else e["count"]):
                problems.append(
                    f"stale list entry (survivor gone or fewer, shrink tauten-mutants.json): "
                    f"{k[1]} in {k[2] or '-'}: {k[3]} (listed {e['count']}, found {have})")
    status = "not run" if selected == 0 else ("FAIL" if problems else "ok")
    line = (f"{name}: {status} ({policy}) selected {selected}, "
            f"caught {counts['CaughtMutant']}, missed {counts['MissedMutant']}, "
            f"timeout {counts['Timeout']}, unviable {counts['Unviable']}, "
            f"accepted by the list {accepted}, {seconds:.0f}s")
    return line, problems


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--package", "-p", action="append", default=[],
                    help="only these crates (a partial run); default every opted-in crate")
    ap.add_argument("--file", action="append", default=[], metavar="GLOB",
                    help="only mutants in these files (a partial run)")
    ap.add_argument("--shard", help="k/n: a partial run, judges no stale entries")
    ap.add_argument("--in-diff", help="a unified diff file: only mutants on changed lines")
    ap.add_argument("--changed", metavar="BASE",
                    help="shorthand for --in-diff of `git diff BASE...HEAD` and only the crates it touches")
    ap.add_argument("--jobs", type=int, default=4)
    ap.add_argument("--timeout", type=int, help="seconds per mutant, default cargo-mutants' own")
    ap.add_argument("--out", default=os.path.join(ROOT, "target", "mutants-lane"))
    ap.add_argument("--list", default=LIST)
    ap.add_argument("--dir", default=ROOT,
                    help="the cargo workspace to run (crates/strop-gui is its own, and needs the job that can build it)")
    ap.add_argument("--record", action="store_true",
                    help="after a full run, rewrite the list to the survivors; it only shrinks")
    ap.add_argument("--allow-increase", action="store_true",
                    help="with --record: let new survivors in, as debt (a reviewed local change)")
    ap.add_argument("--print-entries", action="store_true",
                    help="print the survivors as list entries (kind debt, no reason) for review")
    args = ap.parse_args()

    args.dir = os.path.abspath(args.dir)
    opted = packages(args.dir)
    chosen = args.package or sorted(opted)
    for n in chosen:
        if n not in opted:
            fail(f"{n} has no `mutants` policy in [package.metadata.tauten]")
    partial = bool(args.package or args.file or args.shard or args.in_diff or args.changed)
    if args.changed:
        diff = subprocess.run(["git", "diff", f"{args.changed}...HEAD"], cwd=ROOT,
                              capture_output=True, text=True, check=True).stdout
        os.makedirs(args.out, exist_ok=True)
        args.in_diff = os.path.join(args.out, "changed.diff")
        open(args.in_diff, "w").write(diff)
        touched = set(re.findall(r"^\+\+\+ b/crates/([^/]+)/", diff, re.M))
        chosen = [n for n in chosen if n in touched]
        print(f"mutants: changed crates: {', '.join(chosen) or 'none'}")
    listed = load_list(args.list)
    full = not partial
    failed = False
    runs = {}
    not_run = [n for n in opted if n not in chosen]
    if not_run and partial:
        print(f"mutants: partial run; not run: {', '.join(sorted(not_run))}")
    for name in chosen:
        policy, paths = opted[name]
        paths = args.file or paths
        outcomes, seconds = run_crate(name, paths, args, args.out, timeout=args.timeout)
        outcomes, extra = settle_timeouts(name, paths, args, args.out, outcomes, listed)
        seconds += extra
        log_root = os.path.join(args.out, name, "mutants.out")
        outcomes = list(account_capped_timeouts(outcomes, listed, log_root))
        runs[name] = survivors(outcomes)
        line, problems = judge(name, policy, outcomes, seconds, listed, full)
        print(line)
        if args.print_entries:
            tally = collections.Counter()
            for o in outcomes:
                if o["scenario"] != "Baseline" and o["summary"] in ("MissedMutant", "Timeout"):
                    tally[(key_of(o["scenario"]), o["summary"])] += 1
            for (k, s), n in sorted(tally.items()):
                print(json.dumps({"crate": k[0], "file": k[1], "function": k[2], "mutation": k[3],
                                  "count": n, "kind": "timeout" if s == "Timeout" else "debt"}))
        for p in problems:
            print(f"  error: {p}")
        failed = failed or bool(problems)
    if args.record:
        if args.file or args.shard or args.in_diff or args.changed:
            fail("--record needs whole crates: a partial run cannot tell a fixed survivor from an unrun one")
        refused = record(args.list, listed, runs, args.allow_increase)
        for k in refused:
            print(f"  error: not recorded, a new survivor (use --allow-increase for a reviewed change): {k[1]}: {k[3]}")
        return 1 if refused else 0
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
