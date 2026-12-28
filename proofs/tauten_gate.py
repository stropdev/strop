#!/usr/bin/env python3
"""tauten adapter for the `proofs` gate (proofs/claims.toml, #508).

Runs inside the proofs image (proofs/tauten-gate.sh starts it). It runs the
unchanged gate, `sh proofs/gate.sh`, passes its output through to stderr and
prints what the gate established as `TAUTEN-PROOFS <json>` lines on stdout,
the result lines `cargo tauten proofs` reads (tauten docs/ADOPTING.md, "An
existing proof gate"). Nothing here decides an outcome: a stage the gate did
not reach is reported `fail`, never `ok`, and the exit status is the gate's.

  tools    the tools are on PATH
  extract  ok once gate.sh starts its drift check
  drift    ok once gate.sh starts `lake build`
  build    ok once gate.sh starts the axiom audit
  audit    ok once gate.sh starts the claims check and Audit.lean printed
           AXIOM_AUDIT ok; one theorem line per `AXIOMS` line and one total
           line per `TOTAL` line it printed
  mutants  ok once gate.sh printed `proofs gate: OK`; one mutant line per
           `calibration:` line of proofs/mutants.py (killed, with the failing
           theorems and the claims they break) or per `FAIL <mutant>:` line
           (survived)
"""
from pathlib import Path
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}
AXIOMS = re.compile(r"AXIOMS (?P<name>\S+): \[(?P<axioms>[^\]]*)\]", re.S)
TOTAL = re.compile(r"TOTAL (?P<theorem>\S+) (?P<function>\S+)")
BROKEN_BY = re.compile(r"^claim: (?P<claim>\S+) broken by (?P<mutants>.+)$", re.M)
KILLED = re.compile(r"^calibration: (?P<name>\S+) rejected by (?P<broken>.+)$", re.M)
FAILED = re.compile(r"^FAIL (?P<name>[\w-]+): (?P<detail>.+)$", re.M)
# The stamp gate.sh prints when a stage starts, which means the one before passed.
REACHED = {
    "extract": "drift check against proofs/Extracted",
    "drift": "] lake build",
    "build": "] axiom audit",
    "audit": "] claims.toml",
    "mutants": "] proofs gate: OK\n",
}


def emit(**fields) -> None:
    print("TAUTEN-PROOFS " + json.dumps(fields, sort_keys=True), flush=True)


def tools_report() -> None:
    """The `tool` lines, before the `tools` stage: what a recorded result was made with."""
    image = os.environ.get("TAUTEN_PROOFS_IMAGE_ID")
    if image:
        emit(tool="proofs-image", identity=image)
    for name, command in (("lean", ["lean", "--version"]), ("charon", ["charon", "version"]),
                          ("aeneas", ["aeneas", "-version"])):
        try:
            text = subprocess.run(command, capture_output=True, text=True, check=False).stdout
        except OSError:
            continue
        text = " ".join(text.split())
        if text:
            emit(tool=name, identity=text)


def theorem_lines(output: str) -> None:
    # Lake replays the audit's messages beside its own: each theorem is
    # reported once, failing if any of its lines names a non-standard axiom.
    audited: dict[str, tuple[bool, set[str]]] = {}
    for match in AXIOMS.finditer(output):
        axioms = {a.strip() for a in match.group("axioms").split(",") if a.strip()}
        name = match.group("name")
        prev_ok, prev_axioms = audited.get(name, (True, set()))
        audited[name] = (prev_ok and axioms <= ALLOWED, prev_axioms | axioms)
    for name, (ok, axioms) in audited.items():
        emit(theorem=name, status="ok" if ok else "fail", axioms=sorted(axioms))
    for theorem, function in sorted(set(TOTAL.findall(output))):
        emit(total=theorem, function=function)


def mutant_lines(output: str) -> None:
    # In-Lean calibration (`proofs/calibrate.py`) emits TAUTEN-PROOFS mutant
    # lines directly with `"calibration": "in-lean"`. Forward them when present.
    forwarded = False
    for line in output.splitlines():
        if line.startswith("TAUTEN-PROOFS "):
            try:
                payload = json.loads(line[len("TAUTEN-PROOFS "):])
            except json.JSONDecodeError:
                continue
            if "mutant" in payload:
                print(line, flush=True)
                forwarded = True
    if forwarded:
        return
    claims_broken: dict[str, list[str]] = {}
    for match in BROKEN_BY.finditer(output):
        for mutant in match.group("mutants").split(", "):
            claims_broken.setdefault(mutant.strip(), []).append(match.group("claim"))
    for match in KILLED.finditer(output):
        name = match.group("name")
        failing = {t.strip() for t in match.group("broken").split(",")}
        emit(mutant=name, status="killed", broken=sorted(failing | set(claims_broken.get(name, []))))
    for match in FAILED.finditer(output):
        emit(mutant=match.group("name"), status="survived", detail=match.group("detail"))


def main() -> int:
    tools_report()
    missing = [tool for tool in ("charon", "aeneas", "lake", "python3") if shutil.which(tool) is None]
    if missing:
        emit(stage="tools", status="missing", detail=f"not on PATH: {', '.join(missing)}")
        return 3
    emit(stage="tools", status="ok")

    gate = subprocess.Popen(["sh", "proofs/gate.sh", *sys.argv[1:]], cwd=ROOT, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, text=True)
    lines = []
    assert gate.stdout is not None
    for line in gate.stdout:
        sys.stderr.write(line)
        sys.stderr.flush()
        lines.append(line)
    status = gate.wait()
    output = "".join(lines)

    for stage, stamp in REACHED.items():
        reached = stamp in output
        if stage == "audit":
            reached = reached and "AXIOM_AUDIT ok" in output
            if reached:
                theorem_lines(output)
        if stage == "mutants":
            reached = reached and status == 0
            mutant_lines(output)
        emit(stage=stage, status="ok" if reached else "fail")
        if not reached:
            break
    return status


if __name__ == "__main__":
    sys.exit(main())
