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
RUN apk add --no-cache build-base git ripgrep neovim less curl ca-certificates xz \
    && rustup component add clippy rustfmt
COPY .github/scripts/install-zig.sh /tmp/install-zig.sh
RUN sh /tmp/install-zig.sh /opt/strop-zig && rm /tmp/install-zig.sh
ENV ZIG=/opt/strop-zig/zig CARGO_TARGET_DIR=/cache/target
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
# Every checkout on this machine shares the cargo target caches below, and
# cargo decides freshness by mtime: an older checkout would reuse crates a
# newer one compiled. Each cargo RUN touches the workspace sources first, in
# the same RUN as the cache mount, so workspace crates always rebuild against
# this tree (registry dependencies stay cached).

# The gate: fmt, clippy -D warnings, the workspace tests (including the real
# sshd suites and the Neovim differential) and the Loom campaign, as the lanes
# of .github/scripts/gate.sh. LANES picks them: all four by default (local
# qualification); CI builds this stage once per lane, in parallel jobs (#492).
FROM builder AS test
ARG LOOM_TESTS=19
ARG LANES="lint unit differential loom"
RUN apk add --no-cache openssh-client openssh-server openssh-sftp-server python3
COPY .github/scripts/gate.sh /usr/local/bin/strop-gate
COPY .github/scripts/session-gate.py .github/scripts/edit-gate.py .github/scripts/
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-test,sharing=locked \
    --mount=type=tmpfs,target=/tmp/strop-differential \
    find crates docs -type f -exec touch {} + \
    && LOOM_TESTS=$LOOM_TESTS strop-gate $LANES

# Remote editing over plain SSH on a host with no Python interpreter:
# OpenSSH, rg and git on the Rust builder, never python3. The exec journeys
# run against a real listening sshd; the editor journeys drive the real
# binary — open, edit, save, the changed-on-disk refusal, save-as, search,
# Git and a terminal with Ctrl-C — over OpenSSH.
FROM builder AS ssh-pythonfree
RUN apk add --no-cache openssh-client openssh-server openssh-sftp-server
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-ssh,sharing=locked \
    find crates docs -type f -exec touch {} + \
    && ! command -v python && ! command -v python2 && ! command -v python3 \
    && STROP_REQUIRE_SSH_TESTS=1 cargo test --locked --no-fail-fast -p strop-editor \
        --test ssh_exec --test remote_ssh -- --test-threads=1

# Remote latency measurement (plan 0090 §7), not a gate: open, save,
# search, Git and terminal echo over plain ssh exec + SFTP on one
# multiplexed master, over a loopback sshd, in release. DELAY_MS adds
# netem delay each way on loopback (needs NET_ADMIN).
FROM builder AS ssh-bench
RUN apk add --no-cache openssh-client openssh-server openssh-sftp-server iproute2-tc
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-ssh-bench,sharing=locked \
    find crates docs -type f -exec touch {} + \
    && cargo test --release --locked -p strop-editor --test ssh_exec --no-run --message-format=json \
        | sed -n 's/.*"executable":"\([^"]*ssh_exec[^"]*\)".*/\1/p' > /tmp/bench-exe \
    && install -D -m755 "$(cat /tmp/bench-exe)" /app/bench/ssh_exec
ENV STROP_REQUIRE_SSH_TESTS=1 STROP_SSH_EXEC_BENCH=1
CMD ["sh", "-c", "if [ -n \"$DELAY_MS\" ]; then tc qdisc add dev lo root netem delay \"${DELAY_MS}ms\"; fi; exec /app/bench/ssh_exec --exact bench::remote_latency_over_real_sshd --nocapture --test-threads=1"]

# Stripped static release binary. The gate: no NEEDED shared libraries and a
# static ELF (readelf NEEDED is the truth; `ldd` lies on static-pie musl).
FROM builder AS release
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/cache/target,id=strop-release,sharing=locked \
    find crates docs -type f -exec touch {} + \
    && cargo build --release --locked -p strop-editor \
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
RUN find crates docs -type f -exec touch {} + \
    && CARGO_TARGET_DIR=/cold-target cargo build --release --locked -p strop-editor --timings \
    && cp /cold-target/cargo-timings/cargo-timing.html /app/cargo-timing.html \
    && rm -rf /cold-target

# Shipping image: just the binary.
FROM scratch AS ship
COPY --from=release /app/target/release/strop /strop
ENTRYPOINT ["/strop"]

