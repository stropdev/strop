#!/usr/bin/env python3
"""Run the Alloy models in this directory and measure whether their checks test anything.

For each model:
  1. Run every command and compare the result with its `expect`. Attack_* runs show an outside
     actor at work and the guard that stops it; Limit_* runs show what strop does not prevent. A
     check with `expect 1` is a known failure.
  2. Plant each fault of mutants.json in a copy of the model and run the checks named there.
     Every one of them must fail.
  3. Run tauten's alloy-referee, which makes its own mutants, with the accepted findings of
     referee-allow.json, each with a reason. Any other finding fails this script.

Needs Python 3.10+ and Alloy 6.2. Alloy is $ALLOY, or `alloy` on PATH. Many solver runs can starve
a machine: set $ALLOY to tauten's tools/alloy-referee/alloy-capped, which bounds their memory and
CPU. The referee is $ALLOY_REFEREE, or tools/alloy-referee/referee.py in a tauten checkout next to
this repository. Output goes to --out (default: target/alloy, ignored by git) and has to be on
disk. Steps 1 and 2 take minutes, the first run of step 3 takes hours and is cached there.
Passing says nothing about the Rust code, and not that a property is the right one: read the
asserts and "Not modelled" in each header.

Exit codes: 0 all good, 1 a result or finding to look at, 2 a tool is missing or broken.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
COMMAND = re.compile(r"^(?:check|run)\s+(\w+)(.*?)(?=^(?:check|run|assert|pred|fun|fact|sig)\b|\Z)", re.M | re.S)
EXPECT = re.compile(r"\bexpect\s+([01])\s*\Z")


def die(message):
    print(f"calibrate: {message}", file=sys.stderr)
    sys.exit(2)


def expectations(model):
    """{command name: expected to be satisfiable}, read from the model source."""
    text = re.sub(r"/\*.*?\*/|//[^\n]*|--[^\n]*", "", model.read_text(), flags=re.S)
    found = {}
    for name, rest in COMMAND.findall(text):
        expect = EXPECT.search(rest)
        if not expect:
            die(f"{model.name}: command {name} has no `expect`")
        found[name] = expect.group(1) == "1"
    if not found:
        die(f"{model.name}: no commands")
    return found


def execute(alloy, model, out, args, command=None):
    """Run the commands of a model, or the one named, and return {command name: satisfiable}."""
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    options = ["-s", args.solver, "-t", "none"] + (["-c", command] if command else [])
    try:
        proc = subprocess.run([alloy, "exec", "-f", *options, "-o", str(out), str(model)],
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                              timeout=args.timeout)
    except subprocess.TimeoutExpired:
        die(f"{model.name}: {command} did not finish in {args.timeout} s")
    receipt = out / "receipt.json"
    # Alloy exits 1 when a result contradicts `expect`; a model that does not compile also
    # exits 1, but leaves no receipt.
    if proc.returncode not in (0, 1) or not receipt.exists():
        die(f"{model.name}: Alloy failed (exit {proc.returncode})\n{proc.stdout[-2000:]}")
    results = json.loads(receipt.read_text())["commands"]
    return {name: "solution" in result for name, result in results.items()}


def run_commands(alloy, model, out, args):
    """Return the list of problems after running every command of the model."""
    problems = []
    for name, sat in expectations(model).items():
        start = time.monotonic()
        got = execute(alloy, model, out / name, args, name).get(name)
        if got is None:
            die(f"{model.name}: {name} has no result")
        mark = "ok" if got == sat else "WRONG"
        print(f"  {mark:5} {name}: {'SAT' if got else 'UNSAT'} ({time.monotonic() - start:.0f} s)")
        if got != sat:
            problems.append(f"{name}: {'SAT' if got else 'UNSAT'}, expected the opposite")
    return problems


def run_mutants(alloy, model, out, mutants, args):
    """Return the list of problems after planting each fault meant for this model."""
    source = model.read_text()
    checks = {name for name, sat in expectations(model).items()
              if not sat and re.search(rf"^check\s+{name}\b", source, re.M)}
    problems = []
    named = set()
    for mutant in mutants:
        text = source
        for old, new in mutant["edits"]:
            if text.count(old) != 1:
                die(f"mutant {mutant['name']}: the text to replace occurs {text.count(old)} times")
            text = text.replace(old, new)
        folder = out / mutant["name"]
        folder.mkdir(parents=True, exist_ok=True)
        planted = folder / model.name
        planted.write_text(text)
        unknown = set(mutant["caught_by"]) - checks
        if unknown or not mutant["caught_by"]:
            die(f"mutant {mutant['name']}: no such check: {', '.join(unknown) or 'none named'}")
        for name in mutant["caught_by"]:
            caught = execute(alloy, planted, folder / name, args, name).get(name)
            print(f"  {'ok' if caught else 'WRONG':5} fault {mutant['name']}: "
                  f"{'caught' if caught else 'missed'} by {name}")
            if not caught:
                problems.append(f"fault {mutant['name']}: not caught by {name}")
            named.add(name)
    for name in sorted(checks - named):
        problems.append(f"{name}: no planted fault")
    return problems


def run_referee(alloy, referee, model, out, allow, args):
    """Return the list of problems from a referee run."""
    out.mkdir(parents=True, exist_ok=True)
    clauses = {"version": allow["version"],
               "allow": [{k: v for k, v in entry.items() if k != "model"}
                         for entry in allow["allow"] if entry["model"] == model.stem]}
    allow_file = out / "allow.json"
    allow_file.write_text(json.dumps(clauses, indent=2))
    proc = subprocess.run(
        [sys.executable, str(referee), str(model), "--out", str(out), "--alloy", alloy,
         "--jobs", str(args.jobs), "--timeout", str(args.timeout), "--allow", str(allow_file),
         "--solver", args.solver],
        stdout=subprocess.PIPE, text=True)
    if proc.returncode not in (0, 1):
        return [f"referee exit {proc.returncode} (tool error or inconclusive), see {out}"]
    return [f"referee: {line}" for line in proc.stdout.splitlines() if line.strip()]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("models", nargs="*", help="model names, such as StropKeys (default: all)")
    parser.add_argument("--out", type=Path, default=REPO / "target" / "alloy")
    parser.add_argument("--jobs", type=int, default=1, help="parallel Alloy processes of the referee")
    parser.add_argument("--timeout", type=int, default=1800, help="seconds for one command")
    parser.add_argument("--solver", default="glucose", help="SAT solver (default: glucose)")
    parser.add_argument("--skip-referee", action="store_true", help="only run the commands and the faults")
    args = parser.parse_args()
    sys.stdout.reconfigure(line_buffering=True)

    alloy = shutil.which(os.environ.get("ALLOY", "alloy"))
    if not alloy:
        die("no Alloy: set $ALLOY or put `alloy` on PATH")
    referee = Path(os.environ.get("ALLOY_REFEREE",
                                  REPO.parent / "tauten/tools/alloy-referee/referee.py"))
    if not args.skip_referee and not referee.is_file():
        die(f"no referee at {referee}: set $ALLOY_REFEREE")
    allow = json.loads((HERE / "referee-allow.json").read_text())
    mutants = json.loads((HERE / "mutants.json").read_text())

    available = {p.stem: p for p in sorted(HERE.glob("*.als"))}
    for entry in allow["allow"] + mutants:
        if entry["model"] not in available:
            die(f"referee-allow.json or mutants.json names an unknown model: {entry['model']}")
    unknown = set(args.models) - set(available)
    if unknown:
        die(f"unknown model: {', '.join(sorted(unknown))}")

    failed = False
    for name in args.models or available:
        print(f"{name}", flush=True)
        problems = run_commands(alloy, available[name], args.out.resolve() / name / "base", args)
        problems += run_mutants(alloy, available[name], args.out.resolve() / name / "faults",
                                [m for m in mutants if m["model"] == name], args)
        if not problems and not args.skip_referee:
            problems = run_referee(alloy, referee, available[name],
                                   args.out.resolve() / name / "referee", allow, args)
        for problem in problems:
            print(f"  FAIL  {problem}")
        failed |= bool(problems)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
