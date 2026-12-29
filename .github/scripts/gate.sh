#!/bin/sh
# The blocking test gate, by lane (#492). The Dockerfile `test` stage runs the
# lanes named in LANES. Locally all four run in order; CI runs each lane in
# its own job, in parallel. A lane is one cargo build profile:
#   lint          fmt and clippy -D warnings
#   unit          every workspace test except the Neovim differential
#   differential  the Neovim differential (one #[test], about 200 s)
#   unit-differential  both, in one job and one target directory (CI)
#   loom          the Loom campaign over the shipped synchronization seams
# A Loom name filter matching nothing passes silently, so the lane counts the
# campaigns it selects and refuses any number but LOOM_TESTS: a renamed or
# cfg'd-out campaign fails, and a new one is counted by bumping the number.
set -eu
: "${LOOM_TESTS:?}"
test_env() {
    STROP_DIFF_TMPDIR=/tmp/strop-differential STROP_REQUIRE_SSH_TESTS=1 \
        STROP_REQUIRE_NVIM=1 STROP_JOBS_BUDGET_MS=300000 "$@"
}
for lane in "$@"; do
    echo "== gate lane: $lane"
    case "$lane" in
        lint)
            cargo fmt --check
            python3 .github/scripts/session-gate.py
            python3 .github/scripts/edit-gate.py
            python3 .github/scripts/gate-levels.py
            python3 .github/scripts/engine-ratchets.py
            python3 .github/scripts/test_mock_compare.py
            cargo clippy --locked --workspace --all-targets -- -D warnings
            ;;
        unit)
            test_env cargo test --locked --workspace -- --skip differential_vs_nvim
            ;;
        differential)
            test_env cargo test --locked -p strop-editor --test differential
            ;;
        # Both in one job (CI), one build, the two runs overlapped. A separate
        # job compiled the differential test binary again from its own cache
        # and, with the account's concurrent-job limit, queued behind the rest.
        # The differential mostly waits on Neovim, so it overlaps with the unit
        # tests without taking cores from them.
        unit-differential)
            test_env cargo test --locked --workspace --no-run
            test_env cargo test --locked -p strop-editor --test differential &
            differential=$!
            status=0
            test_env cargo test --locked --workspace -- --skip differential_vs_nvim || status=1
            wait "$differential" || status=1
            [ "$status" -eq 0 ] || exit 1
            STROP_BIN="${CARGO_TARGET_DIR:-target}/debug/strop" python3 .github/scripts/mock-compare.py gate
            ;;
        loom)
            export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}/loom" RUSTFLAGS="${RUSTFLAGS:+${RUSTFLAGS} }--cfg strop_loom"
            found=$(cargo test --locked -p strop-core -p strop-engine -p strop-lsp -p strop-picker -p strop-host -p strop-remote -p strop-server --features strop-engine/test-support loom -- --list \
                | grep -c ': test$' || true)
            if [ "$found" -ne "$LOOM_TESTS" ]; then
                echo "Loom lane matched $found tests, expected $LOOM_TESTS" >&2
                exit 1
            fi
            cargo test --locked -p strop-core -p strop-engine -p strop-lsp -p strop-picker -p strop-host -p strop-remote -p strop-server --features strop-engine/test-support loom
            ;;
        *)
            echo "unknown gate lane: $lane" >&2
            exit 2
            ;;
    esac
done
