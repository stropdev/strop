#!/usr/bin/env python3
"""Compare headless frames with the accepted flow SVGs. See mocks.md. Python 3.11+."""

from __future__ import annotations

import argparse
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unicodedata
import xml.etree.ElementTree as ET
from collections import Counter
from dataclasses import asdict, dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "crates/strop/tests/mocks"
FLOWS = [
    ROOT / "docs/rfcs" / folder
    for folder in ("2026-12-24-flow-by-flow", "2026-12-25-flow-by-flow-round-two")
]
V2_MOCKS = ROOT / "docs/rfcs/2026-12-28-visual-polish-v2/svg"
FRAMES = tomllib.loads((DATA / "frames.toml").read_text())
MOCK_ROLES = json.loads((DATA / "roles-mock.json").read_text())
STROP = Path(os.getenv("STROP_BIN", ROOT / "target/debug/strop")).resolve()
DEV = Path(os.getenv("STROP_DEV", STROP.with_name("strop-dev"))).resolve()

NS = "{http://www.w3.org/2000/svg}"

# kit.svg and v2/generate.py turn these glyphs into rects: (x offset, width) as fractions of a cell.
PART_BLOCKS = {
    (0.5, 0.5): "▐",
    (0.0, 0.5): "▌",
    (0.0, 0.4): "▎",
    (0.0, 0.35): "▎",
    (0.0, 0.25): "▎",
    (0.42, 0.16): "│",
}


@dataclass
class Cell:
    char: str = " "
    fg: str | None = None  # None: nothing was drawn in the cell
    bg: str = ""
    bold: bool = False
    italic: bool = False
    underline: bool = False
    crossed_out: bool = False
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
    cells: list[list[Cell]]
    problems: list[str]
    cursor: tuple[int, int] | None = None

    def text(self) -> list[str]:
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
    pad = 12.0
    cols, rows = round((width - 2 * pad) / cw), round((height - 2 * pad) / ch)
    problems: list[str] = []
    if not near((width - 2 * pad) / cw) or not near((height - 2 * pad) / ch):
        problems.append(f"viewBox {width}x{height} is not a whole grid at pad {pad}")
    cells = [[Cell(bg=default_bg) for _ in range(cols)] for _ in range(rows)]

    def row_of(y: float) -> int:
        return round((y - pad) / ch)

    for element in group:
        if element.tag == f"{NS}rect":
            x, y = float(element.get("x")), float(element.get("y"))
            w = float(element.get("width"))
            h = float(element.get("height", ch))
            fill = element.get("fill").lower()
            r_float = (y - pad) / ch
            c0, span = (x - pad) / cw, w / cw
            # Visual Polish v2 SVG overlays: underlines, strikethroughs, and beam carets.
            if h <= 2.0 and not near(r_float):
                r = int(r_float)
                rel_y = (y - pad) - r * ch
                if 0 <= r < rows and near(c0) and near(span):
                    start_c = max(0, round(c0))
                    end_c = min(cols, start_c + max(1, round(span)))
                    if rel_y >= ch * 0.7:
                        for c in range(start_c, end_c):
                            cells[r][c].underline = True
                        continue
                    if ch * 0.35 <= rel_y <= ch * 0.65:
                        for c in range(start_c, end_c):
                            cells[r][c].crossed_out = True
                        continue
            if w <= 2.5 and ch * 0.6 <= h < ch and not near(r_float):
                r = int(r_float)
                col = round(c0)
                if 0 <= r < rows and 0 <= col < cols:
                    continue
            r = row_of(y)
            if not near(r_float) or not 0 <= r < rows:
                problems.append(f"rect off the row grid at y={y}")
                continue
            row_span = max(1, round(h / ch))
            if near(c0) and near(span) and span >= 0.99:
                if round(c0) < 0 or round(c0 + span) > cols:
                    problems.append(f"row {r}: background outside grid")
                    continue
                # A background run, or kit's full block: both are "this cell is filled".
                for dr in range(row_span):
                    if r + dr >= rows:
                        break
                    for c in range(round(c0), min(cols, round(c0) + round(span))):
                        cells[r + dr][c].bg = fill
                continue
            col = int(c0 + 1e-6)
            key = (round(c0 - col, 2), round(span, 2))
            glyph = PART_BLOCKS.get(key)
            if glyph is None or not 0 <= col < cols:
                problems.append(f"row {r}: rect at cell {c0:.2f} width {span:.2f} is no known glyph")
                continue
            for dr in range(row_span):
                if r + dr >= rows:
                    break
                cell = cells[r + dr][col]
                if cell.fg is not None or cell.cont:
                    # Scrollbar thumb in the rightmost column may overlay a full-width rule.
                    if not (glyph == "▐" and col == cols - 1):
                        problems.append(f"row {r + dr} col {col}: block glyph over text {cell.char!r}")
                        continue
                cell.char, cell.fg = glyph, fill
        elif element.tag == f"{NS}text":
            x, y = float(element.get("x")), float(element.get("y"))
            r, c0 = round((y - pad - ch * 0.76) / ch), (x - pad) / cw
            text = (element.text or "").replace("\u00a0", " ")
            span = float(element.get("textLength")) / cw
            if (
                not near(c0)
                or not near(span)
                or not 0 <= r < rows
                or round(c0) < 0
                or not near((y - pad - ch * 0.76) / ch)
            ):
                problems.append(f"text {text[:12]!r} is not pinned to cells (x={x}, len={span:.2f})")
                continue
            fg = (element.get("fill") or default_fg).lower()
            style = {
                "bold": element.get("font-weight") in ("bold", "700"),
                "italic": element.get("font-style") == "italic",
                "underline": element.get("text-decoration") == "underline",
            }
            c = round(c0)
            used = 0
            for chr_ in text:
                w = cell_width(chr_)
                if w == 0:
                    if c > 0:
                        cells[r][c - 1].char += chr_
                    continue
                if c + w > cols:
                    problems.append(f"row {r}: text runs past column {cols}")
                    break
                cell = cells[r][c]
                if cell.fg is not None or cell.cont:
                    problems.append(f"row {r} col {c}: two glyphs in one cell")
                cell.char, cell.fg = chr_, fg
                cell.bold, cell.italic, cell.underline = (
                    style["bold"],
                    style["italic"],
                    style["underline"],
                )
                if w == 2 and c + 1 < cols:
                    cells[r][c + 1].char, cells[r][c + 1].cont = "", True
                c += w
                used += w
            if used != round(span):
                problems.append(f"row {r}: textLength says {round(span)} cells, the glyphs take {used}")
    return Grid(cols, rows, default_fg, default_bg, cells, problems)


def style_runs(grid: Grid, r: int) -> str:
    """The same shape as crates/strop-view/src/golden.rs: `len:fg/bg+b+i+u+s`. Blank cells have no ink."""
    out, row, x = [], grid.cells[r], 0
    key = lambda c: (
        None if c.char in (" ", "") else c.fg,
        c.bg,
        c.bold,
        c.italic,
        c.underline,
        c.crossed_out,
    )
    while x < len(row):
        end = x + 1
        while end < len(row) and key(row[end]) == key(row[x]):
            end += 1
        fg, bg, b, i, u, s = key(row[x])
        out.append(
            f"{end - x}:{fg or '-'}/{bg}"
            + ("+b" if b else "")
            + ("+i" if i else "")
            + ("+u" if u else "")
            + ("+s" if s else "")
        )
        x = end
    return " ".join(out)


def colour(code, default):
    if code >> 24 == 1:
        return f"#{code & 0xFFFFFF:06x}"
    if code == 0:
        return default
    raise ValueError(f"unsupported colour code: {code}")


def last_frame(log, default_fg, default_bg):
    frame = None
    with log.open() as records:
        for line in records:
            record = json.loads(line)
            if isinstance(record, dict) and "cells" in record and "columns" in record:
                frame = record
                continue
            f = record.get("fields") or {}
            if f.get("kind") == "opaque":
                raise ValueError(f"capture stopped at private {f.get('scope')} content; last frame would be stale")
            v = f.get("value")
            if f.get("kind") == "check" and isinstance(v, dict) and "cells" in v:
                frame = v
    if frame is None:
        raise ValueError("no check with cells in capture")
    rows = []
    for runs in frame["cells"]:
        row = []
        for n, sym, fg, bg, _ul, mods, skip in runs:
            for _ in range(n):
                row.append(
                    Cell(
                        char=sym if not skip else "",
                        fg=colour(fg, default_fg),
                        bg=colour(bg, default_bg),
                        bold=bool(mods & 1),
                        italic=bool(mods & 4),
                        underline=bool(mods & 8),
                        crossed_out=bool(mods & 256),
                        cont=skip or sym == "",
                    )
                )
        rows.append(row)
    w, h = frame["columns"], frame["rows"]
    if len(rows) != h or any(len(row) != w for row in rows):
        raise ValueError("capture runs do not fill frame")
    cursor = frame.get("cursor")
    if cursor is not None and not (0 <= cursor[0] < w and 0 <= cursor[1] < h):
        raise ValueError("capture cursor outside frame")
    return Grid(w, h, default_fg, default_bg, rows, [], tuple(cursor) if cursor else None)


def norm(c):
    """What both sides can say about a cell: a blank has no ink; a full block is a filled cell."""
    ch = c.char
    if ch == "█":
        return (" ", None, c.fg, False, False, False, False)
    if ch in (" ", ""):
        return (" ", None, c.bg, False, False, False, False)
    return (ch, c.fg, c.bg, c.bold, c.italic, c.underline, c.crossed_out)


def checked(path):
    grid = read(path)
    if grid.problems:
        raise ValueError(f"{path}: {grid.problems[0]}")
    return grid


def survey():
    v1_paths = [p for folder in FLOWS for p in sorted(folder.glob("*.svg"))]
    v2_paths = sorted(V2_MOCKS.glob("*.svg"))
    if not v1_paths or not v2_paths:
        raise ValueError("missing mock SVGs")
    for path in v1_paths + v2_paths:
        checked(path)
    print(f"{len(v1_paths)} v1 + {len(v2_paths)} v2 clean SVG grids")


def fixture(tmp, name, env):
    cwd = tmp / name
    if name == "none":
        cwd.mkdir()
    elif name == "strop":
        # Copy only versioned files, not a developer's profile, target or untracked files.
        tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT)
        for rel in tracked.decode().split("\0"):
            if rel and (ROOT / rel).is_file() and not (ROOT / rel).is_symlink():
                (cwd / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / rel, cwd / rel)
    elif name in ("tally", "tally-merge"):
        shutil.copytree(DATA / "tally/project", cwd)

        def git(*args, check=True):
            return subprocess.run(
                ["git", "-c", "user.email=strop@example.invalid", "-c", "user.name=Strop", *args],
                cwd=cwd,
                env=env,
                stdout=subprocess.PIPE,
                check=check,
            )

        git("init", "-q", "-b", "main")
        git("add", ".")
        git("commit", "-qm", "Tally")
        shutil.copytree(DATA / "tally/changes", cwd, dirs_exist_ok=True)
        if name == "tally-merge":
            # Keep the clean addition for the staged section of conflict-1.
            notes = cwd / "notes.md"
            addition = notes.read_bytes()
            notes.unlink()
            git("add", ".")
            git("commit", "-qm", "Add reports")
            ledger = cwd / "src/ledger.rs"
            original = ledger.read_text().splitlines(keepends=True)
            for branch, value in [("voided", "0"), ("main", "1")]:
                if branch == "voided":
                    git("switch", "-qc", branch)
                else:
                    git("switch", "-q", branch)
                original[30] = f"        self.entries.iter().map(|e| e.cents + {value}).sum()\n"
                ledger.write_text("".join(original))
                git("commit", "-qam", branch)
            result = git("merge", "voided", check=False)
            if result.returncode != 1 or not ledger.read_text().splitlines()[30].startswith("<<<<<<<"):
                raise ValueError("expected conflict at src/ledger.rs:31")
            notes.write_bytes(addition)
            git("add", "notes.md")
    else:
        raise ValueError(f"unknown fixture {name}")
    return cwd


def write_config(config, spec):
    config.mkdir(parents=True)
    (config / "config.toml").write_text(f'theme = "{spec["theme"]}"\n')
    if spec.get("completion_server"):
        server = DATA.parent / "fixtures/completion_server.py"
        args = json.dumps(["-I", str(server), "--mode", "members"], ensure_ascii=False)
        (config / "languages.toml").write_text(
            f'[language-server.rust-analyzer]\ncommand = "python3"\nargs = {args}\n'
        )


def capture_one(spec, script, roles):
    with tempfile.TemporaryDirectory(prefix="strop-mock-") as root:
        tmp = Path(root)
        env = {
            "HOME": root,
            "PATH": "/usr/bin:/bin",
            "LANG": "C.UTF-8",
            "SHELL": "/bin/sh",
            "GIT_CONFIG_NOSYSTEM": "1",
            "XDG_CONFIG_HOME": str(tmp / "config"),
        }
        cwd = fixture(tmp, spec["fixture"], env)
        write_config(tmp / "config/strop", spec)
        steps = tmp / "script.strop"
        width, height = spec["size"]
        setup = (DATA / spec["setup"]).read_text() if "setup" in spec else ""
        steps.write_text(f"resize {width} {height}\n" + setup + (DATA / script).read_text())
        frames_path = tmp / "frames.jsonl"
        args = [STROP, "headless", steps, f"--frames={frames_path}"]
        if "file" in spec:
            args.append(spec["file"])
        subprocess.run(args, cwd=cwd, env=env, stdout=subprocess.DEVNULL, check=True, timeout=60)
        grid = last_frame(frames_path, roles["text"], roles["base"])
        if [grid.cols, grid.rows] != spec["size"]:
            raise ValueError(f"{script}: unexpected size {grid.cols}x{grid.rows}")
        return grid


def capture(spec):
    if not ("script" in spec or "strips" in spec):
        raise ValueError(f"capture not yet scripted for #{spec['issue']}")
    roles = json.loads(subprocess.check_output([DEV, "theme-roles", spec["theme"]]))
    if "strips" not in spec:
        return capture_one(spec, spec["script"], roles), roles
    # A design strip contains only bottom rows, separated by blank space.
    rows = []
    for script in spec["strips"]:
        grid = capture_one(spec, script, roles)
        if rows:
            rows.append([Cell(bg=roles["base"]) for _ in range(grid.cols)])
        rows.append(grid.cells[-1])
    return Grid(spec["size"][0], len(rows), roles["text"], roles["base"], rows, []), roles


def same_role(left, right, expected, actual):
    if left is None or right is None:
        return left == right
    # A palette may intentionally share ink between roles (e.g. text and variable).
    choices = [k for k, value in expected.items() if value == left]
    if not choices:
        return left == right
    return any(actual.get(k) == right for k in choices)


def segments(row):
    text = "".join(" " if c.cont else (c.char or " ")[0] for c in row)
    return [(m.start(), m.end()) for m in re.finditer(r"\S+(?: \S+)*", text)]


def contrast(fg, bg):
    def luminance(rgb):
        channels = [int(rgb[i : i + 2], 16) / 255 for i in (1, 3, 5)]
        linear = [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in channels]
        return sum(a * b for a, b in zip(linear, (0.2126, 0.7152, 0.0722)))

    lo, hi = sorted((luminance(fg), luminance(bg)))
    return (hi + 0.05) / (lo + 0.05)


def compare(mock, cap, spec, expected, actual, check_contrast=False, reference=False):
    diffs = []
    if (mock.cols, mock.rows) != (cap.cols, cap.rows):
        return [("size", 0, 0, f"{mock.cols}x{mock.rows} vs {cap.cols}x{cap.rows}")]
    if not reference and "cursor" in spec and cap.cursor != tuple(spec["cursor"]):
        x, y = spec["cursor"]
        diffs.append(("cursor", y, x, f"{(x, y)} vs {cap.cursor}"))
    if not reference and cap.cursor is None and any(c.char == "▏" for row in mock.cells for c in row):
        diffs.append(("cursor", 0, 0, "capture has no cursor"))
    if reference and mock.cursor != cap.cursor:
        diffs.append(("cursor", 0, 0, f"{mock.cursor} vs {cap.cursor}"))
    masked = set()
    for y, x, n, why in spec.get("mask", []):
        if not why.strip() or not (0 <= y < cap.rows and 0 <= x < x + n <= cap.cols):
            raise ValueError("invalid mask")
        masked.update((y, i) for i in range(x, x + n))
    for y, (left, right) in enumerate(zip(mock.cells, cap.cells)):
        layout = spec.get("kind") == "layout" and y not in spec["exact_rows"] and not reference
        if layout:
            a, b = segments(left), segments(right)
            if [i for i, _ in a] != [i for i, _ in b]:
                diffs.append(("layout", y, 0, f"columns {a} vs {b}"))
            if a and b and a[-1][1] >= mock.cols - 2 and a[-1][1] != b[-1][1]:
                diffs.append(("layout", y, a[-1][0], "right edge moved"))
        for x, (l, r) in enumerate(zip(left, right)):
            if (y, x) in masked and not reference:
                continue
            if not reference and "cursor" not in spec and cap.cursor == (x, y):
                # An isolated filled block, not an entire cursor line or the page ground.
                neighbours = [left[i].bg for i in (x - 1, x + 1) if 0 <= i < cap.cols]
                if l.char not in ("▏", "█") and (l.bg == mock.default_bg or l.bg in neighbours):
                    diffs.append(("cursor", y, x, "no caret or cursor block"))
                continue
            if l.cont and r.cont:
                continue
            lc, lf, lb, *lw = norm(l)
            rc, rf, rb, *rw = norm(r)
            if not layout and (lc != rc or l.cont != r.cont):
                diffs.append(("text", y, x, f"{lc!r} vs {rc!r}"))
            if (
                not same_role(lb, rb, expected, actual)
                or (not layout or (lf and rf))
                and (not same_role(lf, rf, expected, actual) or lw != rw)
            ):
                diffs.append(("style", y, x, f"{norm(l)[1:]} vs {norm(r)[1:]}"))
            if check_contrast and rf and rc not in "│─▎▌▐" and contrast(rf, rb) < 4.5:
                diffs.append(("contrast", y, x, f"{rf}/{rb} below 4.5:1"))
    return diffs


def picture(path, mock, cap, diffs):
    width = max(mock.cols, cap.cols) * 8.4 + 24
    height = max(mock.rows, cap.rows) * 17.5 + 48
    parts = [
        (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width * 2} {height}" '
            'font-family="monospace" font-size="14">'
        ),
        '<rect width="100%" height="100%" fill="#151515"/>',
    ]
    marked = {(y, x) for _, y, x, _ in diffs}
    for index, (label, grid) in enumerate([("Reference", mock), ("Capture", cap)]):
        parts.append(f'<g transform="translate({index * width + 12},30)">')
        parts.append(f'<text y="-9" fill="white">{label}</text>')
        for y, row in enumerate(grid.cells):
            for x, cell in enumerate(row):
                px, py = x * 8.4, y * 17.5
                parts.append(
                    f'<rect x="{px:.1f}" y="{py}" width="8.4" height="17.5" fill="{cell.bg}"/>'
                )
            for x, cell in enumerate(row):
                px, py = x * 8.4, y * 17.5
                if cell.char.strip() and not cell.cont:
                    style = ' font-weight="bold"' if cell.bold else ""
                    style += ' font-style="italic"' if cell.italic else ""
                    style += ' text-decoration="underline"' if cell.underline else ""
                    parts.append(
                        f'<text x="{px:.1f}" y="{py + 13.3:.1f}" fill="{cell.fg}"{style}>'
                        f"{html.escape(cell.char)}</text>"
                    )
                if (y, x) in marked or grid.cursor == (x, y):
                    ink = "#00ffee" if grid.cursor == (x, y) else "#ff3355"
                    parts.append(
                        f'<rect x="{px:.1f}" y="{py}" width="8.4" height="17.5" '
                        f'fill="none" stroke="{ink}"/>'
                    )
        parts.append("</g>")
    path.write_text("\n".join(parts + ["</svg>"]))


def check(name, theme=None, output=None):
    spec = FRAMES[name]
    if theme and theme != spec["theme"]:
        mock, expected = capture(dict(spec, theme="copper"))
        cap, actual = capture(dict(spec, theme=theme))
        diffs = compare(mock, cap, spec, expected, actual, check_contrast=True, reference=True)
    else:
        mock = checked(ROOT / spec["mock"])
        cap, actual = capture(spec)
        diffs = compare(
            mock, cap, spec, MOCK_ROLES[spec["theme"]], actual, check_contrast=spec["theme"] != "copper"
        )
    counts = Counter(d[0] for d in diffs)
    print(
        f"{name} ({theme or spec['theme']}) {cap.cols}x{cap.rows}:",
        " ".join(f"{k}={counts[k]}" for k in ("size", "layout", "text", "style", "cursor", "contrast")),
        "documented differences:",
        spec["differences"],
    )
    lines = [f"  {kind} ({x},{y}): {why}" for kind, y, x, why in diffs]
    for line in lines[:8]:
        print(line)
    if output:
        output.mkdir(parents=True, exist_ok=True)
        picture(output / f"{name}.svg", mock, cap, diffs)
        (output / f"{name}.txt").write_text("\n".join(lines))
    return bool(diffs)


def capture_inline(fixture_name, script_text, size=(100, 30), file_arg=None, theme="copper"):
    roles = json.loads(subprocess.check_output([DEV, "theme-roles", theme]))
    with tempfile.TemporaryDirectory(prefix="strop-v2-gate-") as root:
        tmp = Path(root)
        env = {
            "HOME": root,
            "PATH": "/usr/bin:/bin",
            "LANG": "C.UTF-8",
            "SHELL": "/bin/sh",
            "GIT_CONFIG_NOSYSTEM": "1",
            "XDG_CONFIG_HOME": str(tmp / "config"),
        }
        cwd = fixture(tmp, fixture_name, env)
        write_config(tmp / "config/strop", {"theme": theme})
        steps = tmp / "script.strop"
        steps.write_text(f"resize {size[0]} {size[1]}\n" + script_text)
        frames_path = tmp / "frames.jsonl"
        args = [STROP, "headless", steps, f"--frames={frames_path}"]
        if file_arg:
            args.append(file_arg)
        subprocess.run(args, cwd=cwd, env=env, stdout=subprocess.DEVNULL, check=True, timeout=60)
        return last_frame(frames_path, roles["text"], roles["base"]), roles


def verify_v2_surfaces():
    """Real blocking Visual Polish v2 surface contract checks over live headless captures."""
    failures = []

    def expect(surface, cond, msg):
        if not cond:
            failures.append(f"v2-{surface}: {msg}")

    # 1. Find File empty (Space f): 2-row tonal header, raised prompt well, concise hints, Rust preview.
    grid, roles = capture_inline(
        "tally",
        "settle\nkeys <space>f\nsettle\nframe\n",
        file_arg="src/main.rs",
    )
    rows = grid.text()
    expect("find-empty", "files" in rows[0] and "open" in rows[0] and "files ·" in rows[0], f"row0={rows[0]!r}")
    expect("find-empty", "language:rs  path:src/  -path:test" in rows[1], f"row1={rows[1]!r}")
    expect("find-empty", grid.cells[1][2].bg == roles["raised"], f"prompt well bg={grid.cells[1][2].bg}")
    expect("find-empty", any("TOML · " in r and "lines" in r for r in rows), "missing TOML · N lines preview header")

    # 2. Find File filtered (Space f + language:rs): syntax-tinted qualifier key + value + active filter count.
    grid, roles = capture_inline(
        "tally",
        "settle\nkeys <space>f\nsettle\nkeys language:rs\nsettle\nframe\n",
        file_arg="src/main.rs",
    )
    rows = grid.text()
    expect("find-filtered", "1 active filter" in rows[1], f"row1={rows[1]!r}")
    expect("find-filtered", any("Rust · " in r and "lines" in r for r in rows), "missing Rust · N lines preview header")
    key_col = rows[1].index("language:")
    val_col = rows[1].index("rs", key_col)
    expect("find-filtered", grid.cells[1][key_col].fg == roles["keyword"] and grid.cells[1][key_col].bold, "qualifier key not keyword+bold")
    expect("find-filtered", grid.cells[1][val_col].fg == roles["type"] and grid.cells[1][val_col].bold, "qualifier value not type+bold")

    # 3. Buffers (Space b) with dirty buffer: modified count, tab all files hint, amber dirty dot.
    grid, roles = capture_inline(
        "tally",
        "settle\nkeys i//<space>edit<esc><space>b\nsettle\nframe\n",
        file_arg="src/main.rs",
    )
    rows = grid.text()
    expect("buffers", "1 open · 1 modified" in rows[0], f"row0={rows[0]!r}")
    expect("buffers", "tab all files" in rows[1], f"row1={rows[1]!r}")
    dot_col = rows[2].index("●") if "●" in rows[2] else -1
    expect("buffers", dot_col >= 0 and grid.cells[2][dot_col].fg == roles["warning"], f"dirty dot not warning amber in {rows[2]!r}")

    # 4. Search & Replace live (Space R): replace title, raised Find/With wells, Aa .* \b chips, skipped + live diff preview.
    grid, roles = capture_inline(
        "tally",
        "settle\nkeys <space>Rtotal_cents\nsettle\nkeys <tab>sum_cents<c-x><down>\nsettle\nframe\n",
        file_arg="src/ledger.rs",
    )
    rows = grid.text()
    expect("replace-live", rows[0].lstrip().startswith("replace") and "skipped" in rows[0], f"row0={rows[0]!r}")
    expect("replace-live", "Find" in rows[1] and "❯" not in rows[1] and "Aa" in rows[1] and ".*" in rows[1] and r"\b" in rows[1], f"row1={rows[1]!r}")
    expect("replace-live", "❯ With" in rows[2] and grid.cells[1][2].bg == roles["raised"] and grid.cells[2][2].bg == roles["raised"], f"row2={rows[2]!r}")
    expect("replace-live", any("skipped" in r and "×" in r for r in rows[3:12]), "missing × skipped hit row")
    expect("replace-live", any("live diff preview" in r for r in rows), "missing live diff preview header")

    # 5. Which-Key Space: Workspace column + ! shell command + = format buffer.
    grid, _ = capture_inline("tally", "settle\nkeys <space>\nframe\n", file_arg="src/ledger.rs")
    rows = grid.text()
    expect("which-key-space", any("Find" in r and "Code" in r and "Workspace" in r for r in rows), "missing Find/Code/Workspace columns")
    expect("which-key-space", any("shell command" in r for r in rows) and any("format buffer" in r for r in rows), "missing ! / = entries")

    # 6. Hunk card (Space g p): bottom hairline separator + direct s stage / X discard actions.
    grid, _ = capture_inline(
        "tally",
        "settle\nkeys 25G<space>gp\nsettle\nframe\n",
        file_arg="src/ledger.rs",
    )
    rows = grid.text()
    expect("hunk-card", any("unstaged · hunk" in r for r in rows), "missing hunk card title")
    expect("hunk-card", any("s stage" in r and "X discard" in r for r in rows), "missing hunk card single-key footer")
    expect("hunk-card", any("────────" in r and "unstaged" not in r for r in rows), "missing hunk card bottom hairline")

    # 7. Welcome screen: ctrl-z suspend to shell.
    grid, _ = capture_inline("none", "settle\nframe\n")
    rows = grid.text()
    expect("welcome", any("ctrl-z" in r and "suspend to shell" in r for r in rows), "missing ctrl-z suspend to shell")

    if failures:
        for item in failures:
            print(f"FAIL {item}", file=sys.stderr)
        return True
    print("v2 surface gate: 7/7 Visual Polish v2 surfaces verified")
    return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    cmds = parser.add_subparsers(dest="cmd", required=True)
    cmds.add_parser("survey")
    cmds.add_parser("gate")
    reader = cmds.add_parser("read")
    reader.add_argument("svg", type=Path)
    reader.add_argument("--text", action="store_true")
    reader.add_argument("--styles", action="store_true")
    for cmd in ("capture", "compare", "sheet"):
        sub = cmds.add_parser(cmd)
        sub.add_argument("names", nargs="+" if cmd == "sheet" else 1, choices=FRAMES)
        sub.add_argument("--theme", choices=("copper", "copper-light", "alder", "carbide"))
        if cmd == "sheet":
            sub.add_argument("-o", type=Path, required=True)
    args = parser.parse_args()
    if args.cmd == "read":
        grid = checked(args.svg)
        if args.text or not args.styles:
            print("\n".join(grid.text()))
        if args.styles:
            for y in range(grid.rows):
                print(f"{y:>3}: {style_runs(grid, y)}")
    elif args.cmd == "survey":
        survey()
    elif args.cmd == "capture":
        spec = FRAMES[args.names[0]]
        grid, _ = capture(dict(spec, theme=args.theme or spec["theme"]))
        print(json.dumps(asdict(grid), ensure_ascii=False))
    elif args.cmd == "gate":
        survey()
        failed = verify_v2_surfaces()
        for name, spec in FRAMES.items():
            if spec["matched"]:
                failed |= check(name)
                if spec["theme"] == "copper":
                    for theme in ("copper-light", "alder", "carbide"):
                        failed |= check(name, theme)
        return int(failed)
    else:
        failed = False
        for name in args.names:
            failed |= check(name, args.theme, getattr(args, "o", None))
        return int(failed)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, ET.ParseError, subprocess.SubprocessError) as exc:
        sys.exit(f"mock-compare: {exc}")
