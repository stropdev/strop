#!/usr/bin/env python3
"""Release measurements (#462): where the bytes and the build minutes go.

  binary-report.py size BINARY   size by crate, from the symbol table of the
                                 UNSTRIPPED binary (nm), plus the sections
  binary-report.py times HTML    cold-build time per native step, from the
                                 `cargo-timing.html` of a cold `--timings` build

Both print a table on stdout. Nothing here is a gate: the numbers are for
judging a cut or an addition, and a release is not refused over them.
"""
import json
import re
import subprocess
import sys

# Crates whose build scripts compile C or run Zig: the native steps whose
# cold-build time is recorded.
NATIVE = ("libgit2-sys", "strop-terminal-io", "strop-syntax")

# Symbols of the tree-sitter runtime and the grammars' generated tables
# (parse tables, lex functions, symbol names): C, so they carry no crate.
TREE_SITTER = re.compile(r"^(ts_|tree_sitter_|_?ts_)")


def crate_of(symbol):
    """The crate a symbol belongs to, or a C bucket, or None.

    Rust symbols are `_ZN<len><ident>...E` (legacy mangling, the default on
    stable) or `_R...` (v0); the first identifier is the crate for free
    functions, and for `<T as Trait>` impls the mangler writes the self type's
    path first, which is the crate that owns the type.
    """
    if symbol.startswith("_ZN"):
        match = re.match(r"_ZN(\d+)", symbol)
        if not match:
            return None
        start = match.end()
        end = start + int(match.group(1))
        name = symbol[start:end]
        # `_ZN` + `$LT$` forms open with the impl's self type
        if name.startswith("_$LT$") or name.startswith("$LT$"):
            inner = re.search(r"\$LT\$(\w+?)(?:\.\.|\$)", symbol)
            return inner.group(1) if inner else "(generic impls)"
        return name
    if symbol.startswith("_R"):
        # v0: a crate root is `C`, an optional `s<base62>_` disambiguator and
        # the length-prefixed name; the first one in the path owns the symbol
        # (an impl of a foreign trait is counted under its self type's crate).
        for match in re.finditer(r"C(?:s[0-9a-zA-Z]*_)?(\d+)", symbol):
            start = match.end()
            name = symbol[start : start + int(match.group(1))]
            if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
                return name
        return "(v0, unparsed)"
    if TREE_SITTER.match(symbol):
        return "tree-sitter (C)"
    return None


def parse_nm(text):
    """(size, symbol) for every sized symbol line of `nm -S --size-sort`."""
    rows = []
    for line in text.splitlines():
        parts = line.split(None, 3)
        if len(parts) != 4:
            continue
        _address, size, kind, symbol = parts
        try:
            rows.append((int(size, 16), kind, symbol))
        except ValueError:
            continue
    return rows


def size_report(nm_text, file_size, sections_text=""):
    totals = {}
    for size, _kind, symbol in parse_nm(nm_text):
        key = crate_of(symbol) or "(C and unattributed)"
        totals[key] = totals.get(key, 0) + size
    named = sum(totals.values())
    totals["(no symbol: padding, tables without names)"] = max(file_size - named, 0)
    out = [f"binary: {file_size} bytes ({file_size / 1e6:.1f} MB)", ""]
    out.append(f"{'crate':<48} {'bytes':>12} {'share':>7}")
    for key, size in sorted(totals.items(), key=lambda item: -item[1]):
        share = 100.0 * size / file_size if file_size else 0.0
        out.append(f"{key:<48} {size:>12} {share:>6.1f}%")
    if sections_text:
        out += ["", "sections (size -A):", sections_text.rstrip()]
    return "\n".join(out) + "\n"


def times_report(html):
    match = re.search(r"const UNIT_DATA = (\[.*?\]);\s*const CONCURRENCY_DATA", html, re.S)
    if not match:
        raise SystemExit("no UNIT_DATA in the timing report")
    units = json.loads(match.group(1))
    scripts = [u for u in units if u["mode"] == "run-custom-build"]
    out = ["cold build, cargo --timings (seconds of wall clock per unit)", ""]
    out.append(f"{'native step':<20} {'compile build.rs':>17} {'run build.rs':>13} {'compile crate':>14}")
    for crate in NATIVE:
        mine = [u for u in units if u["name"] == crate]
        compile_script = sum(u["duration"] for u in mine if u["mode"] == "todo" and "build-script" in u["target"])
        run_script = sum(u["duration"] for u in mine if u["mode"] == "run-custom-build")
        compile_lib = sum(u["duration"] for u in mine if u["mode"] == "todo" and "build-script" not in u["target"])
        out.append(f"{crate:<20} {compile_script:>17.1f} {run_script:>13.1f} {compile_lib:>14.1f}")
    out += ["", "every build script run, slowest first:"]
    for unit in sorted(scripts, key=lambda u: -u["duration"])[:15]:
        out.append(f"  {unit['duration']:>7.1f}s  {unit['name']} {unit['version']}")
    total = max((u["start"] + u["duration"] for u in units), default=0.0)
    out += ["", f"whole build: {total:.1f}s"]
    return "\n".join(out) + "\n"


def main(argv):
    if len(argv) != 3 or argv[1] not in ("size", "times"):
        raise SystemExit(__doc__)
    if argv[1] == "times":
        with open(argv[2], encoding="utf-8") as stream:
            sys.stdout.write(times_report(stream.read()))
        return
    nm = subprocess.run(
        ["nm", "-S", "--size-sort", argv[2]], check=True, capture_output=True, text=True
    ).stdout
    sections = subprocess.run(
        ["size", "-A", argv[2]], check=False, capture_output=True, text=True
    ).stdout
    with open(argv[2], "rb") as binary:
        file_size = binary.seek(0, 2)
    sys.stdout.write(size_report(nm, file_size, sections))


if __name__ == "__main__":
    main(sys.argv)
