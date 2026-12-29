#!/bin/sh
# The kernel proofs gate (#507, #1186): runs `cargo-tauten proofs`
# (`proofs/gate.sh`: Charon/Aeneas extraction drift check, Lean 4 build,
# axiom/totality/coverage audit, and single-session Tauten.Calibrate) inside
# `ghcr.io/tauten-dev/tauten-lean:v2.1.0` with no network access.
#
#   sh .github/scripts/proofs-ci.sh           # full proofs gate (~60s)
#   sh .github/scripts/proofs-ci.sh --image   # print the pinned image
#
# STROP_PROOFS_IMAGE overrides the image for a bump that has not landed yet.
set -eu
image=${STROP_PROOFS_IMAGE:-ghcr.io/tauten-dev/tauten-lean:v2.1.0}
root=$(cd "$(dirname "$0")/../.." && pwd)
case "${1:-}" in
    --image) echo "$image"; exit 0 ;;
    "") ;;
    *) echo "usage: proofs-ci.sh [--image]" >&2; exit 2 ;;
esac
exec docker run --rm --platform linux/amd64 --network none \
    -v "$root:/src:ro" -w /src \
    "$image" cargo-tauten proofs
