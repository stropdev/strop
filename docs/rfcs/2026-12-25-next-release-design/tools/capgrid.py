#!/usr/bin/env python3
"""Prototype: the last frame a `strop headless --log=F --log-content` run recorded, as svggrid cells,
and a comparison with a mock. Usage: capgrid.py LOG.jsonl MOCK.svg"""
import json, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import svggrid as S

NAMED = {0: None}
def colour(code, default):
    if code >> 24 == 1: return f"#{code & 0xffffff:06x}"
    return default if code == 0 else f"code{code}"

def last_frame(log, default_fg, default_bg):
    frame = None
    for line in open(log):
        f = json.loads(line).get("fields") or {}
        v = f.get("value")
        if f.get("kind") == "check" and isinstance(v, dict) and "cells" in v: frame = v
    rows = []
    for runs in frame["cells"]:
        row = []
        for n, sym, fg, bg, _ul, mods, skip in runs:
            for _ in range(n):
                row.append(S.Cell(char=sym if not skip else "", fg=colour(fg, default_fg), bg=colour(bg, default_bg),
                                  bold=bool(mods & 1), italic=bool(mods & 4), underline=bool(mods & 8), cont=skip or sym == ""))
        rows.append(row)
    return S.Grid(frame["columns"], frame["rows"], default_fg, default_bg, rows, [])

def norm(c):
    """What both sides can say about a cell: a blank has no ink; a full block is a filled cell."""
    ch = c.char
    if ch == "█": return (" ", None, c.fg, False, False)
    if ch in (" ", ""): return (" ", None, c.bg, False, False)
    return (ch, c.fg, c.bg, c.bold, c.italic)

def compare(mock, cap):
    text = style = 0; first = []
    for r in range(min(mock.rows, cap.rows)):
        for c in range(min(mock.cols, cap.cols)):
            a, b = norm(mock.cells[r][c]), norm(cap.cells[r][c])
            if a[0] != b[0]:
                text += 1
                if len(first) < 6: first.append(f"  text  r{r} c{c}: mock {a[0]!r} capture {b[0]!r}")
            elif a != b:
                style += 1
                if len(first) < 6: first.append(f"  style r{r} c{c} {a[0]!r}: mock {a[1:]} capture {b[1:]}")
    return text, style, first

if __name__ == "__main__":
    mock = S.read(Path(sys.argv[2]))
    cap = last_frame(sys.argv[1], mock.default_fg, mock.default_bg)
    t, s, first = compare(mock, cap)
    print(f"mock {mock.cols}x{mock.rows} capture {cap.cols}x{cap.rows}: {t} cells differ in text, {s} in style, of {mock.cols*mock.rows}")
    print("\n".join(first))
