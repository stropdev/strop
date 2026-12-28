#!/usr/bin/env python3
"""Single-session in-Lean proof calibration runner (tauten 0.12.0, #208).

Reads proofs/claims.toml, generates a temporary Lean driver importing the
built proof library (`Kernel`) and `Kernel.TautenCalibrate`, runs
`lake env lean` once, and emits standard `TAUTEN-PROOFS` mutant verdict lines.

    python3 proofs/calibrate.py [--proof-lib Kernel] [--cal-mod Kernel.TautenCalibrate]
                                [--only-mutants A,B] [--self-test]
"""
from pathlib import Path
import argparse
import json
import re
import subprocess
import sys
import tempfile
import time
import tomllib

PROOFS = Path(__file__).resolve().parent
CALIBRATE_MUTANT = re.compile(
    r"^CALIBRATE_MUTANT\s+(?P<name>\S+)\s+(?P<status>killed|survived)\s+\[(?P<broken>[^\]]*)\]",
    re.M,
)


def emit(**fields) -> None:
    print("TAUTEN-PROOFS " + json.dumps(fields, sort_keys=True), flush=True)


def lean_name(raw: str) -> str:
    return "`" + raw


def generate_driver(
    claims_cfg: dict,
    proof_lib: str,
    cal_mod: str,
    extracted_lib: str,
    only_mutants: set[str] | None,
) -> tuple[str, list[dict]]:
    selected_claims = []
    lines = [
        f"import {proof_lib}",
        f"import {cal_mod}",
        "open Tauten.Calibrate",
        "",
        "def calSpecs : List ClaimSpec := [",
    ]
    for claim in claims_cfg.get("claim", []):
        if "inherit" in claim or not claim.get("lean"):
            continue
        mutants = claim.get("mutants", [])
        if only_mutants is not None:
            mutants = [m for m in mutants if m in only_mutants]
            if not mutants:
                continue
        selected_claims.append(claim)
        fn = claim["lean"]
        thms = ", ".join(lean_name(t) for t in claim.get("theorems", []))
        tot = f"some {lean_name(claim['total'])}" if "total" in claim else "none"
        muts = ", ".join(json.dumps(m) for m in mutants)
        lines.append(
            f"  {{ fn := {lean_name(fn)}, theorems := [{thms}], total := {tot}, mutants := [{muts}] }},"
        )
    lines.append("]")
    lines.append(f"run_cmd runCalibration `{extracted_lib} `{proof_lib} calSpecs")
    return "\n".join(lines) + "\n", selected_claims


def run_self_test(proofs_dir: Path, proof_lib: str, cal_mod: str, extracted_lib: str) -> int:
    """Falsification test: verify Tauten.Calibrate rejects vacuous True and unrelated theorems."""
    sample_fn = None
    cfg = tomllib.loads((proofs_dir / "claims.toml").read_text())
    for c in cfg.get("claim", []):
        if "inherit" not in c and c.get("lean"):
            sample_fn = c["lean"]
            break
    if not sample_fn:
        print("self-test: no claim found in claims.toml", file=sys.stderr)
        return 1

    cases = [
        (
            "vacuous-true",
            f"theorem _tauten_vacuous_true : True := trivial\n"
            f"run_cmd runCalibration `{extracted_lib} `{proof_lib} "
            f"[{{ fn := `{sample_fn}, theorems := [`_tauten_vacuous_true], total := none, mutants := [\"m\"] }}]\n",
        ),
        (
            "unrelated-tautology",
            f"theorem _tauten_unrelated (n : Nat) : n = n := rfl\n"
            f"run_cmd runCalibration `{extracted_lib} `{proof_lib} "
            f"[{{ fn := `{sample_fn}, theorems := [`_tauten_unrelated], total := none, mutants := [\"m\"] }}]\n",
        ),
        (
            "single-wp-true",
            f"theorem _tauten_wp_true (current : Aeneas.Std.U32) :\n"
            f"    strop_kernel.generation.next_generation current ⦃ _ => True ⦄ :=\n"
            f"  Aeneas.Std.WP.spec_mono (Strop.Kernel.next_generation_spec current) (fun _ _ => trivial)\n"
            f"run_cmd runCalibration `{extracted_lib} `{proof_lib} "
            f"[{{ fn := `strop_kernel.generation.next_generation, theorems := [`_tauten_wp_true], total := none, mutants := [\"m\"] }}]\n",
        ),
        (
            "model-only-unanchored",
            f"theorem _tauten_model_only : Strop.Kernel.u32_MAX_val = Strop.Kernel.u32_MAX_val := rfl\n"
            f"run_cmd runCalibration `{extracted_lib} `{proof_lib} "
            f"[{{ fn := `{sample_fn}, theorems := [`_tauten_model_only], total := none, mutants := [\"m\"] }}]\n",
        ),
    ]
    for label, body in cases:
        with tempfile.NamedTemporaryFile("w", suffix=".lean", dir=proofs_dir, delete=False) as f:
            f.write(f"import {proof_lib}\nimport {cal_mod}\nopen Tauten.Calibrate\n{body}")
            tmp = Path(f.name)
        try:
            res = subprocess.run(
                ["lake", "env", "lean", str(tmp)],
                cwd=proofs_dir,
                capture_output=True,
                text=True,
            )
            if res.returncode == 0:
                print(f"FAIL self-test `{label}`: vacuous theorem unexpectedly PASSED!", file=sys.stderr)
                return 1
            print(f"OK self-test `{label}`: rejected as expected", file=sys.stderr)
        finally:
            tmp.unlink(missing_ok=True)
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--proofs-dir", type=Path, default=PROOFS)
    ap.add_argument("--proof-lib", default="Kernel")
    ap.add_argument("--cal-mod", default="Kernel.TautenCalibrate")
    ap.add_argument("--extracted-lib", default="Extracted")
    ap.add_argument("--only-mutants", default=None)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        return run_self_test(args.proofs_dir, args.proof_lib, args.cal_mod, args.extracted_lib)

    cfg = tomllib.loads((args.proofs_dir / "claims.toml").read_text())
    only = None
    if args.only_mutants is not None:
        only = {m.strip() for m in args.only_mutants.split(",") if m.strip()}
        if not only:
            return 0

    driver_src, selected = generate_driver(
        cfg, args.proof_lib, args.cal_mod, args.extracted_lib, only
    )
    if not selected:
        if only:
            print(f"calibrate: no claims matched --only-mutants={sorted(only)}", file=sys.stderr)
            return 1
        return 0

    t0 = time.time()
    with tempfile.NamedTemporaryFile("w", suffix=".lean", dir=args.proofs_dir, delete=False) as f:
        f.write(driver_src)
        tmp = Path(f.name)
    out_lines: list[str] = []
    try:
        proc = subprocess.Popen(
            ["lake", "env", "lean", str(tmp)],
            cwd=args.proofs_dir,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        assert proc.stdout is not None
        for raw_line in proc.stdout:
            out_lines.append(raw_line)
            line = raw_line.rstrip("\n")
            if line.startswith(("CALIBRATE_OK", "CALIBRATE_FAIL", "CALIBRATE_SUMMARY", "error:")):
                print(f"[{time.time() - t0:.1f}s] {line}", file=sys.stderr, flush=True)
        returncode = proc.wait()
    finally:
        tmp.unlink(missing_ok=True)

    combined = "".join(out_lines)

    seen_mutants: dict[str, tuple[str, list[str]]] = {}
    for m in CALIBRATE_MUTANT.finditer(combined):
        name = m.group("name")
        status = m.group("status")
        broken = [b.strip() for b in m.group("broken").split(",") if b.strip()]
        # If multiple claims share a mutant name, it is killed iff every referencing claim killed it
        if name in seen_mutants:
            prev_status, prev_broken = seen_mutants[name]
            merged_status = "killed" if (prev_status == "killed" and status == "killed") else "survived"
            merged_broken = sorted(set(prev_broken) | set(broken))
            seen_mutants[name] = (merged_status, merged_broken)
        else:
            seen_mutants[name] = (status, broken)

    survivors = 0
    for name, (status, broken) in seen_mutants.items():
        if status != "killed":
            survivors += 1
        emit(
            mutant=name,
            status=status,
            broken=broken,
            calibration="in-lean",
        )

    if returncode != 0 or survivors > 0 or not seen_mutants:
        if returncode != 0:
            print(combined, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
