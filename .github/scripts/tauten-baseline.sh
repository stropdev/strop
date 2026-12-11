#!/bin/sh
# Tighten tauten-baseline.json (it only shrinks), safely.
#
# `cargo tauten baseline` run without a working Zig drops every strop-terminal-io
# entry and says nothing: the crate's build script needs Zig 0.16.0, the crate
# does not build under tauten's driver, and the baseline is rewritten from the
# findings that remain. The baseline then fails the `tauten` CI job, which does
# have Zig. This wrapper refuses to run without Zig, and refuses a result that
# left a crate unchecked. Delete it once tauten fails on a crate that does not
# build: https://github.com/tauten-dev/tauten/issues/143
#
# usage: tauten-baseline.sh [CARGO_TAUTEN] [-- BASELINE_ARGS...]
#        (default: cargo-tauten on PATH). Arguments after `--` go to
#        `tauten baseline`, e.g. `-- --allow-increase` for a PR whose entries
#        move between crates (a crate split); review that the diff only moves.
#        ZIG=/path/to/zig is read like the build script reads it; install one
#        with `sh .github/scripts/install-zig.sh DIR` and set ZIG=DIR/zig.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
tauten=cargo-tauten
if [ $# -gt 0 ] && [ "$1" != "--" ]; then tauten=$1; shift; fi
if [ $# -gt 0 ] && [ "$1" = "--" ]; then shift; fi
zig=${ZIG:-zig}
if ! "$zig" version >/dev/null 2>&1; then
    echo "tauten-baseline: no working Zig ('$zig version' failed). Without it strop-terminal-io" >&2
    echo "is not built and its baseline entries would be dropped. Install one with" >&2
    echo "  sh .github/scripts/install-zig.sh DIR   and set ZIG=DIR/zig" >&2
    exit 2
fi
cd "$root"
before=$(mktemp)
trap 'rm -f "$before"' EXIT HUP INT TERM
cp tauten-baseline.json "$before"
export ZIG="$zig"
"$tauten" tauten baseline "$@"
if "$tauten" tauten check 2>&1 | grep -qi unchecked; then
    cp "$before" tauten-baseline.json
    echo "tauten-baseline: tauten left a crate unchecked; the baseline is restored" >&2
    exit 1
fi
