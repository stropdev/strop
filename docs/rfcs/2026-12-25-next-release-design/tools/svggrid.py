#!/usr/bin/env python3
"""Prototype: read a strop mock SVG (drawn by ansi2svg.render / kit.svg) back into a cell grid.

    python3 svggrid.py FRAME.svg [--text] [--styles] [--json]
    python3 svggrid.py --survey DIR [DIR ...]

Standard library only. A cell is (char, fg, bg, bold, italic, underline).
"""
from __future__ import annotations

import json
import re
import sys
import unicodedata
import xml.etree.ElementTree as ET
from collections import Counter
from dataclasses import dataclass, asdict
from pathlib import Path
from typing import List, Optional, Tuple

NS = "{http://www.w3.org/2000/svg}"

# kit.svg turns these glyphs into rects: (x offset, width) as fractions of a cell.
PART_BLOCKS = {(0.5, 0.5): "▐", (0.0, 0.5): "▌", (0.0, 0.25): "▎", (0.42, 0.16): "│"}


@dataclass
class Cell:
    char: str = " "
    fg: Optional[str] = None  # None: nothing was drawn in the cell
    bg: str = ""
    bold: bool = False
    italic: bool = False
    underline: bool = False
    cont: bool = False  # right half of a wide glyph


def cell_width(ch: str) -> int:
    if unicodedata.combining(ch):
        return 0
    return 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1


@dataclass
class Grid:
    cols: int
    rows: int
    default_fg: str
    default_bg: str
    cells: List[List[Cell]]
    problems: List[str]

    def text(self) -> List[str]:
        return ["".join(c.char for c in row if not c.cont).rstrip() for row in self.cells]


def near(value: float, tolerance: float = 0.02) -> bool:
    return abs(value - round(value)) <= tolerance


def read(path: Path) -> Grid:
    root = ET.parse(path).getroot()
    width, height = (float(v) for v in root.get("viewBox").split()[2:])
    page = root.find(f"{NS}rect")
    group = root.find(f"{NS}g")
    font = float(group.get("font-size"))
    default_fg, default_bg = group.get("fill").lower(), page.get("fill").lower()
    cw, ch = round(font * 0.6, 3), round(font * 1.25, 3)
    # The pad is whatever is left: ansi2svg draws `cols * cw + 2 * pad` by `rows * ch + 2 * pad`.
    first = next((e for e in group if e.tag == f"{NS}rect" or e.tag == f"{NS}text"), None)
    pad = 12.0
    cols, rows = round((width - 2 * pad) / cw), round((height - 2 * pad) / ch)
    problems: List[str] = []
    if not near((width - 2 * pad) / cw) or not near((height - 2 * pad) / ch):
        problems.append(f"viewBox {width}x{height} is not a whole grid at pad {pad}")
    cells = [[Cell(bg=default_bg) for _ in range(cols)] for _ in range(rows)]

    def row_of(y: float) -> int:
        return round((y - pad) / ch)

    for element in group:
        if element.tag == f"{NS}rect":
            x, y = float(element.get("x")), float(element.get("y"))
            w, fill = float(element.get("width")), element.get("fill").lower()
            r, c0, span = row_of(y), (x - pad) / cw, w / cw
            if not near((y - pad) / ch) or not 0 <= r < rows:
                problems.append(f"rect off the row grid at y={y}")
                continue
            if near(c0) and near(span) and span >= 0.99:
                # A background run, or kit's full block: both are "this cell is filled".
                for c in range(round(c0), min(cols, round(c0) + round(span))):
                    cells[r][c].bg = fill
                continue
            col = int(c0 + 1e-6)
            key = (round(c0 - col, 2), round(span, 2))
            glyph = PART_BLOCKS.get(key)
            if glyph is None or not 0 <= col < cols:
                problems.append(f"row {r}: rect at cell {c0:.2f} width {span:.2f} is no known glyph")
                continue
            cell = cells[r][col]
            if cell.char != " ":
                problems.append(f"row {r} col {col}: block glyph over text {cell.char!r}")
            cell.char, cell.fg = glyph, fill
        elif element.tag == f"{NS}text":
            x, y = float(element.get("x")), float(element.get("y"))
            r, c0 = round((y - pad - ch * 0.76) / ch), (x - pad) / cw
            text = (element.text or "").replace("\u00a0", " ")
            span = float(element.get("textLength")) / cw
            if not near(c0) or not near(span) or not 0 <= r < rows:
                problems.append(f"text {text[:12]!r} is not pinned to cells (x={x}, len={span:.2f})")
                continue
            fg = (element.get("fill") or default_fg).lower()
            style = dict(bold=element.get("font-weight") == "bold",
                         italic=element.get("font-style") == "italic",
                         underline=element.get("text-decoration") == "underline")
            c = round(c0)
            used = 0
            for chr_ in text:
                w = cell_width(chr_)
                if w == 0:
                    if c > 0:
                        cells[r][c - 1].char += chr_
                    continue
                if c >= cols:
                    problems.append(f"row {r}: text runs past column {cols}")
                    break
                cell = cells[r][c]
                if cell.fg is not None and cell.char != " ":
                    problems.append(f"row {r} col {c}: two glyphs in one cell")
                cell.char, cell.fg = chr_, fg
                cell.bold, cell.italic, cell.underline = style["bold"], style["italic"], style["underline"]
                if w == 2 and c + 1 < cols:
                    cells[r][c + 1].char, cells[r][c + 1].cont = "", True
                c += w
                used += w
            if used != round(span):
                problems.append(f"row {r}: textLength says {round(span)} cells, the glyphs take {used}")
    return Grid(cols, rows, default_fg, default_bg, cells, problems)


def style_runs(grid: Grid, r: int) -> str:
    """The same shape as crates/strop-view/src/golden.rs: `len:fg/bg+b+i+u`. Blank cells have no ink."""
    out, row, x = [], grid.cells[r], 0
    key = lambda c: (None if c.char in (" ", "") else c.fg, c.bg, c.bold, c.italic, c.underline)
    while x < len(row):
        end = x + 1
        while end < len(row) and key(row[end]) == key(row[x]):
            end += 1
        fg, bg, b, i, u = key(row[x])
        out.append(f"{end - x}:{fg or '-'}/{bg}" + ("+b" if b else "") + ("+i" if i else "") + ("+u" if u else ""))
        x = end
    return " ".join(out)


def survey(dirs: List[str]) -> int:
    bad = 0
    for d in dirs:
        for path in sorted(Path(d).glob("*.svg")):
            grid = read(path)
            inks = Counter(c.fg for row in grid.cells for c in row if c.char.strip() and c.fg)
            bolds = sum(c.bold for row in grid.cells for c in row)
            blocks = Counter(c.char for row in grid.cells for c in row if c.char in "▐▌▎│")
            glyphs = sum(1 for row in grid.cells for c in row if c.char.strip())
            print(f"{path.parent.name[-9:]}/{path.name:26} {grid.cols:>3}x{grid.rows:<3} glyphs={glyphs:<5} "
                  f"inks={len(inks):<2} bold={bolds:<4} blocks={dict(blocks)} problems={len(grid.problems)}")
            for p in grid.problems[:4]:
                print("     !", p)
            bad += bool(grid.problems)
    return bad


def main(argv: List[str]) -> int:
    if argv and argv[0] == "--survey":
        return 1 if survey(argv[1:]) else 0
    grid = read(Path(argv[0]))
    if "--json" in argv:
        print(json.dumps({"cols": grid.cols, "rows": grid.rows, "fg": grid.default_fg, "bg": grid.default_bg,
                          "cells": [[asdict(c) for c in row] for row in grid.cells]}))
        return 0
    for r, line in enumerate(grid.text()):
        print(f"{r:>2}|{line}")
    if "--styles" in argv:
        print()
        for r in range(grid.rows):
            print(f"{r:>3}: {style_runs(grid, r)}")
    for p in grid.problems:
        print("!", p, file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
