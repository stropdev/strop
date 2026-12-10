#!/bin/sh
# The binary users download, tested as more than one line (#520).
#   tests/packaged-binary.sh BINARY
# BINARY is the strop extracted from the release tarball. Every other test runs
# a debug build, with debug_assert and overflow checks live; the packaged
# musl release build has neither. The same suites run here against it
# (STROP_BIN replaces the cargo-built binary): the acceptance corpus, a seeded
# 500-case sample of the Neovim differential, one --ui-stdio hello and frame
# exchange whose wire log (--bridge-log) models/validate_trace.py must accept,
# and one PTY start and quit. Any failure blocks the package; budgets stay
# advisory and are not measured here.
#   STROP_TLC_IMAGE   the TLC image (default strop-tlc, built from models/ if missing)
#   STROP_SAMPLE_SEED the differential sample's seed (default: the commit's first 8 hex digits)
set -eu
BINARY=${1:?usage: packaged-binary.sh BINARY}
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
case "$BINARY" in /*) ;; *) BINARY=$PWD/$BINARY ;; esac
[ -x "$BINARY" ] || { echo "packaged binary is not executable: $BINARY" >&2; exit 1; }
command -v nvim >/dev/null || { echo "the differential needs nvim on PATH" >&2; exit 1; }
SEED=${STROP_SAMPLE_SEED:-$(printf '%d' "0x$(git rev-parse HEAD | cut -c1-8)")}
IMAGE=${STROP_TLC_IMAGE:-strop-tlc}
LOGS=$(mktemp -d "${TMPDIR:-/tmp}/strop-packaged.XXXXXX")
trap 'rm -rf "$LOGS"' EXIT HUP INT TERM
export STROP_BIN="$BINARY"
# The tests would otherwise spawn their own build of strop; make sure they
# test this one by asking it who it is.
"$BINARY" --version

echo "packaged: acceptance corpus"
cargo test --locked -p strop-editor --test acceptance

echo "packaged: differential, 500 cases, seed $SEED"
STROP_REQUIRE_NVIM=1 DIFF_SAMPLE=500 DIFF_SEED="$SEED" \
    cargo test --locked -p strop-editor --test differential differential_vs_nvim

echo "packaged: --ui-stdio exchange with the wire log"
mkdir "$LOGS/bridge"
STROP_BRIDGE_LOG_DIR="$LOGS/bridge" \
    cargo test --locked -p strop-editor --test ui_stdio bridge_log_session
set -- "$LOGS"/bridge/*.jsonl
[ -e "$1" ] || { echo "the packaged binary wrote no wire log" >&2; exit 1; }
if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build -f models/Dockerfile --target tlc -t "$IMAGE" models
fi
python3 models/validate_trace.py --image "$IMAGE" "$@"

echo "packaged: PTY start and quit"
cargo test --locked -p strop-editor --test terminal_editor \
    quitting_on_scratch_forgets_closed_buffers

echo "packaged binary: all passed"
