#!/bin/sh
# Regenerate proofs/Extracted/ from crates/strop-kernel, and the drawing models'
# vectors from proofs/Draw, inside the pinned tauten-lean image and copy the
# results out as host-owned files. Commit them; the gate refuses any drift.
set -eu
cd "$(dirname "$0")/.."
image="${STROP_PROOF_IMAGE:-ghcr.io/tauten-dev/tauten-lean:v2.10.0}"
fresh="$(mktemp)"
trap 'rm -f "$fresh"' EXIT
docker run --rm --platform linux/amd64 --network none \
    -v "$PWD:/src:ro" -w /src "$image" \
    sh -c 'mkdir /tmp/fresh && cp -r Cargo.toml tauten.toml crates proofs /tmp/fresh && cd /tmp/fresh \
        && CARGO_NET_OFFLINE=true cargo-tauten proofs extract >&2 && tar -C proofs/Extracted -cf - .' > "$fresh"
rm -rf proofs/Extracted
mkdir -p proofs/Extracted
tar -C proofs/Extracted -xf "$fresh"
echo "refreshed: proofs/Extracted ($(ls proofs/Extracted | tr '\n' ' '))"

vectors=crates/strop-engine/tests/draw-vectors.txt
docker run --rm --platform linux/amd64 --network none \
    -v "$PWD:/src:ro" -w /src "$image" \
    sh -c 'cp -a proofs /tmp/proofs && rm -rf /tmp/proofs/.lake && mkdir /tmp/proofs/.lake \
        && ln -s /work/proofs/.lake/packages /tmp/proofs/.lake/packages \
        && cd /tmp/proofs && lake build Draw >&2 && lake env lean --run Draw/Vectors.lean' > "$fresh"
cp "$fresh" "$vectors"
echo "refreshed: $vectors"
