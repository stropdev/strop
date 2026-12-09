#!/bin/sh
# The crate graph as tauten layers (#472): fail on any TAU-T finding, in the
# main workspace and in `crates/strop-gui` (its own workspace). Other
# findings stay advisory until a baseline is recorded (#475): TAU-H001 is an
# owner decision (#474) and TAU-S002 placeholders are cleaned separately.
#
# usage: tauten-structure.sh [CARGO_TAUTEN]
# Without an argument it downloads the pinned release and checks its digest.
set -eu
version=0.9.1
digest=e26f98c5368d5e43aac13afc3947e7cf12b3c4e564ea892257f8f33396ce46a2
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
for dir in "$root" "$root/crates/strop-gui"; do
    out="$scratch/findings.jsonl"
    status=0
    (cd "$dir" && "$tauten" tauten check --structure-only --no-baseline --format json) \
        >"$out" 2>"$scratch/stderr" || status=$?
    cat "$scratch/stderr" >&2
    if [ "$status" -gt 1 ]; then
        echo "tauten could not run in $dir (exit $status)" >&2
        failed=1
        continue
    fi
    # A crate tauten could not load is a silently partial run, not a pass.
    if grep -qi "unchecked" "$out" "$scratch/stderr"; then
        echo "tauten left a crate unchecked in $dir" >&2
        failed=1
    fi
    if grep '"id":"TAU-T' "$out" >&2; then
        echo "layer findings in $dir (above)" >&2
        failed=1
    fi
    echo "$dir: $(grep -c '"id":"TAU-T' "$out" || true) TAU-T, $(wc -l <"$out") finding(s) in all"
done
exit "$failed"
