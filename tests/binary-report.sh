#!/bin/sh
# Fixtures for .github/scripts/binary-report.py (#462): symbol sizes are
# attributed to the crate that owns them (v0 and legacy mangling, tree-sitter
# C tables in their own row), the rows add up to the file size, and the cold
# build times of the native steps come out of a cargo --timings report.
# Run: sh tests/binary-report.sh
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
command -v python3 >/dev/null 2>&1 || { echo "skip: python3 required"; exit 0; }

python3 -I - "$ROOT/.github/scripts" <<'PY'
import importlib.util, sys
spec = importlib.util.spec_from_file_location("report", sys.argv[1] + "/binary-report.py")
report = importlib.util.module_from_spec(spec)
spec.loader.exec_module(report)

nm = "\n".join([
    "0000000000001000 0000000000000100 t _RNvCsabc_5strop4main",
    "0000000000002000 0000000000000200 t _RNvMNtNtCsdef_4core3fmt3mod3run",
    "0000000000003000 0000000000000400 r ts_parse_table",
    "0000000000004000 0000000000000800 r ts_small_parse_table",
    "0000000000005000 0000000000000040 T tree_sitter_rust",
    "0000000000006000 0000000000000010 t _ZN9git_thing3foo17h0123456789abcdefE",
    "0000000000007000 0000000000000008 t memcpy",
    "not a symbol line",
])
text = report.size_report(nm, 5000)
rows = {}
for line in text.splitlines()[3:]:
    if line.strip():
        name, size, _share = line.rsplit(None, 2)
        rows[name] = int(size)
assert rows["strop"] == 0x100, rows
assert rows["core"] == 0x200, rows
assert rows["git_thing"] == 0x10, rows
assert sum(rows.values()) == 5000, rows

# the tree-sitter bucket is its own row: tables and entry points
bucket = [v for k, v in rows.items() if k.startswith("tree-sitter")]
assert bucket == [0x400 + 0x800 + 0x40], bucket

html = """const UNIT_DATA = [
  {"i": 0, "name": "libgit2-sys", "version": "0.1", "mode": "todo", "target": " build-script (libgit2-sys)", "start": 0.0, "duration": 1.5},
  {"i": 1, "name": "libgit2-sys", "version": "0.1", "mode": "run-custom-build", "target": "", "start": 1.5, "duration": 40.0},
  {"i": 2, "name": "libgit2-sys", "version": "0.1", "mode": "todo", "target": " libgit2-sys", "start": 41.5, "duration": 2.0},
  {"i": 3, "name": "strop-terminal", "version": "0.1", "mode": "run-custom-build", "target": "", "start": 0.0, "duration": 90.0}
];
const CONCURRENCY_DATA = [];"""
times = report.times_report(html)
assert "libgit2-sys" in times and "40.0" in times and "90.0" in times, times
line = [l for l in times.splitlines() if l.startswith("libgit2-sys")][0].split()
assert line[1:] == ["1.5", "40.0", "2.0"], line
assert "whole build: 90.0s" in times, times
print("binary-report fixtures: all passed")
PY
