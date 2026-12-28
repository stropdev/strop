#!/bin/sh
# One hosted-CI gate lane, run in the Dockerfile's `ci-env` image (same Alpine
# musl toolchain, Neovim, ripgrep and sshd as the Compose `test` gate) against
# the checkout and a target/registry cache restored by actions/cache. BuildKit
# cache mounts do not persist across hosted runners, so the gate's RUN steps
# cannot reuse dependency builds there; bind mounts can. Local qualification
# is unchanged: `docker compose run --build --rm test` runs all lanes.
#   usage: ci-lane.sh IMAGE CACHE_DIR (absolute, outside the checkout) lint|unit|differential|unit-differential|loom|ssh-pythonfree
set -eu
image=$1 cache=$2 lane=$3
mkdir -p "$cache/target" "$cache/registry" "$cache/git"
# The Dockerfile owns the Loom campaign count; read it rather than copy it.
loom_tests=$(sed -n 's/^ARG LOOM_TESTS=//p' Dockerfile)
case "$lane" in
    ssh-pythonfree)
        # Same command as the Dockerfile `ssh-pythonfree` stage.
        cmd='! command -v python && ! command -v python2 && ! command -v python3 \
            && STROP_REQUIRE_SSH_TESTS=1 cargo test --locked --no-fail-fast -p strop-editor \
                --test ssh_exec --test remote_ssh -- --test-threads=1'
        ;;
    *) cmd="strop-gate $lane" ;;
esac
# Debug info off: the gates never read it, and emitting and linking it is a
# large share of a cold workspace build on a 4-core runner.
exec docker run --rm \
    -v "$PWD:/app" \
    -v "$PWD/.github/scripts/gate.sh:/usr/local/bin/strop-gate:ro" \
    -v "$cache/target:/cache/target" \
    -v "$cache/registry:/usr/local/cargo/registry" \
    -v "$cache/git:/usr/local/cargo/git" \
    --tmpfs /tmp/strop-differential \
    -e LOOM_TESTS="$loom_tests" \
    -e DIFF_SWEEP_FULL \
    -e CARGO_TERM_COLOR=never \
    -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0 \
    -e RUSTFLAGS="-C link-arg=-fuse-ld=mold" \
    -e GIT_CONFIG_COUNT=1 -e GIT_CONFIG_KEY_0=safe.directory -e GIT_CONFIG_VALUE_0='*' \
    "$image" sh -c "$cmd"
