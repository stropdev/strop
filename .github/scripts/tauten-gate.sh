#!/bin/sh
# The tauten gate.
# - Main workspace (#475): the full `cargo tauten check` (structure plus the
#   Clippy pass) against `tauten-baseline.json`. Any error-level finding the
#   baseline does not accept fails, so the count can only fall. Needs ZIG.
# - `crates/strop-gui` (its own workspace, #472, #525): the structure check; any
#   TAU-T finding fails. Its edge-profile errors are Clippy lints in its
#   Cargo.toml (the windows-gui job runs them); gui-lints.py keeps them equal
#   to tauten's profile.
# A crate tauten reports unchecked fails either run (a silently partial run).
#
# usage: tauten-gate.sh [CARGO_TAUTEN]
# Without an argument it downloads the pinned release and checks its digest.
set -eu
version=0.12.0
digest=c24199734053a302c1a13cbfbe7daa47da9bd8dcfddfdb0b6157e7d70fc5ae2a
root=$(cd "$(dirname "$0")/../.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT HUP INT TERM

if [ "$#" -ge 1 ]; then
    tauten=$1
else
    archive="cargo-tauten-$version-x86_64-unknown-linux-musl.tar.gz"
    curl -fsSL -o "$scratch/$archive" \
        "https://github.com/tauten-dev/tauten/releases/download/v$version/$archive"
    echo "$digest  $scratch/$archive" | sha256sum -c --quiet -
    tar -xzf "$scratch/$archive" -C "$scratch"
    tauten="$scratch/cargo-tauten"
fi
"$tauten" tauten --version

failed=0
unchecked() { grep -qi "unchecked" "$@"; }

# Main workspace: full check against the baseline.
status=0
(cd "$root" && "$tauten" tauten check) >"$scratch/out" 2>&1 || status=$?
tail -n 25 "$scratch/out"
# Growth fails. A stale entry (TAU-R001: the baseline accepts more than
# exists, because a change removed sites) is reported, not failed: parallel
# pull requests would otherwise all rewrite the same file. The baseline is
# tightened on main with `.github/scripts/tauten-baseline.sh` (needs Zig: a bare
# `cargo tauten baseline` drops the crates it cannot build, silently).
if [ "$status" -ne 0 ]; then
    if grep -E '^error\[' "$scratch/out" | grep -qv '^error\[TAU-R001\]'; then
        grep -E '^error\[' "$scratch/out" | grep -v '^error\[TAU-R001\]' >&2
        echo "tauten check failed in $root (exit $status): a finding the baseline does not accept" >&2
        failed=1
    elif [ "$status" -gt 1 ]; then
        echo "tauten could not run in $root (exit $status)" >&2
        failed=1
    else
        echo "note: the baseline has stale entries (TAU-R001); tighten it with .github/scripts/tauten-baseline.sh" >&2
    fi
fi
if unchecked "$scratch/out"; then
    echo "tauten left a crate unchecked in $root (is ZIG set?)" >&2
    failed=1
fi

# strop-gui: structure only, no TAU-T finding.
dir="$root/crates/strop-gui"
status=0
(cd "$dir" && "$tauten" tauten check --structure-only --no-baseline --format json) \
    >"$scratch/gui.jsonl" 2>"$scratch/gui.err" || status=$?
cat "$scratch/gui.err" >&2
if [ "$status" -gt 1 ]; then
    echo "tauten could not run in $dir (exit $status)" >&2
    failed=1
elif unchecked "$scratch/gui.jsonl" "$scratch/gui.err" || grep '"id":"TAU-T' "$scratch/gui.jsonl" >&2; then
    echo "layer findings or an unchecked crate in $dir" >&2
    failed=1
fi
# strop-gui's edge-profile errors are the lints in its Cargo.toml, run by the
# windows-gui job's Clippy; they must equal tauten's edge profile.
python3 "$root/.github/scripts/gui-lints.py" "$tauten" || failed=1
exit "$failed"
