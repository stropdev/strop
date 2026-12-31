#!/bin/sh
# The tauten 2.11 gate (#1186, #1197): compiler-backed MIR/HIR analysis via
# `ghcr.io/tauten-dev/tauten-cli:v2.11.1` (`tauten.toml`, transitive persisted
# lock `tauten-persisted.lock`, structural budgets, FFI/protocol checks, zero baseline).
#
# usage: tauten-gate.sh [CARGO_TAUTEN]
# Without an argument, runs `ghcr.io/tauten-dev/tauten-cli:v2.11.1` in Docker.
# With a local `cargo-tauten` path/name, invokes it directly.
set -eu
image=${STROP_TAUTEN_IMAGE:-ghcr.io/tauten-dev/tauten-cli:v2.11.1}
root=$(cd "$(dirname "$0")/../.." && pwd)

case "${1:-}" in
    --image) echo "$image"; exit 0 ;;
esac

if [ "$#" -ge 1 ]; then
    tauten=$1
    cd "$root"
    exec "$tauten" check
fi

if [ -n "${STROP_TAUTEN_CACHE_DIR:-}" ]; then
    mkdir -p "$STROP_TAUTEN_CACHE_DIR/cargo" "$STROP_TAUTEN_CACHE_DIR/target"
    cargo_vol="$STROP_TAUTEN_CACHE_DIR/cargo:/root/.cargo"
    target_vol="$STROP_TAUTEN_CACHE_DIR/target:/tauten-target"
else
    cargo_vol="strop-tauten-v2-cargo:/root/.cargo"
    target_vol="strop-tauten-v211-target:/tauten-target"
fi

exec docker run --rm \
    -v "$root:/workspace:ro" \
    -v "$cargo_vol" \
    -v "$target_vol" \
    -w /workspace \
    "$image" sh -eu -c '
        for f in /tauten-target/facts/*.facts.json; do
            [ -e "$f" ] || continue
            crate=${f##*/}
            crate=${crate%.facts.json}
            crate=${crate%-lib}
            crate=${crate%-bin}
            grep -q "^\[components\.$crate\]" /workspace/tauten.toml || rm -f "$f"
        done
        cargo-tauten check --target-dir /tauten-target
        exec cargo-tauten effects --no-extract --target-dir /tauten-target --lock
    '
