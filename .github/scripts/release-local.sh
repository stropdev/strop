#!/bin/sh
# Local Linux/WSL release entrypoint (plans/0079, plans/0086 §8).
# qualify: every blocking gate on the exact clean source, including the
# GitHub ci run for HEAD, recorded whole-crate mutation evidence before Compose,
# and the local Lean proofs gate. Neither qualify nor package runs cargo-mutants.
# package: builds into a fresh directory and gives it its qualified name
# only after the extracted bytes pass the gates. Promotion never rebuilds.
# gui: attaches the Windows window's zip and checksum (#382) to the release.
# They are built by the gui-release workflow (D-049), not locally, so they are
# not part of the bundle id; the catalog and install.sh do not know them.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$ROOT"

COMMAND=${1:?"usage: release-local.sh qualify|package|measure|draft|gui|publish|verify VERSION"}
VERSION=${2#v}
TAG="v$VERSION"
TARGET="x86_64-unknown-linux-musl"
COMMIT=$(git rev-parse HEAD)
CANDIDATE="$ROOT/dist/$TAG/$COMMIT"
ARCHIVE="strop-$VERSION-$TARGET.tar.gz"
GUI_ZIP="strop-gui-$VERSION-x86_64-pc-windows-msvc.zip"
GUI_DIR="$ROOT/dist/$TAG/gui/$COMMIT"
REPO="stropdev/strop"

case "$VERSION" in
    ''|*[!0-9.]*|*.*.*.*|*..*) echo "invalid release version: $VERSION" >&2; exit 2 ;;
esac
case "$COMMAND" in
    qualify|package|measure|draft|gui|publish|verify) ;;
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
    if [ -f proofs/claims.json ] && command -v cargo-tauten >/dev/null 2>&1 \
        && python3 - <<'PY'
import json, sys
with open("proofs/claims.json", "rb") as stream:
    data = json.load(stream)
sys.exit(0 if data.get("level") in ("ship", "full") and data.get("claims") else 1)
PY
    then
        if cargo-tauten tauten proofs --check-record; then
            echo "proofs: committed ship/full-level claims.json is fresh; skipping redundant local mutant run"
            return 0
        fi
    fi
    docker compose run --build --rm proofs
}

qualify() {
    clean_source
    conclusion=$(gh run list --repo "$REPO" --workflow ci.yml --commit "$COMMIT" \
        --json conclusion --jq '.[0].conclusion // "missing"')
    if [ "$conclusion" != "success" ]; then
        echo "ci for $COMMIT is '$conclusion', not success — push and wait for green" >&2
        exit 1
    fi
    python3 -B .github/scripts/check_mutations.py
    sh tests/release-catalog.sh
    sh tests/binary-report.sh
    sh tests/release-candidate.sh
    sh tests/install.sh
    docker compose run --build --rm test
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
    # Cold native build times remain available on demand via `measure`.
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
    # The shipped build (release profile, no debug_assert, no overflow
    # checks) runs the acceptance corpus, a differential sample, a --ui-stdio
    # exchange checked against the bridge model and a PTY session (#520).
    # Failures block; the budgets below stay advisory.
    sh tests/packaged-binary.sh "$BINARY"
    # The find budgets (plans/0093 §7): finder paint and per-key list,
    # search first hit and completion; the symbols budgets (plans/0099
    # §7); and the
    # in-buffer search and large-file open budgets (2026-11-28 D4, D7), and the
    # structural-indent budget (2026-11-28 D2), the status and gutter
    # budgets (2026-11-28 D6, #315, need git), and the frame budgets (D3).
    # Each exits non-zero past its budget. Timing on a shared workstation is
    # noisy, so a missed budget is reported, not fatal: the releaser compares
    # the numbers with the previous release (2026-11-29 amendment).
    # The scenarios live in the development binary `strop-dev`, which is not
    # in the tarball: take it from the same image the tarball was built in.
    docker compose run --rm --no-deps -v "$WORK:/out" --entrypoint sh bench \
        -c 'install -m755 /app/target/release/strop-dev /out/strop-dev'
    # The scenarios that run the shipped program over --ui-stdio (bridge,
    # paste, cold_start; #519) measure the extracted binary. Every number is
    # recorded beside the tarball and, when an earlier release on this host
    # left its record, each p95 is also held to 1.5x the earlier one. The
    # record is not part of the bundle id and nothing publishes it.
    # The newest earlier release whose tagged commit has a qualified bundle
    # here (dist/v<x.y.z>/<commit>/<bundle id>/bench-results.json).
    previous=""
    for earlier in $(ls -d "$ROOT"/dist/v* 2>/dev/null | sed 's|.*/||' | grep -vx "$TAG" | sort -rV); do
        tagged=$(git rev-parse -q --verify "$earlier^{commit}" || true)
        [ -n "$tagged" ] || continue
        found=$(ls -d "$ROOT/dist/$earlier/$tagged"/*/bench-results.json 2>/dev/null | head -n 1 || true)
        if [ -n "$found" ]; then previous=$found; break; fi
    done
    over=""
    bench() {
        if ! STROP_BENCH_BINARY="$BINARY" STROP_BENCH_RECORD="$DIST/bench-results.json" \
            STROP_BENCH_PREVIOUS="$previous" TMPDIR="$WORK" \
            "$WORK/strop-dev" bench "$1" 2> "$WORK/bench.err"; then
            cat "$WORK/bench.err" >&2
            # Only a missed budget is advisory; any other failure stops.
            grep -q "is over its .* budget" "$WORK/bench.err" || exit 1
            over="$over $1"
        fi
    }
    bench find
    bench search
    bench symbols
    bench status
    bench hunks
    bench nav_100k
    bench search_500mb
    bench search_pathological
    bench open_100mb
    bench indent
    bench frame
    bench input_frame
    # 0.81.0 fails the first two until #436 and #435 land: reported below.
    bench bridge
    bench paste
    bench cold_start
    if [ -n "$over" ]; then
        echo "over budget (compare with the previous release):$over" >&2
    fi
    python3 .github/scripts/release-catalog.py catalog \
        --tag "$TAG" --dist "$DIST" --out "$DIST/catalog.json"
    python3 .github/scripts/changelog-notes.py "$TAG" > "$DIST/release-notes.md"
    clean_source
    id=$(bundle_id "$DIST")
    mv -T "$DIST" "$CANDIDATE/$id"
    echo "qualified local release directory: $CANDIDATE/$id"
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
gui)
    tagged_bundle
    if [ -e "$GUI_DIR" ]; then
        echo "need a fresh directory; move the earlier download aside: $GUI_DIR" >&2
        exit 1
    fi
    # The run that built exactly this commit: a successful dispatch of the
    # gui-release workflow on the tag (it never makes a release itself).
    run=$(gh run list --repo "$REPO" --workflow gui-release.yml --event workflow_dispatch \
        --commit "$COMMIT" --status success --limit 1 --json databaseId --jq '.[0].databaseId // empty')
    if [ -z "$run" ]; then
        echo "no successful gui-release run for $TAG at $COMMIT; run: gh workflow run gui-release.yml --ref $TAG -f ref=$TAG" >&2
        exit 1
    fi
    mkdir -p "$GUI_DIR.building"
    trap 'rm -rf "$GUI_DIR.building"' EXIT HUP INT TERM
    gh run download "$run" --repo "$REPO" --name "${GUI_ZIP%.zip}" --dir "$GUI_DIR.building"
    (cd "$GUI_DIR.building" && sha256sum -c "$GUI_ZIP.sha256")
    # Exactly the two files, and the sidecar names the zip, nothing else.
    found=$(cd "$GUI_DIR.building" && ls)
    if [ "$found" != "$(printf '%s\n%s' "$GUI_ZIP" "$GUI_ZIP.sha256")" ]; then
        echo "unexpected files in the gui artifact: $found" >&2
        exit 1
    fi
    if [ "$(awk '{print $2}' "$GUI_DIR.building/$GUI_ZIP.sha256")" != "$GUI_ZIP" ]; then
        echo "checksum sidecar does not name $GUI_ZIP" >&2
        exit 1
    fi
    mv -T "$GUI_DIR.building" "$GUI_DIR"
    trap - EXIT HUP INT TERM
    # A release that already has them is an error: no --clobber.
    gh release upload "$TAG" --repo "$REPO" "$GUI_DIR/$GUI_ZIP" "$GUI_DIR/$GUI_ZIP.sha256"
    gh release view "$TAG" --repo "$REPO"
    ;;
publish)
    tagged_bundle
    gh release view "$TAG" --repo "$REPO" --json isDraft,body | python3 -c '
import json, pathlib, sys
release = json.load(sys.stdin)
if not release["isDraft"]:
    sys.exit("release is not an existing draft")
if release["body"].encode("utf-8") != pathlib.Path(sys.argv[1]).read_bytes():
    sys.exit("draft release notes differ from the qualified bundle")
' "$DIST/release-notes.md"
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/strop-draft-$VERSION.XXXXXX")
    trap 'rm -rf "$WORK"' EXIT HUP INT TERM
    gh release download "$TAG" --repo "$REPO" --dir "$WORK"
    for asset in "$ARCHIVE" "$ARCHIVE.sha256" catalog.json; do
        cmp "$DIST/$asset" "$WORK/$asset"
        rm "$WORK/$asset"
    done
    # The window's zip and checksum (the `gui` command) are optional, but
    # when attached they must be the bytes `gui` verified.
    for asset in "$GUI_ZIP" "$GUI_ZIP.sha256"; do
        if [ -e "$WORK/$asset" ]; then
            cmp "$GUI_DIR/$asset" "$WORK/$asset"
            rm "$WORK/$asset"
        fi
    done
    # All assets matched, and no unexpected assets may go public.
    rmdir "$WORK"
    gh release edit "$TAG" --repo "$REPO" --draft=false --latest
    ;;
verify)
    qualified_bundle
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/strop-public-$VERSION.XXXXXX")
    trap 'rm -rf "$WORK"' EXIT HUP INT TERM
    curl -fsSL -o "$WORK/catalog.json" \
        "https://github.com/$REPO/releases/latest/download/catalog.json"
    python3 .github/scripts/release-catalog.py verify \
        --local "$DIST/catalog.json" --public "$WORK/catalog.json"
    env STROP_INSTALL_DIR="$WORK/bin" STROP_INSTALL_YES=1 sh install.sh
    "$WORK/bin/strop" --version | grep -q "strop $VERSION"
    "$WORK/bin/strop" --version
    if [ -d "$GUI_DIR" ]; then
        mkdir "$WORK/gui"
        gh release download "$TAG" --repo "$REPO" --dir "$WORK/gui" \
            --pattern "$GUI_ZIP" --pattern "$GUI_ZIP.sha256"
        (cd "$WORK/gui" && sha256sum -c "$GUI_ZIP.sha256")
        cmp "$GUI_DIR/$GUI_ZIP" "$WORK/gui/$GUI_ZIP"
    fi
    ;;
esac
