#!/bin/sh
# `[gate] command` of proofs/claims.toml (#508): build the proofs gate image
# from this tree and run the unchanged gate (proofs/gate.sh) through
# proofs/tauten_gate.py, which prints the TAUTEN-PROOFS result lines
# `cargo tauten proofs` reads. Progress goes to stderr, result lines to stdout.
# Run from the workspace root. STROP_PROOFS_IMAGE overrides the image tag.
#
# The toolchain is identified by the ID of the image's `deps` stage (Lean,
# Lake, mathlib, Charon, Aeneas; not the tree, which the `gate` stage adds),
# passed on as the `proofs-image` tool line. Both builds drop BuildKit's
# provenance attestation, whose timestamps would otherwise give a fully cached
# rebuild a new image ID.
set -u
cd "$(dirname "$0")/.."
image=${STROP_PROOFS_IMAGE:-strop-proofs:tauten}
missing() {
    printf 'TAUTEN-PROOFS {"detail": "%s", "stage": "tools", "status": "missing"}\n' "$1"
    exit 3
}
command -v docker >/dev/null 2>&1 || missing "docker is not installed"
docker info >/dev/null 2>&1 || missing "the docker daemon is not reachable"
docker build --platform linux/amd64 --provenance=false --sbom=false -f proofs/Dockerfile --target deps \
    -t "$image-deps" . >&2 || missing "building the proofs toolchain image failed (see stderr)"
toolchain=$(docker image inspect --format '{{.Id}}' "$image-deps") \
    || missing "the proofs toolchain image has no ID"
docker build --platform linux/amd64 --provenance=false --sbom=false -f proofs/Dockerfile --target gate \
    -t "$image" . >&2 || missing "building the proofs image failed (see stderr)"
exec docker run --rm --platform linux/amd64 --network none \
    -e TAUTEN_PROOFS_IMAGE_ID="$toolchain" \
    -e TAUTEN_CALIBRATE \
    "$image" python3 proofs/tauten_gate.py "$@"
