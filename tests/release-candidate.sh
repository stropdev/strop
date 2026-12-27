#!/bin/sh
# Exercise the actual package/draft/publish entrypoints without Docker or GitHub.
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
cat > .github/scripts/binary-report.py <<'PY'
import sys
assert sys.argv[1] == 'size' and len(sys.argv) == 3
print('fixture size by crate')
PY
# The real evidence reader has separate offline fixtures. Check that both
# entrypoints honor its refusal before starting even the first Compose gate.
cat > .github/scripts/check_mutations.py <<'PY'
import os
if os.environ.get('FIXTURE_EVIDENCE') == 'missing':
    raise SystemExit('fixture missing mutation evidence')
print('fixture mutation evidence passed')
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
    test|proofs) echo "fixture compose: $last" ;;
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
    'run list') echo success ;;
    'release create')
        mkdir "$W/assets"
        shift # tag
        while [ "$#" -gt 0 ]; do
            case "$1" in
                --notes-file) cp "$2" "$W/body"; shift 2 ;;
                --title|--repo) shift 2 ;;
                --verify-tag|--draft) shift ;;
                *) cp "$1" "$W/assets/"; shift ;;
            esac
        done ;;
    'release view')
        if [ -f "$W/body" ]; then
            python3 -c 'import json, sys; print(json.dumps({"isDraft": True, "body": open(sys.argv[1]).read()}))' "$W/body"
        else
            exit 1
        fi ;;
    'release download')
        while [ "$1" != --dir ]; do shift; done
        cp "$W/assets/"* "$2/" ;;
    'release edit') touch "$W/published" ;;
    *) exit 1 ;;
esac
GH
cat > "$W/bin/cargo-tauten" <<'TAUTEN'
#!/bin/sh
set -eu
if [ "$1 $2 $3" = "tauten proofs --check-record" ]; then
    [ "${FIXTURE_PROOFS_FRESH:-}" = 1 ] && exit 0
    exit 1
fi
exit 1
TAUTEN
chmod +x "$W/bin/"*
git init -q
git config user.name 'Release Fixture'
git config user.email 'release@fixture.invalid'
git init -q --bare "$W/origin"
git remote add origin "$W/origin"
git add . && git commit -qm A
A=$(git rev-parse HEAD)
release() { sh .github/scripts/release-local.sh "$1" "$VERSION"; }
refuse() {
    if release "$1" > "$W/refusal" 2>&1; then
        echo "unexpected success: $1 ($2)" >&2; exit 1
    fi
}

for command in qualify package; do
    FIXTURE_EVIDENCE=missing refuse "$command" 'no recorded mutation results'
    grep -q 'fixture missing mutation evidence' "$W/refusal"
    if grep -q 'fixture compose:' "$W/refusal"; then exit 1; fi
    [ ! -e "dist/$TAG/$A" ]
done
# Missing or stale ship-level proofs/claims.json runs Compose proofs; fresh ship-level skips it.
release qualify > "$W/qualify-missing" 2>&1
grep -q 'fixture compose: proofs' "$W/qualify-missing"
mkdir -p proofs
printf '{"level":"check","claims":[{"id":"a"}]}\n' > proofs/claims.json
git add proofs/claims.json && git commit -qm A-check
FIXTURE_PROOFS_FRESH=1 release qualify > "$W/qualify-nonship" 2>&1
grep -q 'fixture compose: proofs' "$W/qualify-nonship"
printf '{"level":"ship","claims":[{"id":"a"}]}\n' > proofs/claims.json
git add proofs/claims.json && git commit -qm A-ship
FIXTURE_PROOFS_FRESH=0 release qualify > "$W/qualify-stale" 2>&1
grep -q 'fixture compose: proofs' "$W/qualify-stale"
FIXTURE_PROOFS_FRESH=1 release qualify > "$W/qualify-fresh" 2>&1
grep -q 'committed ship/full-level claims.json is fresh' "$W/qualify-fresh"
if grep -q 'fixture compose: proofs' "$W/qualify-fresh"; then exit 1; fi
printf '{"level":"full","claims":[{"id":"a"}]}\n' > proofs/claims.json
git add proofs/claims.json && git commit -qm A-full
FIXTURE_PROOFS_FRESH=1 release qualify > "$W/qualify-full" 2>&1
grep -q 'committed ship/full-level claims.json is fresh' "$W/qualify-full"
if grep -q 'fixture compose: proofs' "$W/qualify-full"; then exit 1; fi
git reset -q --hard "$A"
# A failure in the packaged binary's own tests stops packaging, and promotes nothing.
FIXTURE_PACKAGED=fail refuse package 'the packaged binary fails its tests'
grep -q "acceptance differs" "$W/refusal"
[ -d "dist/$TAG/$A/.building" ] && [ "$(ls "dist/$TAG/$A")" = "" ]
rm -r "dist/$TAG/$A"
# A bench that fails for any reason but its budget stops packaging.
FIXTURE_BENCH=crash refuse package 'a bench crashed'
grep -q "could not start" "$W/refusal"
# Nothing was promoted: only the unfinished build directory is left.
[ -d "dist/$TAG/$A/.building" ] && [ "$(ls "dist/$TAG/$A")" = "" ]
rm -r "dist/$TAG/$A"
# A missed timing budget is reported and does not stop packaging.
FIXTURE_BENCH=slow release package 2> "$W/slow"
grep -q "over budget (compare with the previous release): find" "$W/slow"
set -- "dist/$TAG/$A/"*
A_DIR=$1
cmp strop "$W/export/$PKG/strop"
tar -xOzf "$A_DIR/$PKG.tar.gz" "$PKG/strop" | cmp - strop
# Also leave an old-style archive + valid sidecar directly under this version.
cp "$A_DIR/$PKG.tar.gz" "$A_DIR/$PKG.tar.gz.sha256" "dist/$TAG/"
printf '# candidate B source correction\n' >> strop
git add strop && git commit -qm B
B=$(git rev-parse HEAD)
git tag "$TAG"
git push -q origin "$TAG"
refuse draft 'only A has been packaged'
[ ! -e "$W/assets" ]
# Even copying the entire A bundle under the tagged commit cannot promote it.
cp -r "dist/$TAG/$A" "dist/$TAG/$B"
refuse draft 'copied A bundle is not B'
mv "dist/$TAG/$B" "$W/copied-A"

release package
set -- "dist/$TAG/$B/"*
B_DIR=$1
tar -xOzf "$B_DIR/$PKG.tar.gz" "$PKG/strop" | cmp - strop
for suffix in tar.gz tar.gz.sha256; do
    cmp "$A_DIR/$PKG.$suffix" "dist/$TAG/$PKG.$suffix"
done
refuse package 'same candidate outputs are preserved'
git checkout -q --detach "$A"
refuse draft 'remote tag points to B, not A'
git checkout -q --detach "$B"
# A self-consistent replacement tarball/sidecar still is not the qualified one.
cp -r "$B_DIR" "$W/saved-B"
cp "$A_DIR/$PKG.tar.gz" "$A_DIR/$PKG.tar.gz.sha256" "$B_DIR/"
refuse draft 'modified local bytes'
[ ! -e "$W/assets" ]
cp "$W/saved-B/"* "$B_DIR/"
release draft
for asset in "$PKG.tar.gz" "$PKG.tar.gz.sha256" catalog.json; do
    cmp "$B_DIR/$asset" "$W/assets/$asset"
done
cmp "$B_DIR/release-notes.md" "$W/body"
cp "$A_DIR/$PKG.tar.gz" "$W/assets/"
refuse publish 'remote archive is A'
[ ! -e "$W/published" ]
cp "$B_DIR/$PKG.tar.gz" "$W/assets/"
touch "$W/assets/unexpected"
refuse publish 'unexpected asset'
[ ! -e "$W/published" ]
rm "$W/assets/unexpected"
printf 'wrong body\n' > "$W/body"
refuse publish 'changed release notes'
[ ! -e "$W/published" ]
cp "$B_DIR/release-notes.md" "$W/body"
release publish
[ -f "$W/published" ]
printf '%s\n' "$A" "$A" "$A" "$B" | cmp - "$W/builds"
echo 'release-candidate fixtures: all passed'
