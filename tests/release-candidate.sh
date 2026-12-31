#!/bin/sh
# Exercise the actual qualify/package/bench/draft/publish entrypoints without Docker or GitHub.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
W=$(mktemp -d "${TMPDIR:-/tmp}/strop-candidate-test.XXXXXX")
trap 'rm -rf "$W"' EXIT HUP INT TERM
export W HOME="$W/home" GIT_CONFIG_NOSYSTEM=1 PATH="$W/bin:$PATH"
VERSION=9.9.9
TAG=v$VERSION
PKG=strop-$VERSION-x86_64-unknown-linux-musl
export PKG TAG
mkdir -p "$HOME" "$W/bin" "$W/repo/.github/scripts" "$W/repo/tests" "$W/export/$PKG"
cd "$W/repo"
cp "$ROOT"/.github/scripts/release-local.sh "$ROOT"/.github/scripts/release-catalog.py \
    "$ROOT"/.github/scripts/changelog-notes.py .github/scripts/
cat > .github/scripts/tauten-gate.sh <<'SH'
#!/bin/sh
echo "fixture gate: tauten"
SH
chmod +x .github/scripts/tauten-gate.sh
cat > .github/scripts/binary-report.py <<'PY'
import sys
assert sys.argv[1] == 'size' and len(sys.argv) == 3
print('fixture size by crate')
PY
# The tiny repository has no other suites (and must not recursively run this one).
for suite in release-catalog binary-report release-candidate install; do
    printf 'echo "fixture gate: %s"\n' "$suite" > "tests/$suite.sh"
done
# The packaged-binary gate (#520) fails on demand.
cat > tests/packaged-binary.sh <<'GATE'
if [ "${FIXTURE_PACKAGED:-}" = fail ]; then
    echo "fixture packaged binary: acceptance differs from the debug build" >&2
    exit 1
fi
echo "fixture gate: packaged-binary $1"
GATE
printf '/dist/\n' > .gitignore
printf '[workspace.package]\nversion = "%s"\n' "$VERSION" > Cargo.toml
printf '## %s\n\nFixture release notes.\n' "$VERSION" > CHANGELOG.md
cat > strop <<'BIN'
#!/bin/sh
case "$1" in
    --version) echo 'strop 9.9.9' ;;
    headless) cat "$3" ;;
    bench)
        case "${FIXTURE_BENCH:-}" in
            slow) echo "strop: $2 p95 9.00 ms is over its 8.00 ms budget" >&2; exit 1 ;;
            crash) echo "strop: $2 could not start" >&2; exit 1 ;;
        esac
        echo "fixture bench: $2" ;;
    *) exit 1 ;;
esac
BIN
chmod +x strop
# Compose exports a real tarball and sidecar, containing this checkout's payload.
cat > "$W/bin/docker" <<'DOCKER'
#!/bin/sh
set -eu
for last do :; done
case "$last" in
    tauten|test|ssh-pythonfree|model|proofs) echo "fixture compose: $last" ;;
    mutants) echo 'qualification must not run cargo-mutants' >&2; exit 1 ;;
    release)
        git rev-parse HEAD >> "$W/builds"
        cp strop "$W/export/$PKG/strop"
        cp strop "$STROP_DIST/strop.unstripped"
        cd "$STROP_DIST"
        tar -czf "$PKG.tar.gz" -C "$W/export" "$PKG"
        sha256sum "$PKG.tar.gz" > "$PKG.tar.gz.sha256" ;;
    measure)
        echo 'package must not run the cold measure build' >&2; exit 1 ;;
    *strop-dev*)
        # compose run -v WORK:/out --entrypoint sh bench -c 'install ... /out/strop-dev'
        while [ "$1" != -v ]; do shift; done
        cp strop "${2%%:*}/strop-dev" ;;
    *) exit 1 ;;
esac
DOCKER
# Only ELF inspection is simulated; extraction, catalog, notes, checksums,
# git object and remote tag lookups and all byte comparisons are real.
printf '#!/bin/sh\necho "fixture: statically linked"\n' > "$W/bin/file"
printf '#!/bin/sh\necho "fixture: no dynamic section"\n' > "$W/bin/readelf"
cat > "$W/bin/gh" <<'GH'
#!/bin/sh
set -eu
op="$1 $2"; shift 2
case "$op" in
    'run list')
        echo 'qualify must not query GitHub Actions' >&2; exit 1 ;;
    'release create')
        rm -rf "$W/assets"
        mkdir "$W/assets"
        shift # tag
        is_draft=0
        while [ "$#" -gt 0 ]; do
            case "$1" in
                --notes-file) cp "$2" "$W/body"; shift 2 ;;
                --title|--repo) shift 2 ;;
                --verify-tag|--latest) shift ;;
                --draft) is_draft=1; shift ;;
                *) cp "$1" "$W/assets/"; shift ;;
            esac
        done
        if [ "$is_draft" -eq 0 ]; then touch "$W/published"; fi ;;
    'release view')
        if [ -f "$W/body" ] && [ ! -f "$W/published" ]; then
            python3 -c 'import json, sys; print(json.dumps({"isDraft": True, "body": open(sys.argv[1]).read()}))' "$W/body"
        else
            exit 1
        fi ;;
    'release edit') touch "$W/published" ;;
    *) exit 1 ;;
esac
GH
cat > "$W/bin/cargo" <<'CARGO'
#!/bin/sh
[ "$*" = 'deny --locked check' ] || exit 1
if [ "${FIXTURE_DENY:-}" = fail ]; then
    echo 'fixture deny: advisories FAILED' >&2; exit 1
fi
echo 'fixture deny: advisories ok'
CARGO
chmod +x "$W/bin/"*
git init -q
git config user.name 'Release Fixture'
git config user.email 'release@fixture.invalid'
git init -q --bare "$W/origin"
git remote add origin "$W/origin"
git add . && git commit -qm A
A=$(git rev-parse HEAD)
release() { STROP_SKIP_VERIFY=1 sh .github/scripts/release-local.sh "$1" "$VERSION"; }
refuse() {
    if release "$1" > "$W/refusal" 2>&1; then
        echo "unexpected success: $1 ($2)" >&2; exit 1
    fi
}

# Qualification runs cargo-deny, local tauten, Compose test, ssh-pythonfree, model, and proofs (zero GHA).
release qualify > "$W/qualify-ok" 2>&1
grep -q 'fixture compose: tauten' "$W/qualify-ok"
grep -q 'fixture compose: test' "$W/qualify-ok"
grep -q 'fixture compose: ssh-pythonfree' "$W/qualify-ok"
grep -q 'fixture compose: model' "$W/qualify-ok"
grep -q 'fixture compose: proofs' "$W/qualify-ok"
grep -q 'fixture deny: advisories ok' "$W/qualify-ok"

# An advisory or a refused licence stops qualification before any build.
FIXTURE_DENY=fail refuse qualify 'cargo deny found something'
grep -q 'advisories FAILED' "$W/refusal"
if grep -q 'fixture compose' "$W/refusal"; then exit 1; fi

# A failure in the packaged binary's own tests stops packaging, and promotes nothing.
FIXTURE_PACKAGED=fail refuse package 'the packaged binary fails its tests'
grep -q "acceptance differs" "$W/refusal"
[ -d "dist/$TAG/$A/.building" ] && [ "$(ls "dist/$TAG/$A")" = "" ]
rm -r "dist/$TAG/$A"

# Package succeeds locally without CHANGELOG/GitHub ceremony, then `install` installs locally.
release package
set -- "dist/$TAG/$A/"*
A_DIR=$1
cmp strop "$W/export/$PKG/strop"
tar -xOzf "$A_DIR/$PKG.tar.gz" "$PKG/strop" | cmp - strop
STROP_INSTALL_DIR="$W/local-bin" release install
cmp strop "$W/local-bin/strop"

# `bench` stops on crash, reports over-budget without failing.
FIXTURE_BENCH=crash refuse bench 'a bench crashed'
grep -q "could not start" "$W/refusal"
FIXTURE_BENCH=slow release bench 2> "$W/slow"
grep -q "over budget (compare with the previous release): find" "$W/slow"

# Also leave an old-style archive + valid sidecar directly under this version.
cp "$A_DIR/$PKG.tar.gz" "$A_DIR/$PKG.tar.gz.sha256" "dist/$TAG/"
printf '# candidate B source correction\n' >> strop
git add strop && git commit -qm B
B=$(git rev-parse HEAD)
git tag "$TAG"
refuse install 'only A has been packaged'
refuse publish 'only A has been packaged'
[ ! -e "$W/assets" ]
# Even copying the entire A bundle under the tagged commit cannot promote it.
cp -r "dist/$TAG/$A" "dist/$TAG/$B"
refuse install 'copied A bundle is not B'
refuse publish 'copied A bundle is not B'
mv "dist/$TAG/$B" "$W/copied-A"

release package
set -- "dist/$TAG/$B/"*
B_DIR=$1
tar -xOzf "$B_DIR/$PKG.tar.gz" "$PKG/strop" | cmp - strop
for suffix in tar.gz tar.gz.sha256; do
    cmp "$A_DIR/$PKG.$suffix" "dist/$TAG/$PKG.$suffix"
done
refuse package 'same candidate outputs are preserved'
# A self-consistent replacement tarball/sidecar still is not the qualified one.
cp -r "$B_DIR" "$W/saved-B"
cp "$A_DIR/$PKG.tar.gz" "$A_DIR/$PKG.tar.gz.sha256" "$B_DIR/"
refuse install 'modified local bytes'
refuse publish 'modified local bytes'
[ ! -e "$W/assets" ]
cp "$W/saved-B/"* "$B_DIR/"

# Optional public GitHub publish generates catalog + notes on demand and never rebuilds.
release publish
[ -f "$W/published" ]
for asset in "$PKG.tar.gz" "$PKG.tar.gz.sha256" catalog.json; do
    cmp "$B_DIR/$asset" "$W/assets/$asset"
done
cmp "$B_DIR/release-notes.md" "$W/body"

printf '%s\n' "$A" "$A" "$B" | cmp - "$W/builds"
echo 'release-candidate fixtures: all passed'
