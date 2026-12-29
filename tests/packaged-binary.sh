#!/bin/sh
# The binary users download, tested as more than one line (#520, #1196).
#   tests/packaged-binary.sh BINARY
# BINARY is the strop extracted from the release tarball. Every other test runs
# a debug build, with debug_assert and overflow checks live; the packaged
# musl release build has neither. The same suites run here against it
# (STROP_BIN replaces the cargo-built binary): the acceptance corpus, a seeded
# 500-case sample of the Neovim differential, one --ui-stdio hello and frame
# exchange whose wire log (--bridge-log) models/validate_trace.py must accept,
# and one PTY start and quit. Any failure blocks the package; budgets stay
# advisory and are not measured here.
#
# By default, runs the prebuilt test binaries from `strop-test:latest` inside
# Docker (no host `target/` directory, no host `cargo` or `nvim` required) and
# validates the wire log in a single `strop-tlc` container. Set
# `STROP_PACKAGED_HOST=1` to run via host `cargo test` instead.
#   STROP_TLC_IMAGE   the TLC image (default strop-tlc, built from models/ if missing)
#   STROP_TEST_IMAGE  the test image carrying /app/test-bins (default strop-test:latest)
#   STROP_SAMPLE_SEED the differential sample's seed (default: the commit's first 8 hex digits)
set -eu
BINARY=${1:?usage: packaged-binary.sh BINARY}
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
case "$BINARY" in /*) ;; *) BINARY=$PWD/$BINARY ;; esac
[ -x "$BINARY" ] || { echo "packaged binary is not executable: $BINARY" >&2; exit 1; }
SEED=${STROP_SAMPLE_SEED:-$(printf '%d' "0x$(git rev-parse HEAD | cut -c1-8)")}
IMAGE=${STROP_TLC_IMAGE:-strop-tlc}
TEST_IMAGE=${STROP_TEST_IMAGE:-strop-test:latest}
LOGS=$(mktemp -d "${TMPDIR:-/tmp}/strop-packaged.XXXXXX")
chmod 0777 "$LOGS"
trap 'rm -rf "$LOGS"' EXIT HUP INT TERM
mkdir -p "$LOGS/bridge"
chmod 0777 "$LOGS/bridge"

# The tests would otherwise spawn their own build of strop; make sure they
# test this one by asking it who it is.
"$BINARY" --version

if [ -n "${STROP_PACKAGED_HOST:-}" ]; then
    command -v nvim >/dev/null || { echo "the differential needs nvim on PATH" >&2; exit 1; }
    export STROP_BIN="$BINARY"
    echo "packaged: acceptance corpus"
    cargo test --locked -p strop-editor --test acceptance

    echo "packaged: differential, 500 cases, seed $SEED"
    STROP_REQUIRE_NVIM=1 DIFF_SAMPLE=500 DIFF_SEED="$SEED" \
        cargo test --locked -p strop-editor --test differential differential_vs_nvim

    echo "packaged: --ui-stdio exchange with the wire log"
    STROP_BRIDGE_LOG_DIR="$LOGS/bridge" \
        cargo test --locked -p strop-editor --test ui_stdio bridge_log_session

    echo "packaged: PTY start and quit"
    cargo test --locked -p strop-editor --test terminal_editor \
        quitting_on_scratch_forgets_closed_buffers
else
    if ! docker image inspect "$TEST_IMAGE" >/dev/null 2>&1; then
        docker compose build test
    fi
    docker run --rm --tmpfs /tmp/strop-differential \
        -v "$BINARY:/packaged/strop:ro" \
        -v "$LOGS/bridge:/logs/bridge" \
        -e STROP_BIN=/packaged/strop \
        -e STROP_DIFF_TMPDIR=/tmp/strop-differential \
        -e STROP_REQUIRE_NVIM=1 \
        -e DIFF_SAMPLE=500 \
        -e DIFF_SEED="$SEED" \
        "$TEST_IMAGE" sh -eu -c '
            echo "packaged: acceptance corpus"
            /app/test-bins/acceptance
            echo "packaged: differential, 500 cases, seed $DIFF_SEED"
            /app/test-bins/differential differential_vs_nvim
            echo "packaged: --ui-stdio exchange with the wire log"
            STROP_BRIDGE_LOG_DIR=/logs/bridge /app/test-bins/ui_stdio bridge_log_session
            echo "packaged: PTY start and quit"
            /app/test-bins/terminal_editor quitting_on_scratch_forgets_closed_buffers
        '
fi

set -- "$LOGS"/bridge/*.jsonl
[ -e "$1" ] || { echo "the packaged binary wrote no wire log" >&2; exit 1; }
if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build -f models/Dockerfile --target tlc -t "$IMAGE" models
fi
docker run --rm -u "$(id -u):$(id -g)" \
    -v "$ROOT/models:/models:ro" \
    -v "$LOGS/bridge:/logs/bridge:ro" \
    "$IMAGE" sh -eu -c 'python3 /models/validate_trace.py --jar /tla/tla2tools.jar /logs/bridge/*.jsonl'

echo "packaged binary: all passed"
