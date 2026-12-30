#!/bin/sh
# Regenerate proofs/Extracted/ from crates/strop-kernel inside the pinned
# tauten-lean image and copy the result out as host-owned files. Commit the
# result; the gate refuses any drift between the crate and the translation.
set -eu
cd "$(dirname "$0")/.."
image="${STROP_PROOF_IMAGE:-ghcr.io/tauten-dev/tauten-lean:v2.3.0}"
fresh="$(mktemp)"
trap 'rm -f "$fresh"' EXIT
docker run --rm --platform linux/amd64 --network none \
    -v "$PWD:/src:ro" -w /src "$image" \
    sh -c 'sh proofs/extract.sh crates/strop-kernel /tmp/fresh >&2 && tar -C /tmp/fresh -cf - .' > "$fresh"
rm -rf proofs/Extracted
mkdir -p proofs/Extracted
tar -C proofs/Extracted -xf "$fresh"
echo "refreshed: proofs/Extracted ($(ls proofs/Extracted | tr '\n' ' '))"
