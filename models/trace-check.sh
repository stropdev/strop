#!/bin/sh
# Trace validation of the bridge (#515, RFC V5) and session server (#999, #1196),
# from the repository root:
#   models/trace-check.sh IMAGE [base]
#   IMAGE is the TLC image: docker build -f models/Dockerfile --target tlc -t IMAGE models
#
# 1. The `--ui-stdio`, conformance (#486) and session (#405, #999) integration tests
#    run with wire logging enabled; every server writes its wire logs. Each connection
#    log must be a behaviour of models/Bridge.tla, and each multi-connection session
#    must be a behaviour of models/Detach.tla.
#    When `strop-test:latest` is available (and STROP_TRACE_HOST is unset), wire logs
#    are generated inside the container using its prebuilt `/app/test-bins/` (zero
#    host `target/` creation). All logs are validated in parallel inside a single
#    `$image` container using `--jar /tla/tla2tools.jar`.
# 2. The validators must bite: servers with one broken transition must write logs the
#    models reject (and for Detach, naming the violated DETACH rule).
set -eu
image=${1:?usage: trace-check.sh IMAGE}
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
logs=$(mktemp -d)
chmod 0777 "$logs"
trap 'rm -rf "$logs"' EXIT HUP INT TERM

mkdir -p "$logs/ok" "$logs/session-ok"
chmod 0777 "$logs/ok" "$logs/session-ok"

run_in_tlc() {
    docker run --rm -u "$(id -u):$(id -g)" \
        -v "$root/models:/models:ro" \
        -v "$logs:/logs:ro" \
        "$image" "$@"
}

if [ -z "${STROP_TRACE_HOST:-}" ] && docker image inspect strop-test:latest >/dev/null 2>&1; then
    docker run --rm -u "$(id -u):$(id -g)" \
        -v "$logs:/logs" \
        -e STROP_BIN=/app/test-bins/strop \
        strop-test:latest sh -eu -c '
            STROP_BRIDGE_LOG_DIR=/logs/ok /app/test-bins/ui_stdio
            STROP_BRIDGE_LOG_DIR=/logs/ok /app/test-bins/conformance
            STROP_SESSION_BRIDGE_LOG_DIR=/logs/session-ok /app/test-bins/session
        '
else
    STROP_BRIDGE_LOG_DIR=$logs/ok cargo test --locked -p strop-editor --test ui_stdio
    STROP_BRIDGE_LOG_DIR=$logs/ok cargo test --locked -p strop-editor --test conformance
    STROP_SESSION_BRIDGE_LOG_DIR=$logs/session-ok cargo test --locked -p strop-editor --test session
fi

run_in_tlc sh -eu -c '
    python3 /models/validate_trace.py --jar /tla/tla2tools.jar /logs/ok/*.jsonl /logs/session-ok/*.*
    python3 /models/validate_detach_trace.py --jar /tla/tla2tools.jar /logs/session-ok/*.*
'

# `base`: only the positive wire-log checks. The mutant rebuilds run on demand / nightly.
[ "${2:-}" = base ] && exit 0

for mutant in early-flight frame-seq-stuck; do
    mkdir -p "$logs/$mutant"
    # The mutant server fails the test's own assertions; the log is what counts.
    STROP_BRIDGE_LOG_DIR=$logs/$mutant cargo test --locked -p strop-editor \
        --features "mutant-$mutant" --test ui_stdio bridge_log_session || true
    run_in_tlc sh -eu -c "python3 /models/validate_trace.py --expect reject --jar /tla/tla2tools.jar /logs/$mutant/*.jsonl"
done

check_session_mutant() {
    mutant=$1
    test_name=$2
    rule=$3
    mkdir -p "$logs/$mutant"
    STROP_SESSION_BRIDGE_LOG_DIR=$logs/$mutant cargo test --locked -p strop-editor \
        --features "mutant-$mutant" --test session "$test_name" || true
    run_in_tlc sh -eu -c "python3 /models/validate_detach_trace.py --expect reject --expect-rule '$rule' --jar /tla/tla2tools.jar /logs/$mutant/*.*"
}

check_session_mutant takeover-wrong-kind a_second_attach_takes_over_and_a_refused_one_does_not DETACH-3
check_session_mutant detach-unagreed detach_without_capability_is_refused_and_session_continues DETACH-4
check_session_mutant stale-input displaced_client_input_is_never_applied DETACH-6
