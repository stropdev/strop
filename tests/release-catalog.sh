#!/bin/sh
# Shell-level fixtures for .github/scripts/release-catalog.py (0056 AR12):
#   - catalog generation is deterministic for fixed inputs
#   - the wire shape is pinned: version facts + per-artifact byte sizes
#   - a tampered checksum sidecar fails generation
#   - non-Linux-x86_64 artifact targets are rejected
#   - verify requires this verifier's product and schema on both catalogs and
#     compares every other field except published_at
# Run: sh tests/release-catalog.sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/strop-catalog-test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM

fail() { echo "FAIL: $1" >&2; exit 1; }
ok() { echo "ok: $1"; }

command -v python3 >/dev/null 2>&1 || { echo "skip: python3 required"; exit 0; }

# The standalone Windows workspace cannot inherit workspace.package.version, so
# its manifest and the lock lines of its path crates are bumped by hand.
python3 - "$ROOT" <<'VERSIONS'
import pathlib, sys, tomllib
root = pathlib.Path(sys.argv[1])
def manifest(path):
    with (root / path).open('rb') as f:
        return tomllib.load(f)
workspace = manifest('Cargo.toml')['workspace']['package']['version']
gui = manifest('crates/strop-gui/Cargo.toml')['package']['version']
if gui != workspace:
    sys.exit(f'FAIL: strop-gui version {gui} differs from workspace version {workspace}')
for package in manifest('crates/strop-gui/Cargo.lock')['package']:
    if 'source' not in package and package['version'] != workspace:
        sys.exit(f"FAIL: crates/strop-gui/Cargo.lock has {package['name']} {package['version']}, workspace version is {workspace}")
VERSIONS
ok "GUI manifest and lock versions match workspace"

SCRIPT="$ROOT/.github/scripts/release-catalog.py"
VERSION="9.9.9"
TARGETS="x86_64-unknown-linux-musl"

mkdir -p "$WORK/dist"
for target in $TARGETS; do
    printf 'fake strop %s %s\n' "$VERSION" "$target" \
        > "$WORK/dist/strop-$VERSION-$target.tar.gz"
    if command -v sha256sum >/dev/null 2>&1; then
        digest=$(sha256sum "$WORK/dist/strop-$VERSION-$target.tar.gz" | cut -d' ' -f1)
    else
        digest=$(shasum -a 256 "$WORK/dist/strop-$VERSION-$target.tar.gz" | cut -d' ' -f1)
    fi
    printf '%s  %s\n' "$digest" "strop-$VERSION-$target.tar.gz" \
        > "$WORK/dist/strop-$VERSION-$target.tar.gz.sha256"
done

gen() { # out
    python3 "$SCRIPT" catalog --tag "v$VERSION" --dist "$WORK/dist" \
        --published-at "2026-01-01T00:00:00Z" --out "$1" >/dev/null
}

# --- deterministic generation ---------------------------------------------
gen "$WORK/a.json"
gen "$WORK/b.json"
cmp -s "$WORK/a.json" "$WORK/b.json" || fail "catalog generation is not deterministic"
grep -q "\"version\": \"$VERSION\"" "$WORK/a.json" || fail "catalog version missing"
grep -q '"tag": "v9.9.9"' "$WORK/a.json" || fail "catalog tag missing"
grep -q '"target": "x86_64-unknown-linux-musl"' "$WORK/a.json" \
    || fail "catalog artifact target missing"
grep -q '"published_at": "2026-01-01T00:00:00Z"' "$WORK/a.json" \
    || fail "catalog published_at missing"
ok "deterministic catalog generation"

# --- wire shape: version facts + artifact byte sizes ----------------------
# `strop update`, install.sh and the website parse this shape.
python3 - "$WORK/a.json" <<'PIN' || fail "catalog wire shape drifted"
import json, sys
catalog = json.load(open(sys.argv[1], encoding="utf-8"))
assert set(catalog) == {"schema", "product", "version", "tag",
                        "published_at", "artifacts"}, set(catalog)
for artifact in catalog["artifacts"]:
    assert set(artifact) == {"target", "name", "sha256", "bytes", "url"}, artifact
    assert isinstance(artifact["bytes"], int) and artifact["bytes"] > 0, artifact
PIN
ok "catalog wire shape pinned"

# --- tampered sidecar fails generation -------------------------------------
SIDECAR="$WORK/dist/strop-$VERSION-x86_64-unknown-linux-musl.tar.gz.sha256"
cp "$SIDECAR" "$WORK/sidecar-good"
printf '0000000000000000000000000000000000000000000000000000000000000000  %s\n' \
    "strop-$VERSION-x86_64-unknown-linux-musl.tar.gz" \
    > "$SIDECAR"
if python3 "$SCRIPT" catalog --tag "v$VERSION" --dist "$WORK/dist" \
    --published-at "2026-01-01T00:00:00Z" \
    --out "$WORK/c.json" 2>/dev/null; then
    fail "tampered sidecar did not fail catalog generation"
fi
cp "$WORK/sidecar-good" "$SIDECAR"
ok "tampered sidecar rejected"

# --- retired artifact targets must never enter the current catalog --------
for target in x86_64-apple-darwin aarch64-apple-darwin aarch64-unknown-linux-musl; do
    mkdir -p "$WORK/retired-dist"
    retired="strop-$VERSION-$target.tar.gz"
    printf 'retired artifact\n' > "$WORK/retired-dist/$retired"
    python3 - "$WORK/retired-dist/$retired" <<'SIDECAR'
import hashlib, pathlib, sys
path = pathlib.Path(sys.argv[1])
digest = hashlib.sha256(path.read_bytes()).hexdigest()
path.with_name(path.name + ".sha256").write_text(f"{digest}  {path.name}\n")
SIDECAR
    if python3 "$SCRIPT" catalog --tag "v$VERSION" --dist "$WORK/retired-dist" \
        --out "$WORK/retired.json" >/dev/null 2>&1; then
        fail "$target was advertised in the current release catalog"
    fi
    [ ! -e "$WORK/retired.json" ] || fail "retired target published a catalog"
    rm -rf "$WORK/retired-dist"
done
ok "retired artifact targets refused"

# --- verify: same product, schema and facts; only published_at may differ ---
gen "$WORK/local.json"
cp "$WORK/local.json" "$WORK/public.json"
python3 "$SCRIPT" verify --local "$WORK/local.json" --public "$WORK/public.json" \
    >/dev/null || fail "verify rejected identical catalogs"

variant() { # name python-expression-mutating-`c`
    python3 - "$WORK/local.json" "$WORK/public-$1.json" "$2" <<'VARIANT'
import json, sys
c = json.load(open(sys.argv[1], encoding="utf-8"))
exec(sys.argv[3])
open(sys.argv[2], "w", encoding="utf-8").write(json.dumps(c, indent=2) + "\n")
VARIANT
}
verify_public() { # name
    python3 "$SCRIPT" verify --local "$WORK/local.json" \
        --public "$WORK/public-$1.json" >"$WORK/verify-$1.log" 2>&1
}

variant published_at 'c["published_at"] = "2027-06-30T12:00:00Z"'
verify_public published_at \
    || fail "verify rejected a publication-time-only difference: $(cat "$WORK/verify-published_at.log")"
ok "publication time is not an artifact fact"

variant product 'c["product"] = "another-product"'
variant schema 'c["schema"] = 99'
variant extra 'c["channel"] = "nightly"'
variant sha256 'c["artifacts"][0]["sha256"] = "deadbeef"'
variant bytes 'c["artifacts"][0]["bytes"] += 1'
variant url 'c["artifacts"][0]["url"] += ".moved"'
for name in product schema extra sha256 bytes url; do
    if verify_public "$name"; then
        fail "verify accepted a public catalog with a different $name"
    fi
done
grep -q 'public.*product' "$WORK/verify-product.log" \
    || fail "product refusal does not name the file and field: $(cat "$WORK/verify-product.log")"
grep -q 'public.*schema' "$WORK/verify-schema.log" \
    || fail "schema refusal does not name the file and field: $(cat "$WORK/verify-schema.log")"

# Both sides carry this verifier's identity: matching foreign catalogs fail.
cp "$WORK/public-schema.json" "$WORK/local-schema.json"
if python3 "$SCRIPT" verify --local "$WORK/local-schema.json" \
    --public "$WORK/public-schema.json" >"$WORK/verify-both.log" 2>&1; then
    fail "verify accepted two catalogs of an unknown schema"
fi
grep -q 'local.*schema' "$WORK/verify-both.log" \
    || fail "local schema refusal does not name the file: $(cat "$WORK/verify-both.log")"
ok "public catalog verification refuses identity, extra-key and artifact divergence"

echo "release-catalog fixtures: all passed"
