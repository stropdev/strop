# syntax=docker/dockerfile:1
# Static musl build and the gates (plans/0002, plans/0086 §8). rust:alpine's
# host triple IS musl, so plain `cargo build` is static. build-base compiles
# tree-sitter's C; ripgrep serves the grep worker's tests; neovim is the
# differential harness's oracle (plans/0006). rustls only: a dependency that
# drags in openssl is a bug (AGENTS.md).
#
# Base images are pinned by digest (tag kept as a label). To bump, take the
# new digest from `docker buildx imagetools inspect <image>:<tag>`, update tag
# and digest together, and run every compose gate.
#
# BuildKit cache mounts keep the cargo registry and the target directory
# across builds, so a source edit recompiles the workspace, not the 700+
# locked dependencies. Stages that need build products in the image (bin,
# release) copy them out of the cached target directory explicitly.

FROM rust:alpine@sha256:1716b3aa042d735f4566d14dc54e8037de9d69556e2d5dd58131d93a613d173d AS toolchain
RUN apk add --no-cache build-base mold git ripgrep neovim less curl ca-certificates xz \
    && rustup component add clippy rustfmt
ENV CARGO_TARGET_DIR=/cache/target
WORKDIR /app

# The toolchain plus the sshd the SSH suites provision, and python3 for the
# other integration suites; no sources. Hosted CI builds just this stage (its
# layers cached) and runs the gate lanes in it against the checkout and a
# restored target cache (.github/workflows/ci.yml): BuildKit cache mounts do
# not survive across hosted runners. Local qualification never uses it.
FROM toolchain AS ci-env
RUN apk add --no-cache openssh-client openssh-server openssh-sftp-server python3

# The same without python3, for the Python-free SSH gate in CI.
FROM toolchain AS ci-env-pythonfree
RUN apk add --no-cache openssh-client openssh-server openssh-sftp-server

FROM toolchain AS builder
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY docs ./docs

# The gate: fmt, clippy -D warnings, the workspace tests (including the real
# sshd suites and the Neovim differential) and the Loom campaign, as the lanes
# of .github/scripts/gate.sh. LANES picks them: all four by default (local
# qualification); CI builds this stage once per lane, in parallel jobs (#492).
# Deriving from `ci-env` keeps `apk add` cached across source edits, and
# dropping the blind `touch` lets Cargo recompile only dirty crates in the
# stage-scoped BuildKit target cache (#1174).
FROM ci-env AS test
ARG LOOM_TESTS=25
ARG LANES="lint unit-differential loom"
ARG CACHE_NS=default
COPY .github/scripts/gate.sh /usr/local/bin/strop-gate
COPY .github/scripts/session-gate.py .github/scripts/edit-gate.py \
     .github/scripts/gate-levels.py .github/scripts/engine-ratchets.py \
     .github/scripts/mock-compare.py .github/scripts/test_mock_compare.py \
     .github/scripts/
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY docs ./docs
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-test-v2-${CACHE_NS},sharing=locked \
    --mount=type=tmpfs,target=/tmp/strop-differential \
    RUSTFLAGS="-C link-arg=-fuse-ld=mold" \
    CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
    LOOM_TESTS=$LOOM_TESTS strop-gate $LANES \
    && mkdir -p /app/test-bins \
    && if [ -x /cache/target/debug/strop ]; then install -m755 /cache/target/debug/strop /app/test-bins/strop; fi \
    && RUSTFLAGS="-C link-arg=-fuse-ld=mold" \
       CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
       cargo test --locked -p strop-editor \
         --test remote_ssh --test ssh_exec --test acceptance --test differential \
         --test ui_stdio --test conformance --test terminal_editor --test session \
         --no-run --message-format=json \
       | python3 -c 'import json,shutil,sys; want={"remote_ssh","ssh_exec","acceptance","differential","ui_stdio","conformance","terminal_editor","session"}; [shutil.copy2(m["executable"], "/app/test-bins/" + m["target"]["name"]) for l in sys.stdin if l.startswith("{") for m in [json.loads(l)] if m.get("executable") and (m.get("target") or {}).get("name") in want]' \
    && if [ ! -x /app/test-bins/strop ]; then \
         RUSTFLAGS="-C link-arg=-fuse-ld=mold" CARGO_PROFILE_DEV_DEBUG=0 \
           cargo build --locked -p strop-editor --bin strop \
         && install -m755 /cache/target/debug/strop /app/test-bins/strop; \
       fi

# Remote editing over plain SSH on a host with no Python interpreter:
# OpenSSH, rg and git on the Rust builder, never python3. Reuses the musl test
# binaries compiled by `test` instead of compiling the workspace twice (#1196).
FROM ci-env-pythonfree AS ssh-pythonfree
COPY --from=test /app/test-bins/strop /app/test-bins/remote_ssh /app/test-bins/ssh_exec /app/test-bins/
RUN ! command -v python && ! command -v python2 && ! command -v python3 \
    && STROP_BIN=/app/test-bins/strop STROP_REQUIRE_SSH_TESTS=1 /app/test-bins/ssh_exec --test-threads=1 \
    && STROP_BIN=/app/test-bins/strop STROP_REQUIRE_SSH_TESTS=1 /app/test-bins/remote_ssh --test-threads=1

# Remote latency measurement (plan 0090 §7), not a gate: open, save,
# search, Git and terminal echo over plain ssh exec + SFTP on one
# multiplexed master, over a loopback sshd, in release. DELAY_MS adds
# netem delay each way on loopback (needs NET_ADMIN).
FROM ci-env-pythonfree AS ssh-bench
ARG CACHE_NS=default
RUN apk add --no-cache iproute2-tc
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY docs ./docs
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-ssh-bench-v2-${CACHE_NS},sharing=locked \
    cargo test --release --locked -p strop-editor --test ssh_exec --no-run --message-format=json \
        | sed -n 's/.*"executable":"\([^"]*ssh_exec[^"]*\)".*/\1/p' > /tmp/bench-exe \
    && install -D -m755 "$(cat /tmp/bench-exe)" /app/bench/ssh_exec
ENV STROP_REQUIRE_SSH_TESTS=1 STROP_SSH_EXEC_BENCH=1
CMD ["sh", "-c", "if [ -n \"$DELAY_MS\" ]; then tc qdisc add dev lo root netem delay \"${DELAY_MS}ms\"; fi; exec /app/bench/ssh_exec --exact bench::remote_latency_over_real_sshd --nocapture --test-threads=1"]

# Stripped static release binary. The gate: no NEEDED shared libraries and a
# static ELF (readelf NEEDED is the truth; `ldd` lies on static-pie musl).
FROM builder AS release
ARG CACHE_NS=default
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-release-v2-${CACHE_NS},sharing=locked \
    cargo build --release --locked -p strop-editor \
    && install -D -m755 /cache/target/release/strop /app/target/release/strop \
    && install -D -m755 /cache/target/release/strop-dev /app/target/release/strop-dev \
    && install -D -m755 /cache/target/release/strop /app/target/release/strop.unstripped \
    && strip /app/target/release/strop /app/target/release/strop-dev \
    && ! readelf -d /app/target/release/strop | grep -q NEEDED \
    && file /app/target/release/strop | grep -qE "static-pie linked|statically linked" \
    && echo "static: ok"

# Release measurements (#462), never a gate: binary size by crate from the
# unstripped binary of the release stage, and the cold build time of each
# native step from a build with no cache mounts and its own target directory.
# The cold build is a measurement, not the shipped artifact.
FROM release AS measure
RUN apk add --no-cache python3
COPY .github/scripts/binary-report.py /usr/local/bin/binary-report.py
RUN CARGO_TARGET_DIR=/cold-target cargo build --release --locked -p strop-editor --timings \
    && cp /cold-target/cargo-timings/cargo-timing.html /app/cargo-timing.html \
    && rm -rf /cold-target

# Shipping image: just the binary.
FROM scratch AS ship
COPY --from=release /app/target/release/strop /strop
ENTRYPOINT ["/strop"]

