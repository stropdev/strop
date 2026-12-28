#!/bin/sh
# The tauten 2.0 gate (#1186): compiler-backed MIR/HIR analysis via
# `ghcr.io/tauten-dev/tauten-cli:v2.0.3` (`tauten.toml`, transitive persisted
# lock `tauten-persisted.lock`, FFI/protocol checks, zero baseline).
#
# usage: tauten-gate.sh [CARGO_TAUTEN]
# Without an argument, runs `ghcr.io/tauten-dev/tauten-cli:v2.0.3` in Docker
# (using ZIG if set, or installing Zig inside the container when needed for
# strop-terminal-io). With a local `cargo-tauten` path/name, invokes it directly.
set -eu
image=${STROP_TAUTEN_IMAGE:-ghcr.io/tauten-dev/tauten-cli:v2.0.3}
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
    target_vol="strop-tauten-v2-target:/tauten-target"
fi

if [ -n "${ZIG:-}" ] && [ -x "$ZIG" ]; then
    zig_dir=$(dirname "$ZIG")
    zig_name=$(basename "$ZIG")
    exec docker run --rm \
        -v "$root:/workspace:ro" \
        -v "$zig_dir:/opt/strop-zig:ro" \
        -v "$cargo_vol" \
        -v "$target_vol" \
        -w /workspace \
        -e "ZIG=/opt/strop-zig/$zig_name" \
        "$image" cargo-tauten check --target-dir /tauten-target
fi

exec docker run --rm \
    -v "$root:/workspace:ro" \
    -v "$cargo_vol" \
    -v "$target_vol" \
    -w /workspace \
    "$image" sh -c '
        set -eu
        sh /workspace/.github/scripts/install-zig.sh /opt/strop-zig
        export ZIG=/opt/strop-zig/zig
        exec cargo-tauten check --target-dir /tauten-target
    '
