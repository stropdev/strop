#!/bin/sh
# Local Linux/WSL release entrypoint (plans/0079, plans/0086 §8, #1196).
# qualify: every blocking gate on the exact clean source — local BuildKit /
# Docker Compose is the sole authoritative source of truth (tauten v2, Compose
# test, ssh-pythonfree, TLC models, Lean proofs, and release fixtures).
# package: builds into a fresh directory and gives it its qualified name only
# after the extracted bytes pass static and containerized packaged-binary gates.
# bench / measure: optional on-demand advisory measurements beside the bundle.
# publish: publishes the exact qualified bundle directly (or promotes a draft)
# and verifies the live public catalog + install.sh. Promotion never rebuilds.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$ROOT"

COMMAND=${1:?"usage: release-local.sh qualify|package|bench|measure|draft|publish|verify VERSION"}
VERSION=${2#v}
TAG="v$VERSION"
TARGET="x86_64-unknown-linux-musl"
COMMIT=$(git rev-parse HEAD)
CANDIDATE="$ROOT/dist/$TAG/$COMMIT"
ARCHIVE="strop-$VERSION-$TARGET.tar.gz"
REPO="stropdev/strop"

case "$VERSION" in
    ''|*[!0-9.]*|*.*.*.*|*..*) echo "invalid release version: $VERSION" >&2; exit 2 ;;
esac
case "$COMMAND" in
    qualify|package|bench|measure|draft|publish|verify) ;;
    *) echo "unknown release command: $COMMAND" >&2; exit 2 ;;
esac

clean_source() {
    if [ "$(git rev-parse HEAD)" != "$COMMIT" ]; then
        echo "checkout moved away from release candidate $COMMIT" >&2
        exit 1
    fi
    dirty=$(git status --porcelain)
    if [ -n "$dirty" ]; then
        printf '%s\n' "release requires an exact clean checkout:" "$dirty" >&2
        exit 1
    fi
    python3 - "$VERSION" <<'PY'
import sys, tomllib
with open("Cargo.toml", "rb") as stream:
    actual = tomllib.load(stream)["workspace"]["package"]["version"]
if actual != sys.argv[1]:
    raise SystemExit(f"workspace version {actual} does not match release {sys.argv[1]}")
PY
}

# Bind all four outputs, including the release body, to the source. The
# directory name is local only; neither a receipt nor a new public asset.
bundle_id() (
    cd "$1"
    sums=$(sha256sum "$ARCHIVE" "$ARCHIVE.sha256" catalog.json release-notes.md)
    digest=$(printf '%s\n' "$COMMIT" "$sums" | sha256sum)
    printf '%s\n' "${digest%% *}"
)

qualified_bundle() {
    set -- "$CANDIDATE"/*
    if [ "$#" -ne 1 ] || [ ! -d "$1" ]; then
        echo "no unique qualified bundle for $TAG at $COMMIT; run package" >&2
        exit 1
    fi
    DIST=$1
    expected=$(bundle_id "$DIST")
    if [ "${DIST##*/}" != "$expected" ]; then
        echo "release bytes do not match the qualified bundle: $DIST" >&2
        exit 1
    fi
}

tagged_bundle() {
    clean_source
    qualified_bundle
    remote_commit=$(git ls-remote origin "refs/tags/$TAG^{}" | cut -f1)
    if [ -z "$remote_commit" ]; then
        remote_commit=$(git ls-remote origin "refs/tags/$TAG" | cut -f1)
    fi
    if [ "$remote_commit" != "$COMMIT" ]; then
        echo "remote tag $TAG does not point at qualified HEAD $COMMIT" >&2
        exit 1
    fi
}

qualify_proofs() {
    docker compose run --rm proofs
}

verify_public() {
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/strop-public-$VERSION.XXXXXX")
    trap 'rm -rf "$WORK"' EXIT HUP INT TERM
    curl -fsSL -o "$WORK/catalog.json" \
        "https://github.com/$REPO/releases/latest/download/catalog.json"
    python3 .github/scripts/release-catalog.py verify \
        --local "$DIST/catalog.json" --public "$WORK/catalog.json"
    env STROP_INSTALL_DIR="$WORK/bin" STROP_INSTALL_YES=1 sh install.sh
    "$WORK/bin/strop" --version | grep -q "strop $VERSION"
    "$WORK/bin/strop" --version
}

qualify() {
    clean_source
    sh tests/release-catalog.sh
    sh tests/binary-report.sh
    sh tests/release-candidate.sh
    sh tests/install.sh
    sh .github/scripts/tauten-gate.sh
    docker compose run --build --rm test
    docker compose run --build --rm ssh-pythonfree
    docker compose run --build --rm model
    qualify_proofs
    clean_source
}

case "$COMMAND" in
qualify)
    qualify
    ;;
package)
    if [ -e "$CANDIDATE" ]; then
        echo "need a fresh candidate directory; move existing outputs aside: $CANDIDATE" >&2
        exit 1
    fi
    qualify
    mkdir -p "$(dirname "$CANDIDATE")"
    mkdir "$CANDIDATE"
    DIST="$CANDIDATE/.building"
    mkdir "$DIST"
    STROP_DIST="$DIST" docker compose run --build --rm \
        -e "VERSION=$VERSION" -e "TARGET=$TARGET" release
    (cd "$DIST" && sha256sum -c "$ARCHIVE.sha256")
    # Advisory size report kept beside the tarball (#462, #1141): computed
    # directly from release's unstripped binary without a second cold build.
    # Cold native build times remain available on demand via `measure` and
    # advisory perf scenarios via `bench` (#1196).
    python3 -B .github/scripts/binary-report.py size "$DIST/strop.unstripped" > "$DIST/size-by-crate.txt"
    test -s "$DIST/size-by-crate.txt"

    WORK=$(mktemp -d "${TMPDIR:-/tmp}/strop-release-$VERSION.XXXXXX")
    trap 'rm -rf "$WORK"' EXIT HUP INT TERM
    tar -xzf "$DIST/$ARCHIVE" -C "$WORK"
    BINARY="$WORK/strop-$VERSION-$TARGET/strop"
    file "$BINARY"
    file "$BINARY" | grep -qE "static-pie linked|statically linked"
    if readelf -d "$BINARY" | grep -q NEEDED; then
        echo "dynamic dependency in static release" >&2
        exit 1
    fi
    "$BINARY" --version
    printf 'fn main() { let x = 1; }\n' > "$WORK/smoke.rs"
    printf 'frame\n' > "$WORK/smoke.txt"
    "$BINARY" headless "$WORK/smoke.txt" "$WORK/smoke.rs" | grep -q "fn main"
    # The shipped build (release profile, no debug_assert, overflow checks on)
    # runs acceptance, a 500-case differential sample, a --ui-stdio wire-log
    # check against Bridge.tla, and a PTY smoke inside Compose (#520, #1196).
    sh tests/packaged-binary.sh "$BINARY"

    python3 .github/scripts/release-catalog.py catalog \
        --tag "$TAG" --dist "$DIST" --out "$DIST/catalog.json"
    python3 .github/scripts/changelog-notes.py "$TAG" > "$DIST/release-notes.md"
    clean_source
    id=$(bundle_id "$DIST")
    mv -T "$DIST" "$CANDIDATE/$id"
    echo "qualified local release directory: $CANDIDATE/$id"
    ;;
bench)
    qualified_bundle
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/strop-bench-$VERSION.XXXXXX")
    trap 'rm -rf "$WORK"' EXIT HUP INT TERM
    tar -xzf "$DIST/$ARCHIVE" -C "$WORK"
    BINARY="$WORK/strop-$VERSION-$TARGET/strop"
    docker compose run --rm --no-deps -v "$WORK:/out" --entrypoint sh bench \
        -c 'install -m755 /app/target/release/strop-dev /out/strop-dev'
    previous=""
    for earlier in $(ls -d "$ROOT"/dist/v* 2>/dev/null | sed 's|.*/||' | grep -vx "$TAG" | sort -rV); do
        tagged=$(git rev-parse -q --verify "$earlier^{commit}" || true)
        [ -n "$tagged" ] || continue
        found=$(ls -d "$ROOT/dist/$earlier/$tagged"/*/bench-results.json 2>/dev/null | head -n 1 || true)
        if [ -n "$found" ]; then previous=$found; break; fi
    done
    over=""
    run_bench() {
        if ! STROP_BENCH_BINARY="$BINARY" STROP_BENCH_RECORD="$DIST/bench-results.json" \
            STROP_BENCH_PREVIOUS="$previous" TMPDIR="$WORK" \
            "$WORK/strop-dev" bench "$1" 2> "$WORK/bench.err"; then
            cat "$WORK/bench.err" >&2
            grep -q "is over its .* budget" "$WORK/bench.err" || exit 1
            over="$over $1"
        fi
    }
    for scenario in find search symbols status hunks nav_100k search_500mb \
        search_pathological open_100mb indent frame input_frame bridge paste cold_start; do
        run_bench "$scenario"
    done
    if [ -n "$over" ]; then
        echo "over budget (compare with the previous release):$over" >&2
    fi
    ;;
measure)
    qualified_bundle
    STROP_DIST="$DIST" docker compose run --build --rm measure
    test -s "$DIST/size-by-crate.txt" && test -s "$DIST/native-build-times.txt"
    ;;
draft)
    tagged_bundle
    gh release create "$TAG" --repo "$REPO" --verify-tag --draft \
        --title "strop $TAG" --notes-file "$DIST/release-notes.md" \
        "$DIST/$ARCHIVE" "$DIST/$ARCHIVE.sha256" "$DIST/catalog.json"
    gh release view "$TAG" --repo "$REPO"
    ;;
publish)
    tagged_bundle
    if gh release view "$TAG" --repo "$REPO" --json isDraft >/dev/null 2>&1; then
        gh release view "$TAG" --repo "$REPO" --json isDraft,body | python3 -c '
import json, pathlib, sys
release = json.load(sys.stdin)
if not release["isDraft"]:
    sys.exit("release is already public")
if release["body"].encode("utf-8") != pathlib.Path(sys.argv[1]).read_bytes():
    sys.exit("draft release notes differ from the qualified bundle")
' "$DIST/release-notes.md"
        gh release edit "$TAG" --repo "$REPO" --draft=false --latest
    else
        gh release create "$TAG" --repo "$REPO" --verify-tag --latest \
            --title "strop $TAG" --notes-file "$DIST/release-notes.md" \
            "$DIST/$ARCHIVE" "$DIST/$ARCHIVE.sha256" "$DIST/catalog.json"
    fi
    if [ -z "${STROP_SKIP_VERIFY:-}" ]; then
        verify_public
    fi
    ;;
verify)
    qualified_bundle
    verify_public
    ;;
esac
