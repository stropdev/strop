#!/bin/sh
# The `proofs` gate (plans/0086 §7), run at container start in the image
# proofs/Dockerfile builds: regenerate the translation and refuse drift
# against the committed proofs/Extracted/, build the proofs, audit every
# theorem's axioms, then calibrate with mutants that must fail.
#
#   sh proofs/gate.sh                # every stage
#   sh proofs/gate.sh --no-mutants   # all but the calibration: what a pull request
#                                    # runs in CI (.github/scripts/proofs-ci.sh);
#                                    # the mutants run nightly and in release
#                                    # qualification
#   sh proofs/gate.sh --only a,b     # every stage, but only the mutants named
#                                    # (`cargo tauten proofs --level ship`, which
#                                    # reuses the kills of claims that did not change)
#   sh proofs/gate.sh --shard i/N    # every stage, but only the i-th of N round-robin
#                                    # slices of the mutants (nightly CI matrix); every
#                                    # shard still checks that the union covers each claim.
#                                    # PROOF_MUTANT_DEADLINE=<seconds> fails, naming them,
#                                    # any mutant not started by then
set -eu
mutants=yes
only=""
only_csv=""
shard=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --no-mutants) mutants=no ;;
        --only)
            [ "$#" -ge 2 ] || { echo "usage: gate.sh [--no-mutants | --only a,b]" >&2; exit 2; }
            only_csv="$2"
            only="$(echo "$2" | tr ',' ' ')"
            [ -n "$only" ] || mutants=no
            shift ;;
        --shard)
            [ "$#" -ge 2 ] || { echo "usage: gate.sh [--no-mutants | --only a,b | --shard i/N]" >&2; exit 2; }
            shard="$2"
            shift ;;
        *) echo "usage: gate.sh [--no-mutants | --only a,b | --shard i/N]" >&2; exit 2 ;;
    esac
    shift
done
cd "$(dirname "$0")/.."
started="$(date +%s)"
stamp() { echo "[$(( $(date +%s) - started ))s] $*"; }

stamp "every kernel module is translated"
# Charon starts from [package.metadata.charon] start_from (0087 P4): a
# module missing from it would ship unproved without any error.
python3 - <<'PY'
import re, tomllib
with open("crates/strop-kernel/src/lib.rs") as handle:
    declared = re.findall(r"^\s*pub(?:\([^)]*\))?\s+mod\s+(\w+)\s*;", handle.read(), re.M)
with open("crates/strop-kernel/Cargo.toml", "rb") as handle:
    listed = tomllib.load(handle)["package"]["metadata"]["charon"]["start_from"]
expected = {f"strop_kernel::{module}" for module in declared}
missing, stale = sorted(expected - set(listed)), sorted(set(listed) - expected)
if missing or stale:
    raise SystemExit(f"FAIL: Charon start_from must name every `pub mod` in strop-kernel's "
                     f"lib.rs; missing {missing}, not a module {stale}")
print(f"start_from covers {sorted(expected)}")
PY

stamp "extract: charon $(charon version) / aeneas $(aeneas -version)"
rm -rf /tmp/gate-extract
sh proofs/extract.sh crates/strop-kernel /tmp/gate-extract

stamp "drift check against proofs/Extracted"
if ! diff -ru proofs/Extracted /tmp/gate-extract; then
    echo "FAIL: proofs/Extracted differs from a fresh translation of crates/strop-kernel;" >&2
    echo "      run 'sh proofs/refresh.sh' and commit the result" >&2
    exit 1
fi

stamp "lake build"
cd proofs
lake build
stamp "axiom audit"
audit="$(mktemp)"
trap 'rm -f "$audit"' EXIT
lake env lean Audit.lean >"$audit" || { cat "$audit"; exit 1; }
cat "$audit"
cd ..

stamp "claims.toml names every public function with its theorems, totality and mutants"
python3 proofs/claims_check.py check "$audit"

if [ "$mutants" = yes ]; then
    cal_mode="${TAUTEN_CALIBRATE:-lean}"
    # shellcheck disable=SC2086 # the names are words
    if [ -n "$shard" ]; then
        stamp "mutant calibration (legacy Rust replay, shard $shard)"
        python3 proofs/mutants.py --shard "$shard"
    elif [ "$cal_mode" = "lean" ]; then
        stamp "in-Lean calibration"
        if [ -n "$only_csv" ]; then
            python3 proofs/calibrate.py --proofs-dir proofs --proof-lib Kernel \
                --cal-mod Kernel.TautenCalibrate --only-mutants "$only_csv"
        else
            python3 proofs/calibrate.py --proofs-dir proofs --proof-lib Kernel \
                --cal-mod Kernel.TautenCalibrate
        fi
    else
        stamp "mutant calibration (legacy Rust replay)"
        python3 proofs/mutants.py $only
    fi
    stamp "proofs gate: OK"
else
    stamp "proofs gate: OK without the mutant calibration"
fi
