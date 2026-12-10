#!/bin/sh
# Trace validation of the bridge (#515, RFC V5), from the repository root:
#   models/trace-check.sh IMAGE [base]   IMAGE is the TLC image: docker build -f models/Dockerfile --target tlc -t IMAGE models
#
# 1. The `--ui-stdio` integration tests and the conformance scenarios (#486,
#    tests/conformance) run with STROP_BRIDGE_LOG_DIR set; every server writes its
#    wire log. Each log must be a behaviour of models/Bridge.tla.
# 2. The validator must bite: the same session against a server with one
#    transition of `strop_bridge::frames::Frames` broken must write a log the
#    model rejects (a second frame before the acknowledgement; a repeated number).
set -eu
image=${1:?usage: trace-check.sh IMAGE}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT HUP INT TERM

mkdir "$logs/ok"
STROP_BRIDGE_LOG_DIR=$logs/ok cargo test --locked -p strop-editor --test ui_stdio
STROP_BRIDGE_LOG_DIR=$logs/ok cargo test --locked -p strop-editor --test conformance
python3 models/validate_trace.py --image "$image" "$logs"/ok/*.jsonl

# `base` (every pull request): only the first half. The mutant rebuilds run
# in the nightly workflow.
[ "${2:-}" = base ] && exit 0

for mutant in early-flight frame-seq-stuck; do
    mkdir "$logs/$mutant"
    # The mutant server fails the test's own assertions; the log is what counts.
    STROP_BRIDGE_LOG_DIR=$logs/$mutant cargo test --locked -p strop-editor \
        --features "mutant-$mutant" --test ui_stdio bridge_log_session || true
    python3 models/validate_trace.py --expect reject --image "$image" "$logs/$mutant"/*.jsonl
done
