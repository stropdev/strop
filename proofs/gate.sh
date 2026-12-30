#!/usr/bin/env bash
# End-to-end proof gate for strop-kernel (tauten 2.0, #1186) and the drawing
# models (#1200):
#   1. Verify [package.metadata.charon] start_from covers every `pub mod` in strop-kernel.
#   2. Re-extract strop-kernel via Charon + Aeneas and refuse drift against proofs/Extracted/
#      (or update proofs/Extracted/ when invoked with `--update`).
#   3. Run `lake build` on Extracted, Kernel, Audit, Draw and DrawAudit
#      (axiom audit, totality & coverage check, and single-session Tauten.Calibrate).
#   4. Regenerate the drawing models' vectors and refuse drift against the file
#      `cargo test` replays (or update it with `--update`).
#
# Run inside `ghcr.io/tauten-dev/tauten-lean:v2.3.0` (directly or via `cargo tauten proofs`):
#   proofs/gate.sh [--update]
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
UPDATE="${1:-}"

started="$(date +%s)"
stamp() { echo "[$(( $(date +%s) - started ))s] $*"; }

cd "$REPO_DIR"

stamp "every kernel module is translated"
python3 - <<'PY'
import re, tomllib
with open("crates/strop-kernel/src/lib.rs") as handle:
    declared = re.findall(r"^\s*pub(?:\([^)]*\))?\s+mod\s+(\w+)\s*;", handle.read(), re.M)
with open("crates/strop-kernel/Cargo.toml", "rb") as handle:
    listed = tomllib.load(handle)["package"]["metadata"]["charon"]["start_from"]
expected = {f"strop_kernel::{module}" for module in declared}
missing, stale = sorted(expected - set(listed)), sorted(set(listed) - expected)
if missing or stale:
    raise SystemExit(
        f"FAIL: Charon start_from must name every `pub mod` in strop-kernel's "
        f"lib.rs; missing {missing}, not a module {stale}"
    )
print(f"start_from covers {sorted(expected)}")
PY

TMP_DIR="$(mktemp -d /tmp/strop-proof-gate.XXXXXX)"
trap 'rm -rf "$TMP_DIR"' EXIT

stamp "extract: charon $(charon version) / aeneas $(aeneas -version)"
sh proofs/extract.sh crates/strop-kernel "$TMP_DIR/extracted"

if [[ "$UPDATE" == "--update" ]]; then
    rm -rf proofs/Extracted
    cp -a "$TMP_DIR/extracted" proofs/Extracted
    stamp "updated proofs/Extracted"
else
    stamp "drift check against proofs/Extracted"
    if ! diff -ru proofs/Extracted "$TMP_DIR/extracted"; then
        echo "FAIL: proofs/Extracted differs from a fresh translation of crates/strop-kernel;" >&2
        echo "      run 'proofs/gate.sh --update' (or 'cargo tauten proofs --update') and commit" >&2
        exit 1
    fi
fi

stamp "lake build (Extracted, Kernel, Audit, Draw, DrawAudit + single-session Tauten.Calibrate)"
cp -a "$SCRIPT_DIR" "$TMP_DIR/proofs"
rm -rf "$TMP_DIR/proofs/.lake"
mkdir -p "$TMP_DIR/proofs/.lake"
if [[ -d /work/proofs/.lake/packages ]]; then
    ln -s /work/proofs/.lake/packages "$TMP_DIR/proofs/.lake/packages"
fi
if [[ -n "${TAUTEN_LAKE_CACHE:-}" && -d "$TAUTEN_LAKE_CACHE/build" ]]; then
    cp -a "$TAUTEN_LAKE_CACHE/build" "$TMP_DIR/proofs/.lake/build"
fi

(
    cd "$TMP_DIR/proofs"
    lake build
    stamp "drawing vectors"
    lake env lean --run Draw/Vectors.lean > "$TMP_DIR/draw-vectors.txt"
)
if [[ -n "${TAUTEN_LAKE_CACHE:-}" && -w "$TAUTEN_LAKE_CACHE" ]]; then
    rm -rf "$TAUTEN_LAKE_CACHE/build.tmp"
    cp -a "$TMP_DIR/proofs/.lake/build" "$TAUTEN_LAKE_CACHE/build.tmp"
    rm -rf "$TAUTEN_LAKE_CACHE/build"
    mv "$TAUTEN_LAKE_CACHE/build.tmp" "$TAUTEN_LAKE_CACHE/build"
fi
VECTORS=crates/strop-engine/tests/draw-vectors.txt
if [[ "$UPDATE" == "--update" ]]; then
    cp "$TMP_DIR/draw-vectors.txt" "$VECTORS"
    stamp "updated $VECTORS"
elif ! diff -u "$VECTORS" "$TMP_DIR/draw-vectors.txt" > "$TMP_DIR/draw.diff"; then
    head -n 20 "$TMP_DIR/draw.diff" >&2
    echo "FAIL: $VECTORS differs from what the models in proofs/Draw answer;" >&2
    echo "      run 'sh proofs/refresh.sh' and commit it" >&2
    exit 1
fi
stamp "proofs/gate.sh: PASSED"
