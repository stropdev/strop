#!/bin/sh
# The kernel proofs gate on a hosted runner (#507).
#
#   sh .github/scripts/proofs-ci.sh               # every stage but the mutants (pull requests)
#   sh .github/scripts/proofs-ci.sh --mutants     # the whole gate (release qualification does this locally)
#   sh .github/scripts/proofs-ci.sh --mutants --shard i/N   # the gate with the i-th of N slices of the mutants
#                                                           # (the nightly matrix; PROOF_MUTANT_DEADLINE bounds it)
#   sh .github/scripts/proofs-ci.sh --image       # print the pinned image
#
# Runs proofs/gate.sh in tauten's public toolchain image: same Lean, Aeneas
# and Charon pins as proofs/Dockerfile, with mathlib already built under
# /work/proofs/.lake, so nothing is compiled that is not strop's own. The
# checkout is mounted read-only and copied over the Lean project the image
# carries; `.lake` (the dependencies) stays. Needs about 20 GB of disk for the
# unpacked image.
#
# STROP_PROOFS_IMAGE overrides the image, for a bump that has not landed yet.
set -eu
image=${STROP_PROOFS_IMAGE:-ghcr.io/tauten-dev/proofs-toolchain:lean-4.35.0-aeneas-c5eb4a2-charon-8cae8fd}
root=$(cd "$(dirname "$0")/../.." && pwd)
case "${1:-}" in
    --image) echo "$image"; exit 0 ;;
    --mutants)
        case "${2:-}" in
            "") gate_args="" ;;
            --shard) [ -n "${3:-}" ] || { echo "usage: --mutants --shard i/N" >&2; exit 2; }
                     gate_args="--shard $3" ;;
            *) echo "usage: proofs-ci.sh --mutants [--shard i/N]" >&2; exit 2 ;;
        esac ;;
    "") gate_args="--no-mutants" ;;
    *) echo "usage: proofs-ci.sh [--mutants|--image]" >&2; exit 2 ;;
esac
exec docker run --rm --platform linux/amd64 --network none \
    -v "$root:/src:ro" -e GATE_ARGS="$gate_args" -e TAUTEN_CALIBRATE -e PROOF_MUTANT_JOBS -e PROOF_MUTANT_DEADLINE \
    "$image" sh -c '
        set -eu
        cd /work
        # tauten'"'"'s own Lean project goes; its prebuilt dependencies stay
        rm -rf proofs/Extracted proofs/Kernel proofs/lakefile.toml proofs/lake-manifest.json proofs/lean-toolchain
        mkdir -p crates
        cp /src/Cargo.toml Cargo.toml
        cp -R /src/crates/strop-kernel crates/strop-kernel
        (cd /src/proofs && tar --exclude=./.lake -cf - .) | tar -C proofs -xf -
        exec sh proofs/gate.sh $GATE_ARGS
    '
