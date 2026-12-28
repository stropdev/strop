#!/usr/bin/env python3
"""
Strop Design Review v2 — Cell-Grid-Exact Terminal SVG Generator
Generates 31 reproducible, WCAG-verified terminal SVG mockups on the exact
8.4 × 17.5 monospace cell grid (100×30 = 864×549) used by Strop's reference frames.
"""

from __future__ import annotations
import os
import re
from xml.sax.saxutils import escape

OUT_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "svg")
CW = 8.4
CH = 17.5
PAD = 12.0
BASE_Y = 13.3
FONT = 'ui-monospace, "Cascadia Mono", "JetBrains Mono", "DejaVu Sans Mono", Menlo, Consolas, monospace'

# ─────────────────────────────────────────────────────────────────────────────
# v2 Refined Palettes (0/108 text contrast failures, >= 3.0:1 structural dividers)
# ─────────────────────────────────────────────────────────────────────────────
THEMES = {
    "copper": {
        "name": "Copper (Wada 263 · v2)",
        "base": "#201e1c",
        "surface": "#2a2826",
        "raised": "#35322f",
        "cursorline": "#262422",
        "selection": "#2c3c44",       # v2 nudge from #32434a -> accent 4.95:1 (was 4.46:1)
        "preview": "#43332a",
        "flash": "#685329",
        "pair": "#2a3e3a",            # v2 nudge from #2f4440 -> accent 4.92:1 (was 4.49:1)
        "diff_add_bg": "#243530",
        "diff_del_bg": "#3f2a24",
        "diff_add_strong": "#2f4f45",
        "diff_del_strong": "#663527",
        "text": "#efebe3",
        "secondary": "#d0cabf",
        "muted": "#968f85",
        "faint": "#767068",           # v2 promoted from #625d57 -> 3.39:1 base / 3.00:1 surface
        "guide": "#3d3a35",
        "scrollbar": "#807b75",
        "on_accent": "#1f130b",
        "accent": "#e8985f",
        "mode_insert": "#b5decc",
        "mode_visual": "#a9c3cf",
        "mode_replace": "#e98f77",
        "mode_pending": "#eeb480",
        "mode_shell": "#8fc7c4",
        "mode_excerpt": "#c9b2c4",
        "error": "#ef9584",
        "warning": "#eeb480",
        "info": "#a9c3cf",
        "hint": "#b5decc",
        "diff_add": "#a4d3bd",
        "diff_del": "#f0a08c",
        "diff_change": "#a9c3cf",
        "syn_kw": "#a9c3cf",
        "syn_type": "#b5decc",
        "syn_str": "#b9cf9b",
        "syn_op": "#d0cabf",
        "syn_comment": "#968f85",
        "syn_link": "#a9c3cf",
    },
    "copper-light": {
        "name": "Copper Light (Wada 343 · v2)",
        "base": "#f7f4ed",
        "surface": "#efebe1",
        "raised": "#e2ddd1",
        "cursorline": "#f1ede4",
        "selection": "#e3c993",       # 1.47:1 vs base (clears 1.45 floor)
        "preview": "#f5e5d5",
        "flash": "#e9be6c",
        "pair": "#cfe0dc",
        "diff_add_bg": "#e0ebdf",
        "diff_del_bg": "#f4dfda",
        "diff_add_strong": "#bbd8c4",
        "diff_del_strong": "#eebcb4",
        "text": "#1d2320",
        "secondary": "#424943",
        "muted": "#4e5448",
        "faint": "#7e7a71",           # v2 promoted from #a39f96 -> 3.89:1 base / 3.59:1 surface
        "guide": "#d5d0c4",
        "scrollbar": "#817d74",
        "on_accent": "#ffffff",
        "accent": "#8d3f16",          # v2 deepened from #9a4a1e -> 4.57:1 on selection (was 3.87:1)
        "mode_insert": "#28583f",
        "mode_visual": "#064f6e",
        "mode_replace": "#8f2e25",
        "mode_pending": "#60470c",
        "mode_shell": "#14546a",
        "mode_excerpt": "#57448a",
        "error": "#8f2e25",
        "warning": "#60470c",
        "info": "#064f6e",
        "hint": "#35533a",
        "diff_add": "#28583f",
        "diff_del": "#8f2e25",
        "diff_change": "#064f6e",
        "syn_kw": "#064f6e",
        "syn_type": "#0d5c74",
        "syn_str": "#3d5626",
        "syn_op": "#424943",
        "syn_comment": "#4e5448",
        "syn_link": "#064f6e",
    },
    "alder": {
        "name": "Alder (Wada 268 · v2)",
        "base": "#1a2019",
        "surface": "#232b21",
        "raised": "#2f382c",
        "cursorline": "#20271e",
        "selection": "#34423b",
        "preview": "#3d3320",
        "flash": "#5f4a22",
        "pair": "#2c3f37",
        "diff_add_bg": "#213527",
        "diff_del_bg": "#3d2a24",
        "diff_add_strong": "#2f5238",
        "diff_del_strong": "#66382a",
        "text": "#ece9dc",
        "secondary": "#c9cbba",
        "muted": "#b2b6a3",
        "faint": "#798270",           # v2 promoted from #5f6856 -> 3.64:1 on surface
        "guide": "#37402f",
        "scrollbar": "#798270",
        "on_accent": "#1c1206",
        "accent": "#e29a52",
        "mode_insert": "#bce4e5",
        "mode_visual": "#d3b2b1",
        "mode_replace": "#e58f78",
        "mode_pending": "#e0b25e",
        "mode_shell": "#bce4e5",
        "mode_excerpt": "#d3b2b1",
        "error": "#f0998a",
        "warning": "#e0b25e",
        "info": "#bce4e5",
        "hint": "#b4cf86",
        "diff_add": "#b4cf86",
        "diff_del": "#f0a596",
        "diff_change": "#bce4e5",
        "syn_kw": "#dcab9f",
        "syn_type": "#bce4e5",
        "syn_str": "#b4cf86",
        "syn_op": "#c9cbba",
        "syn_comment": "#b2b6a3",
        "syn_link": "#bce4e5",
    },
    "carbide": {
        "name": "Carbide (High Contrast · v2)",
        "base": "#0b0c0f",
        "surface": "#14161b",
        "raised": "#1d2027",
        "cursorline": "#111318",
        "selection": "#2f4a6e",
        "preview": "#5a3d0c",
        "flash": "#8a5e14",
        "pair": "#3b4a63",
        "diff_add_bg": "#143d1f",
        "diff_del_bg": "#4a1a22",
        "diff_add_strong": "#1e5a2e",
        "diff_del_strong": "#6a2630",
        "text": "#f4f2ec",
        "secondary": "#cfd3da",
        "muted": "#a3a9b4",
        "faint": "#6a7280",
        "guide": "#3a3f48",
        "scrollbar": "#7c8594",
        "on_accent": "#0b0c0f",
        "accent": "#ffb74a",
        "mode_insert": "#9be08f",
        "mode_visual": "#cfaaff",
        "mode_replace": "#ff8a8a",
        "mode_pending": "#f0c060",
        "mode_shell": "#7fd6e4",
        "mode_excerpt": "#cfaaff",
        "error": "#ff7b86",
        "warning": "#f0c060",
        "info": "#8fc8ff",
        "hint": "#a3a9b4",
        "diff_add": "#9be08f",
        "diff_del": "#ff7b86",
        "diff_change": "#f0c060",
        "syn_kw": "#dcb0ff",
        "syn_type": "#8fe3cf",
        "syn_str": "#c3e088",
        "syn_op": "#d8dbe2",
        "syn_comment": "#9aa1ad",
        "syn_link": "#8fc8ff",
    },
}


class Cell:
    __slots__ = ("ch", "fg", "bg", "bold", "italic", "underline", "strike")

    def __init__(self, fg: str, bg: str):
        self.ch = " "
        self.fg = fg
        self.bg = bg
        self.bold = False
        self.italic = False
        self.underline = False
        self.strike = False


class Grid:
    def __init__(self, cols: int, rows: int, theme_key: str = "copper", title: str = "strop"):
        self.cols = cols
        self.rows = rows
        self.t = THEMES[theme_key]
        self.title = title
        self.cells = [
            [Cell(self.t["text"], self.t["base"]) for _ in range(cols)]
            for _ in range(rows)
        ]
        # Vector overlays drawn after text for crisp bars, beams, thumbs
        self.overlays: list[str] = []

    def fill(self, x: int, y: int, w: int, h: int, bg: str, fg: str | None = None):
        for r in range(max(0, y), min(self.rows, y + h)):
            for c in range(max(0, x), min(self.cols, x + w)):
                cell = self.cells[r][c]
                cell.bg = bg
                cell.ch = " "
                cell.bold = cell.italic = cell.underline = cell.strike = False
                if fg is not None:
                    cell.fg = fg

    def put(
        self,
        x: int,
        y: int,
        text: str,
        fg: str | None = None,
        bg: str | None = None,
        bold: bool = False,
        italic: bool = False,
        underline: bool = False,
        strike: bool = False,
        max_x: int | None = None,
    ) -> int:
        if y < 0 or y >= self.rows:
            return x
        limit = self.cols if max_x is None else min(self.cols, max_x)
        col = x
        for ch in text:
            if col >= limit:
                break
            if col >= 0:
                cell = self.cells[y][col]
                cell.ch = ch
                if fg is not None:
                    cell.fg = fg
                if bg is not None:
                    cell.bg = bg
                cell.bold = bold
                cell.italic = italic
                cell.underline = underline
                cell.strike = strike
            col += 1
        return col

    def put_right(self, y: int, text: str, margin: int = 2, fg: str | None = None, bg: str | None = None, bold: bool = False, italic: bool = False):
        x = self.cols - margin - len(text)
        return self.put(x, y, text, fg=fg, bg=bg, bold=bold, italic=italic)

    def hrule(self, x: int, y: int, w: int, fg: str | None = None, bg: str | None = None):
        self.put(x, y, "─" * max(0, w), fg=fg or self.t["guide"], bg=bg)

    def left_bar(self, x: int, y: int, color: str | None = None, width_frac: float = 0.5):
        """Crisp half-cell left accent/git bar (▌ or ▎)."""
        col = color or self.t["accent"]
        px = PAD + x * CW
        py = PAD + y * CH
        pw = CW * width_frac
        self.overlays.append(
            f'<rect x="{px:.2f}" y="{py:.2f}" width="{pw:.2f}" height="{CH:.2f}" fill="{col}"/>'
        )

    def right_thumb(self, x: int, y: int, rows: int = 1, color: str | None = None):
        """Crisp half-cell right scrollbar thumb (▐)."""
        col = color or self.t["scrollbar"]
        px = PAD + x * CW + CW * 0.5
        py = PAD + y * CH
        pw = CW * 0.5
        ph = CH * rows
        self.overlays.append(
            f'<rect x="{px:.2f}" y="{py:.2f}" width="{pw:.2f}" height="{ph:.2f}" fill="{col}"/>'
        )

    def beam_cursor(self, x: int, y: int, color: str | None = None):
        col = color or self.t["accent"]
        px = PAD + x * CW
        py = PAD + y * CH + 1.5
        self.overlays.append(
            f'<rect x="{px:.2f}" y="{py:.2f}" width="2.00" height="{CH - 3.0:.2f}" fill="{col}"/>'
        )

    def block_cursor(self, x: int, y: int, ch: str | None = None):
        if 0 <= y < self.rows and 0 <= x < self.cols:
            cell = self.cells[y][x]
            if ch is not None:
                cell.ch = ch
            cell.bg = self.t["accent"]
            cell.fg = self.t["on_accent"]
            cell.bold = True

    def dim_rect(self, x: int, y: int, w: int, h: int, factor: float = 0.45):
        """Blend colors toward base for dimmed backdrop."""
        br, bg_, bb = _hex_to_rgb(self.t["base"])
        for r in range(max(0, y), min(self.rows, y + h)):
            for c in range(max(0, x), min(self.cols, x + w)):
                cell = self.cells[r][c]
                cell.fg = _blend(cell.fg, (br, bg_, bb), factor)
                if cell.bg != self.t["base"]:
                    cell.bg = _blend(cell.bg, (br, bg_, bb), factor)

    def to_svg(self) -> str:
        W = self.cols * CW + 2 * PAD
        H = self.rows * CH + 2 * PAD
        out = [
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W:.1f} {H:.1f}" width="{W:.1f}" height="{H:.1f}" role="img" aria-labelledby="t">',
            f'<title id="t">{escape(self.title)}</title>',
            f'<rect width="{W:.1f}" height="{H:.1f}" rx="8" fill="{self.t["base"]}"/>',
            f'<g font-family=\'{FONT}\' font-size="14.0" fill="{self.t["text"]}" xml:space="preserve">',
        ]
        # 1. Background runs (skip cells matching base)
        for r in range(self.rows):
            py = PAD + r * CH
            c = 0
            while c < self.cols:
                bg = self.cells[r][c].bg
                start = c
                while c < self.cols and self.cells[r][c].bg == bg:
                    c += 1
                if bg != self.t["base"]:
                    px = PAD + start * CW
                    pw = (c - start) * CW
                    out.append(
                        f'<rect x="{px:.2f}" y="{py:.2f}" width="{pw:.2f}" height="{CH:.2f}" fill="{bg}"/>'
                    )

        # 2. Text runs merged by style
        for r in range(self.rows):
            ty = PAD + r * CH + BASE_Y
            c = 0
            while c < self.cols:
                cell = self.cells[r][c]
                if cell.ch == " " and not cell.underline and not cell.strike:
                    c += 1
                    continue
                style = (cell.fg, cell.bold, cell.italic, cell.underline, cell.strike)
                start = c
                chars = []
                while c < self.cols:
                    cc = self.cells[r][c]
                    st = (cc.fg, cc.bold, cc.italic, cc.underline, cc.strike)
                    if st != style:
                        break
                    if cc.ch == " " and not cc.underline and not cc.strike:
                        # Peek ahead: merge single space if next char has same style
                        if c + 1 < self.cols:
                            nxt = self.cells[r][c + 1]
                            nst = (nxt.fg, nxt.bold, nxt.italic, nxt.underline, nxt.strike)
                            if nst == style and nxt.ch != " ":
                                chars.append("\u00a0")
                                c += 1
                                continue
                        break
                    chars.append("\u00a0" if cc.ch == " " else cc.ch)
                    c += 1
                if not chars:
                    continue
                txt = "".join(chars)
                px = PAD + start * CW
                tw = len(chars) * CW
                fg, bold, italic, underline, strike = style
                attrs = [f'x="{px:.2f}"', f'y="{ty:.2f}"', f'textLength="{tw:.2f}"', 'lengthAdjust="spacingAndGlyphs"']
                if fg != self.t["text"]:
                    attrs.append(f'fill="{fg}"')
                if bold:
                    attrs.append('font-weight="bold"')
                if italic:
                    attrs.append('font-style="italic"')
                out.append(f'<text {" ".join(attrs)}>{escape(txt)}</text>')
                if underline:
                    uy = PAD + r * CH + CH - 2.0
                    out.append(
                        f'<rect x="{px:.2f}" y="{uy:.2f}" width="{tw:.2f}" height="1.25" fill="{fg}" opacity="0.85"/>'
                    )
                if strike:
                    sy = PAD + r * CH + CH * 0.52
                    out.append(
                        f'<rect x="{px:.2f}" y="{sy:.2f}" width="{tw:.2f}" height="1.15" fill="{fg}" opacity="0.7"/>'
                    )

        # 3. Vector overlays (bars, thumbs, beams)
        out.extend(self.overlays)
        out.append("</g></svg>")
        return "\n".join(out)

    def save(self, filename: str):
        os.makedirs(OUT_DIR, exist_ok=True)
        path = os.path.join(OUT_DIR, filename)
        with open(path, "w", encoding="utf-8") as f:
            f.write(self.to_svg())


def _hex_to_rgb(h: str) -> tuple[int, int, int]:
    h = h.lstrip("#")
    return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)


def _blend(h: str, base_rgb: tuple[int, int, int], factor: float) -> str:
    r, g, b = _hex_to_rgb(h)
    nr = int(round(r * factor + base_rgb[0] * (1.0 - factor)))
    ng = int(round(g * factor + base_rgb[1] * (1.0 - factor)))
    nb = int(round(b * factor + base_rgb[2] * (1.0 - factor)))
    return f"#{nr:02x}{ng:02x}{nb:02x}"


# ─────────────────────────────────────────────────────────────────────────────
# Rust Syntax Tokenizer (lightweight & faithful to Strop's Wada token map)
# ─────────────────────────────────────────────────────────────────────────────
RUST_KW = {
    "use", "pub", "fn", "struct", "enum", "impl", "let", "mut", "if", "else",
    "match", "for", "in", "return", "where", "const", "type", "mod", "crate",
    "self", "Self", "as", "ref", "true", "false", "async", "await",
}
RUST_TYPES = {
    "Ledger", "Entry", "String", "BTreeMap", "HashMap", "Vec", "Option", "Result",
    "Section", "StatusLine", "Tokens", "Line", "Span", "Rect", "PathBuf", "Hunk",
    "i64", "usize", "u16", "bool", "str", "Some", "None", "Ok", "Err",
}
TOKEN_RE = re.compile(
    r'(///.*|//.*|"(?:\\.|[^"\\])*"|\'[^\']\'|#\[[^\]]*\]|\b[0-9][0-9_]*\b|\b[A-Za-z_][A-Za-z0-9_]*\b|::|->|=>|[{}()\[\];,.:<>&*=+/\-!|]+|\s+)'
)


def paint_rust(g: Grid, x: int, y: int, code: str, bg: str | None = None, max_x: int | None = None, highlight_substr: tuple[str, str, str, bool] | None = None):
    """Paint a Rust code line with bold fn/struct definitions and italic comments."""
    t = g.t
    col = x
    prev_kw = ""
    for m in TOKEN_RE.finditer(code):
        tok = m.group(0)
        fg = t["text"]
        bold = False
        italic = False
        if tok.startswith("//"):
            fg = t["syn_comment"]
            italic = True
        elif tok.startswith('"') or tok.startswith("'") or (tok[0].isdigit()):
            fg = t["syn_str"]
        elif tok.startswith("#["):
            fg = t["syn_op"]
        elif tok in RUST_KW:
            fg = t["syn_kw"]
        elif prev_kw in ("fn", "struct", "enum") and tok[0].isalpha():
            fg = t["text"]
            bold = True
        elif tok in RUST_TYPES or (tok[0].isupper() and tok.isidentifier()):
            fg = t["syn_type"]
        elif not tok[0].isalnum() and tok[0] != "_" and not tok.isspace():
            fg = t["syn_op"]
        if not tok.isspace():
            prev_kw = tok

        # Optional substring highlight (e.g. search match)
        if highlight_substr and highlight_substr[0] in tok:
            needle, hfg, hbg, hbold = highlight_substr
            idx = tok.find(needle)
            pre, mid, suf = tok[:idx], tok[idx:idx + len(needle)], tok[idx + len(needle):]
            if pre:
                col = g.put(col, y, pre, fg=fg, bg=bg, bold=bold, italic=italic, max_x=max_x)
            col = g.put(col, y, mid, fg=hfg, bg=hbg, bold=hbold, max_x=max_x)
            if suf:
                col = g.put(col, y, suf, fg=fg, bg=bg, bold=bold, italic=italic, max_x=max_x)
        else:
            col = g.put(col, y, tok, fg=fg, bg=bg, bold=bold, italic=italic, max_x=max_x)
    return col


# ─────────────────────────────────────────────────────────────────────────────
# Shared Chrome Components (Modeline, KeyRow, Buffer Gutter)
# ─────────────────────────────────────────────────────────────────────────────
def chip_pad(label: str) -> str:
    label = label[:8]
    free = 10 - len(label)
    left = free // 2
    return " " * left + label + " " * (free - left)


def paint_chip(g: Grid, x: int, y: int, label: str, tone: str = "normal"):
    t = g.t
    txt = chip_pad(label)
    if tone == "normal":
        g.put(x, y, txt, fg=t["secondary"], bg=t["surface"], bold=True)
    else:
        bg_map = {
            "insert": t["mode_insert"],
            "visual": t["mode_visual"],
            "pending": t["mode_pending"],
            "replace": t["mode_replace"],
            "shell": t["mode_shell"],
            "excerpt": t["mode_excerpt"],
        }
        g.put(x, y, txt, fg=t["on_accent"], bg=bg_map[tone], bold=True)


def paint_modeline(
    g: Grid,
    y: int,
    chip_label: str = "NORMAL",
    tone: str = "normal",
    dir_part: str = "src/",
    name: str = "ledger.rs",
    dirty: bool = False,
    scope: list[str] | None = None,
    pending: str = "",
    visual_lines: str = "",
    search: str = "",
    errors: int = 0,
    warnings: int = 0,
    lsp_fail: bool = False,
    indent: str = "",
    rec: str = "",
    remote: str = "",
    branch: str = "main*",
    pos: str = "18:14",
):
    t = g.t
    g.fill(0, y, g.cols, 1, t["surface"])
    paint_chip(g, 0, y, chip_label, tone)
    col = 11
    if remote:
        col = g.put(col, y, remote + " ", fg=t["muted"], bg=t["surface"])
    if dir_part:
        col = g.put(col, y, dir_part, fg=t["muted"], bg=t["surface"])
    col = g.put(col, y, name, fg=t["text"], bg=t["surface"], bold=True)
    if dirty:
        col = g.put(col, y, " ●", fg=t["warning"], bg=t["surface"])
    if scope:
        col += 2
        for i, seg in enumerate(scope):
            if i > 0:
                # v2 contrast fix: scope separator in muted (>=4.5:1), NOT faint!
                col = g.put(col, y, " › ", fg=t["muted"], bg=t["surface"])
            ink = t["secondary"] if i == len(scope) - 1 else t["muted"]
            col = g.put(col, y, seg, fg=ink, bg=t["surface"])

    # Right side: build right-to-left
    right_parts: list[tuple[str, str, bool]] = []
    if pending:
        right_parts.append((pending, t["text"], True))
    if visual_lines:
        right_parts.append((visual_lines, t["secondary"], False))
    if search:
        right_parts.append((search, t["secondary"], False))
    if errors or warnings:
        if errors:
            right_parts.append((f"●{errors}", t["error"], False))
        if warnings:
            right_parts.append((f"▲{warnings}", t["warning"], False))
    if lsp_fail:
        right_parts.append(("LSP!", t["error"], True))
    if indent:
        right_parts.append((indent, t["muted"], False))
    if rec:
        right_parts.append((rec, t["error"], False))
    if branch:
        right_parts.append((branch, t["muted"], False))
    if pos:
        right_parts.append((pos, t["accent"], True))

    # Measure total width with 2-cell group gaps (1-cell between err/warn)
    total_w = 0
    for i, (txt, _, _) in enumerate(right_parts):
        if i > 0:
            prev_txt = right_parts[i - 1][0]
            gap = 1 if (prev_txt.startswith("●") and txt.startswith("▲")) else 2
            total_w += gap
        total_w += len(txt)

    rx = g.cols - 1 - total_w
    for i, (txt, fg, bold) in enumerate(right_parts):
        if i > 0:
            prev_txt = right_parts[i - 1][0]
            rx += 1 if (prev_txt.startswith("●") and txt.startswith("▲")) else 2
        rx = g.put(rx, y, txt, fg=fg, bg=t["surface"], bold=bold)


def paint_keyrow(
    g: Grid,
    y: int,
    chip_label: str,
    tone: str,
    keys: list[tuple[str, str]],
    right_note: str = "",
    right_fg: str | None = None,
    left_label: str = "",
):
    t = g.t
    g.fill(0, y, g.cols, 1, t["surface"])
    paint_chip(g, 0, y, chip_label, tone)
    col = 12
    if left_label:
        col = g.put(col, y, left_label, fg=t["text"], bg=t["surface"], bold=True)
        col += 3
    for i, (k, desc) in enumerate(keys):
        if i > 0:
            col += 3
        if col + len(k) + 1 + len(desc) >= g.cols - (len(right_note) + 3 if right_note else 1):
            break
        col = g.put(col, y, k, fg=t["text"], bg=t["surface"], bold=True)
        col += 1
        col = g.put(col, y, desc, fg=t["muted"], bg=t["surface"])
    if right_note:
        g.put_right(y, right_note, margin=1, fg=right_fg or t["muted"], bg=t["surface"])


# ─────────────────────────────────────────────────────────────────────────────
# Sample Source Files
# ─────────────────────────────────────────────────────────────────────────────
REPORT_RS = [
    "use crate::ledger::Ledger;",
    "",
    "/// One line per account, widest name first in the column.",
    "pub fn render(ledger: &Ledger) -> String {",
    "    let totals = ledger.by_account();",
    "    let width = totals.keys().map(|name| name.len()).max().unwrap_or(0);",
    "    let mut out = String::new();",
    "    if ledger.is_empty() {",
    '        return "no entries\\n".into();',
    "    }",
    "    for (account, cents) in totals {",
    '        let line = format!("{account:<width$}  {}\\n", money(cents));',
    "        out.push_str(&line);",
    "    }",
    "    out",
    "}",
    "",
    "/// Format whole cents as a signed decimal string.",
    "pub fn money(cents: i64) -> String {",
    '    let sign = if cents < 0 { "-" } else { "" };',
    "    let cents = cents.abs();",
    '    format!("{sign}{}.{:02}", cents / 100, cents % 100)',
    "}",
    "",
    "/// A share of the ledger's total_cents, in whole percent.",
    "pub fn share(ledger: &Ledger, cents: i64) -> i64 {",
    "    match ledger.total_cents() {",
    "        0 => 0,",
    "        total => cents * 100 / total,",
]

LEDGER_RS = [
    "use std::collections::BTreeMap;",
    "",
    "/// One dated line of the ledger. Amounts are whole cents.",
    "#[derive(Debug, Clone, PartialEq, Eq)]",
    "pub struct Entry {",
    "    pub date: String,",
    "    pub account: String,",
    "    pub cents: i64,",
    "}",
    "",
    "#[derive(Debug, Default)]",
    "pub struct Ledger {",
    "    entries: Vec<Entry>,",
    "}",
    "",
    "impl Ledger {",
    "    pub fn push(&mut self, entry: Entry) {",
    "        self.entries.push(entry);",
    "    }",
    "",
    "    pub fn entries(&self) -> &[Entry] {",
    "        &self.entries",
    "    }",
    "",
    "    pub fn is_empty(&self) -> bool {",
    "        self.entries.is_empty()",
    "    }",
    "",
    "    /// The sum of every entry, in cents.",
]


def paint_code_buffer(
    g: Grid,
    lines: list[str],
    start_line: int = 1,
    cur_line: int = 12,
    cur_col_offset: int = 8,
    rows_count: int = 29,
    git_signs: dict[int, str] | None = None,
    diag_line: tuple[int, str, str] | None = None,
    indent_guides: bool = True,
    scrollbar_pos: tuple[int, int] = (2, 7),
    overview_marks: dict[int, str] | None = None,
    search_needle: str | None = None,
    active_match_line: int | None = None,
):
    t = g.t
    git_signs = git_signs or {}
    for row in range(rows_count):
        lineno = start_line + row
        is_cur = lineno == cur_line
        bg = t["cursorline"] if is_cur else t["base"]
        if is_cur:
            g.fill(0, row, g.cols, 1, bg)
        if row < len(lines):
            # Gutter: col 0 = git sign bar, cols 1..5 = right-aligned line number, cols 5..7 = gap
            if lineno in git_signs:
                kind = git_signs[lineno]
                scol = t["diff_add"] if kind == "add" else t["diff_change"] if kind == "chg" else t["diff_del"]
                g.left_bar(0, row, color=scol, width_frac=0.35)
            num_str = f"{lineno:>4}"
            if is_cur:
                g.put(1, row, num_str, fg=t["on_accent"], bg=t["accent"], bold=True)
            else:
                g.put(1, row, num_str, fg=t["muted"], bg=bg)
            code = lines[row]
            if indent_guides:
                # Subtle 4-space indent guides
                leading = len(code) - len(code.lstrip(" "))
                for lvl in range(4, leading, 4):
                    g.put(7 + lvl - 4, row, "│", fg=t["guide"], bg=bg)
            hl = None
            if search_needle and search_needle in code:
                if lineno == active_match_line:
                    hl = (search_needle, t["on_accent"], t["accent"], True)
                else:
                    hl = (search_needle, t["text"], t["pair"], True)
            end_x = paint_rust(g, 7, row, code, bg=bg, max_x=g.cols - 2, highlight_substr=hl)
            if diag_line and lineno == diag_line[0]:
                _, severity, msg = diag_line
                dcol = t["warning"] if severity == "warn" else t["error"]
                glyph = "▲" if severity == "warn" else "●"
                if end_x + 3 + len(msg) < g.cols - 2:
                    g.put(end_x + 3, row, f"{glyph} {msg}", fg=dcol, bg=bg, italic=True)
            if is_cur and active_match_line is None:
                cpos = 7 + cur_col_offset
                ch = code[cur_col_offset] if cur_col_offset < len(code) else " "
                g.block_cursor(cpos, row, ch)
        else:
            g.put(1, row, "   ~", fg=t["faint"], bg=t["base"])

    # Right half-cell scrollbar thumb + optional overview marks
    sb_start, sb_len = scrollbar_pos
    g.right_thumb(g.cols - 1, sb_start, sb_len)
    if overview_marks:
        for r, mcol in overview_marks.items():
            g.right_thumb(g.cols - 1, r, 1, color=mcol)


# ─────────────────────────────────────────────────────────────────────────────
# 1. CODE VIEW & PALETTES (5 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def gen_code_palettes():
    for key, fname in [
        ("copper", "code-copper.svg"),
        ("copper-light", "code-copper-light.svg"),
        ("alder", "code-alder.svg"),
        ("carbide", "code-carbide.svg"),
    ]:
        g = Grid(100, 30, key, f"Code view — {THEMES[key]['name']}")
        paint_code_buffer(
            g,
            REPORT_RS,
            cur_line=12,
            cur_col_offset=8,
            git_signs={11: "chg", 12: "add", 13: "add", 26: "chg"},
            diag_line=(12, "warn", "format! allocation can write directly via write!"),
            scrollbar_pos=(1, 8),
            overview_marks={11: g.t["warning"], 25: g.t["diff_change"]},
        )
        paint_modeline(
            g, 29,
            chip_label="NORMAL", tone="normal",
            dir_part="src/", name="report.rs",
            scope=["render"],
            warnings=1,
            branch="main*", pos="12:9",
        )
        g.save(fname)

    # In-buffer search (/entries)
    g = Grid(100, 30, "copper", "Search in buffer — Copper v2")
    paint_code_buffer(
        g,
        LEDGER_RS,
        cur_line=18,
        cur_col_offset=13,
        git_signs={17: "add", 18: "add"},
        scrollbar_pos=(0, 9),
        overview_marks={12: g.t["accent"], 17: g.t["accent"], 21: g.t["accent"], 25: g.t["accent"]},
        search_needle="entries",
        active_match_line=18,
    )
    paint_modeline(
        g, 29,
        chip_label="NORMAL", tone="normal",
        dir_part="src/", name="ledger.rs",
        scope=["impl Ledger", "push"],
        search="2/7",
        branch="main*", pos="18:14",
    )
    g.save("code-search.svg")


# ─────────────────────────────────────────────────────────────────────────────
# 2. FIND FILE & BUFFERS — HERO UPGRADE (5 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def paint_picker_header_v2(
    g: Grid,
    active_scope: str,       # "files" or "open"
    query: str,
    count_right: str,
    filter_hint: str = "ext:  in:  !exclude",
    query_tokens: list[tuple[str, str]] | None = None,
):
    """Unified 2-row v2 header: row 0 = scope tabs + count on surface; row 1 = raised prompt well."""
    t = g.t
    # Row 0: scope bar (replaces wasted title + rule)
    g.fill(0, 0, g.cols, 1, t["surface"])
    col = 2
    for label, key in [("files", "files"), ("open", "open")]:
        active = (key == active_scope)
        if active:
            col = g.put(col, 0, label, fg=t["text"], bg=t["surface"], bold=True, underline=True)
        else:
            col = g.put(col, 0, label, fg=t["muted"], bg=t["surface"])
        col += 2
    g.put_right(0, count_right, margin=2, fg=t["muted"], bg=t["surface"])

    # Row 1: tonal-plane raised prompt well (no wasted hairline needed!)
    g.fill(0, 1, g.cols, 1, t["raised"])
    g.put(2, 1, "❯", fg=t["accent"], bg=t["raised"], bold=True)
    cx = 4
    if query_tokens:
        for tok, ink in query_tokens:
            cx = g.put(cx, 1, tok, fg=ink, bg=t["raised"], bold=(ink != t["text"]))
    elif query:
        cx = g.put(cx, 1, query, fg=t["text"], bg=t["raised"])
    g.beam_cursor(cx, 1)
    if filter_hint and cx + len(filter_hint) + 4 < g.cols:
        g.put_right(1, filter_hint, margin=2, fg=t["muted"], bg=t["raised"], italic=True)


def paint_preview_pane(g: Grid, start_y: int, end_y: int, header_path: str, line_badge: str, right_meta: str, lines: list[tuple[int, str]], focus_line: int | None = None, mark_focus_bar: bool = False):
    t = g.t
    g.fill(0, start_y, g.cols, end_y - start_y, t["surface"])
    # Rule with workspace-relative path + right metadata
    g.hrule(0, start_y, g.cols, fg=t["guide"], bg=t["surface"])
    d, f = (header_path.rsplit("/", 1)[0] + "/", header_path.rsplit("/", 1)[1]) if "/" in header_path else ("", header_path)
    col = 2
    col = g.put(col, start_y, " ", fg=t["muted"], bg=t["surface"])
    if d:
        col = g.put(col, start_y, d, fg=t["muted"], bg=t["surface"])
    col = g.put(col, start_y, f, fg=t["text"], bg=t["surface"], bold=True)
    if line_badge:
        col = g.put(col, start_y, line_badge, fg=t["secondary"], bg=t["surface"])
    g.put(col, start_y, " ", fg=t["muted"], bg=t["surface"])
    if right_meta:
        meta_s = f" {right_meta} "
        g.put(g.cols - 3 - len(meta_s), start_y, meta_s, fg=t["muted"], bg=t["surface"])

    for idx, (lno, code) in enumerate(lines):
        y = start_y + 1 + idx
        if y >= end_y:
            break
        focused = (focus_line is not None and lno == focus_line)
        rbg = t["raised"] if focused else t["surface"]
        if focused:
            g.fill(0, y, g.cols, 1, rbg)
            if mark_focus_bar:
                g.left_bar(0, y)
        g.put(2, y, f"{lno:>4}", fg=t["text"] if focused else t["muted"], bg=rbg, bold=focused)
        paint_rust(g, 8, y, code, bg=rbg, max_x=g.cols - 2)


def gen_find_and_buffers():
    # 1. find-empty.svg (Space f)
    g = Grid(100, 30, "copper", "Find file (empty) — v2")
    t = g.t
    g.fill(0, 0, 100, 29, t["surface"])
    paint_picker_header_v2(g, "files", "", "1,139 files · 5 open", filter_hint="ext:rs  in:view  !test")

    rows = [
        ("statusline.rs", "crates/strop-view/src/", ":95", "M", "open · last", False),
        ("status.rs", "crates/strop-git/src/", ":60", "M", "open", False),
        ("search.md", "docs/", ":30", "", "open ●", True),
        ("[Shell Output]", "cargo test · exit 0", ":1", "", "open", False),
        ("[scratch]", "unsaved buffer", ":1", "", "open ●", True),
        ("README.md", "", "", "", "", False),
        ("AGENTS.md", "", "", "", "", False),
        ("Cargo.toml", "", "", "M", "", False),
        ("buffer.rs", "crates/strop-core/src/", "", "", "", False),
        ("clock.rs", "crates/strop-core/src/", "", "", "", False),
        ("copper.rs", "crates/strop-core/src/theme/", "", "M", "", False),
        ("picker/mod.rs", "crates/strop-view/src/", "", "", "", False),
    ]
    folder_col = 19  # Tight adaptive folder column (no 21-cell desert!)
    for i, (name, folder, lno, gitm, badge, is_dirty) in enumerate(rows):
        y = 2 + i
        active = (i == 0)
        rbg = t["raised"] if active else t["surface"]
        if active:
            g.fill(0, y, 99, 1, rbg)
            g.left_bar(0, y)
        g.put(2, y, name, fg=t["text"], bg=rbg, bold=active or name.startswith("["))
        if folder:
            fcol = max(folder_col, 2 + len(name) + 2)
            g.put(fcol, y, folder, fg=t["secondary"] if active else t["muted"], bg=rbg)
        if lno:
            g.put(74, y, f"{lno:>4}", fg=t["secondary"] if active else t["muted"], bg=rbg)
        if gitm:
            gcol = t["diff_change"] if gitm == "M" else t["diff_add"]
            g.put(80, y, gitm, fg=gcol, bg=rbg, bold=True)
        if badge:
            if badge.endswith("●"):
                base_b = badge[:-2]
                bx = 97 - len(badge)
                g.put(bx, y, base_b + " ", fg=t["secondary"] if active else t["muted"], bg=rbg)
                g.put(96, y, "●", fg=t["warning"], bg=rbg)
            else:
                g.put(97 - len(badge), y, badge, fg=t["secondary"] if active else t["muted"], bg=rbg)
    g.right_thumb(99, 2, 2)

    preview_lines = [
        (89, "    fn deref(&self) -> &StatusLine {"),
        (90, "        self.status"),
        (91, "    }"),
        (92, "}"),
        (93, ""),
        (94, "impl<'s> Modeline<'s> {"),
        (95, "    fn gather(status: &'s StatusLine, t: &Tokens) -> Self {"),
        (96, "        let (chip, chip_style) = chip::chip(&status.mode_chip, t);"),
        (97, "        Self {"),
        (98, "            status,"),
        (99, "            chip,"),
        (100, "            chip_style,"),
        (101, "        }"),
    ]
    paint_preview_pane(g, 14, 29, "crates/strop-view/src/statusline.rs", ":95", "Rust · 310 lines", preview_lines, focus_line=95)
    paint_keyrow(
        g, 29, "FILES", "insert",
        [("enter", "open"), ("alt-v", "vsplit"), ("alt-s", "split"), ("ctrl-x", "close"), ("tab", "open only"), ("esc", "close")],
    )
    g.save("find-empty.svg")

    # 2. find-query.svg (typing "status" — adaptive folder col + bold+underlined matches)
    g = Grid(100, 30, "copper", "Find file (query: status) — v2")
    t = g.t
    g.fill(0, 0, 100, 29, t["surface"])
    paint_picker_header_v2(g, "files", "status", "113 of 2,178", filter_hint="^space filter")

    qrows = [
        ("status.rs", "crates/strop-git/src/", "M", "open", (0, 6)),
        ("status.rs", "crates/strop-git-io/src/", "", "", (0, 6)),
        ("status.rs", "crates/strop-view/src/diff/", "", "", (0, 6)),
        ("status.rs", "crates/strop-paint/src/rows/", "", "", (0, 6)),
        ("status.rs", "crates/strop-engine/src/editor/lsp/", "", "", (0, 6)),
        ("status.rs", "crates/strop/src/bin/strop-dev/bench/", "", "", (0, 6)),
        ("status.rs", "crates/strop-engine/src/editor/picker/", "", "", (0, 6)),
        ("status.rs", "crates/strop-engine/src/editor/paint_view/", "", "", (0, 6)),
        ("status.rs", "crates/strop-engine/src/editor/git_work/tests/", "", "", (0, 6)),
        ("statusline.rs", "crates/strop-view/src/", "M", "open · last", (0, 6)),
        ("git-status-copper-80x24.golden", "crates/strop-view/src/golden/", "", "", (4, 10)),
        ("status_tests.rs", "crates/strop-git/src/", "", "", (0, 6)),
    ]
    # Adaptive folder column = 20 (capped so outlier .golden doesn't create a 21-cell desert!)
    fcol_base = 20
    for i, (name, folder, gitm, badge, (ms, me)) in enumerate(qrows):
        y = 2 + i
        active = (i == 0)
        rbg = t["raised"] if active else t["surface"]
        if active:
            g.fill(0, y, 99, 1, rbg)
            g.left_bar(0, y)
        # Render filename with crisp bold + underline match emphasis
        cx = 2
        if ms > 0:
            cx = g.put(cx, y, name[:ms], fg=t["secondary"], bg=rbg)
        cx = g.put(cx, y, name[ms:me], fg=t["text"], bg=rbg, bold=True, underline=True)
        cx = g.put(cx, y, name[me:], fg=t["secondary"] if not active else t["text"], bg=rbg)
        fcol = max(fcol_base, cx + 2)
        g.put(fcol, y, folder, fg=t["secondary"] if active else t["muted"], bg=rbg, max_x=80)
        if gitm:
            g.put(81, y, gitm, fg=t["diff_change"], bg=rbg, bold=True)
        if badge:
            g.put(97 - len(badge), y, badge, fg=t["secondary"] if active else t["muted"], bg=rbg)
    g.right_thumb(99, 2, 2)

    prev2 = [
        (7, "use std::collections::HashMap;"),
        (8, "use std::os::unix::ffi::OsStrExt;"),
        (9, "use std::path::PathBuf;"),
        (10, ""),
        (11, "use crate::diff::Hunk;"),
        (12, ""),
        (13, "/// Where a changed path sits, in the order the status buffer lists them."),
        (14, "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]"),
        (15, "pub enum Section {"),
        (16, "    Conflicts,"),
        (17, "    Staged,"),
        (18, "    Unstaged,"),
        (19, "    Untracked,"),
    ]
    paint_preview_pane(g, 14, 29, "crates/strop-git/src/status.rs", "", "Rust · 214 lines", prev2)
    paint_keyrow(
        g, 29, "FILES", "insert",
        [("enter", "open"), ("alt-v", "vsplit"), ("alt-s", "split"), ("^space", "filters"), ("tab", "open only"), ("esc", "close")],
    )
    g.save("find-query.svg")

    # 3. find-filtered.svg (with inline syntax-colored filter token `ext:rs` + moved selection)
    g = Grid(100, 30, "copper", "Find file (filtered: status ext:rs) — v2")
    t = g.t
    g.fill(0, 0, 100, 29, t["surface"])
    paint_picker_header_v2(
        g, "files", "", "34 of 2,178",
        filter_hint="2 active filters",
        query_tokens=[("status ", t["text"]), ("ext:", t["syn_kw"]), ("rs", t["syn_type"])],
    )
    for i, (name, folder, gitm, badge, (ms, me)) in enumerate(qrows[:10] + [qrows[11]]):
        y = 2 + i
        active = (i == 2)
        rbg = t["raised"] if active else t["surface"]
        if active:
            g.fill(0, y, 99, 1, rbg)
            g.left_bar(0, y)
        cx = 2
        if ms > 0:
            cx = g.put(cx, y, name[:ms], fg=t["secondary"], bg=rbg)
        cx = g.put(cx, y, name[ms:me], fg=t["text"], bg=rbg, bold=True, underline=True)
        cx = g.put(cx, y, name[me:], fg=t["secondary"] if not active else t["text"], bg=rbg)
        fcol = max(fcol_base, cx + 2)
        g.put(fcol, y, folder, fg=t["secondary"] if active else t["muted"], bg=rbg, max_x=80)
        if gitm:
            g.put(81, y, gitm, fg=t["diff_change"], bg=rbg, bold=True)
        if badge:
            g.put(97 - len(badge), y, badge, fg=t["secondary"] if active else t["muted"], bg=rbg)
    g.right_thumb(99, 3, 2)
    prev3 = [
        (1, "//! Git status buffer rows: staged, unstaged, untracked and merge conflicts."),
        (2, "use ratatui::style::{Modifier, Style};"),
        (3, "use ratatui::text::{Line, Span};"),
        (4, ""),
        (5, "use crate::style::Tokens;"),
        (6, ""),
        (7, "pub fn render_section_header(title: &str, count: usize, t: &Tokens) -> Line<'static> {"),
        (8, "    let rule = Style::default().fg(t.guide);"),
        (9, "    Line::from(vec!["),
        (10, '        Span::styled("─ ", rule),'),
        (11, "        Span::styled(title.to_owned(), Style::default().fg(t.text).add_modifier(Modifier::BOLD)),"),
        (12, "    ])"),
        (13, "}"),
    ]
    paint_preview_pane(g, 14, 29, "crates/strop-view/src/diff/status.rs", "", "Rust · 168 lines", prev3)
    paint_keyrow(
        g, 29, "FILES", "insert",
        [("enter", "open"), ("alt-v", "vsplit"), ("alt-s", "split"), ("^space", "filters"), ("tab", "open only"), ("esc", "close")],
    )
    g.save("find-filtered.svg")

    # 4. buffers-list.svg (Space b — unified scope switched to `open`, real [Shell Output])
    g = Grid(100, 30, "copper", "Open buffers (Space b) — v2")
    t = g.t
    g.fill(0, 0, 100, 29, t["surface"])
    paint_picker_header_v2(g, "open", "", "7 open · 2 modified", filter_hint="tab all files")
    brows = [
        ("statusline.rs", "crates/strop-view/src/", ":95", "last", False),
        ("status.rs", "crates/strop-git/src/", ":60", "", False),
        ("search.md", "docs/", ":30", "●", True),
        ("[scratch]", "not saved anywhere yet", ":1", "●", True),
        ("[Shell Output]", "cargo test --quiet · exit 0", ":14", "shell", False),
        ("README.md", "", ":1", "", False),
        ("open.rs", "crates/strop-engine/src/editor/picker/", ":40", "here", False),
    ]
    for i, (name, folder, lno, badge, dirty) in enumerate(brows):
        y = 2 + i
        active = (i == 0)
        rbg = t["raised"] if active else t["surface"]
        if active:
            g.fill(0, y, 99, 1, rbg)
            g.left_bar(0, y)
        g.put(2, y, name, fg=t["text"], bg=rbg, bold=active or name.startswith("["))
        if folder:
            g.put(19, y, folder, fg=t["secondary"] if active else t["muted"], bg=rbg)
        g.put(74, y, f"{lno:>4}", fg=t["secondary"] if active else t["muted"], bg=rbg)
        if badge:
            bfg = t["warning"] if dirty else t["mode_shell"] if badge == "shell" else (t["secondary"] if active else t["muted"])
            g.put(97 - len(badge), y, badge, fg=bfg, bg=rbg, bold=dirty)

    paint_preview_pane(g, 11, 29, "crates/strop-view/src/statusline.rs", ":95", "Rust · 310 lines", preview_lines, focus_line=95)
    paint_keyrow(
        g, 29, "BUFFERS", "insert",
        [("enter", "open"), ("alt-v", "vsplit"), ("alt-s", "split"), ("ctrl-x", "close buf"), ("tab", "all files"), ("esc", "close")],
    )
    g.save("buffers-list.svg")

    # 5. buffers-narrow.svg (80×24 narrow layout)
    g = Grid(80, 24, "copper", "Open buffers at 80×24 — v2")
    t = g.t
    g.fill(0, 0, 80, 23, t["surface"])
    paint_picker_header_v2(g, "open", "", "7 open · 2 ●", filter_hint="")
    for i, (name, folder, lno, badge, dirty) in enumerate(brows):
        y = 2 + i
        active = (i == 0)
        rbg = t["raised"] if active else t["surface"]
        if active:
            g.fill(0, y, 79, 1, rbg)
            g.left_bar(0, y)
        g.put(2, y, name, fg=t["text"], bg=rbg, bold=active or name.startswith("["))
        if folder:
            g.put(18, y, folder[:40], fg=t["secondary"] if active else t["muted"], bg=rbg)
        g.put(63, y, f"{lno:>4}", fg=t["secondary"] if active else t["muted"], bg=rbg)
        if badge:
            bfg = t["warning"] if dirty else t["mode_shell"] if badge == "shell" else (t["secondary"] if active else t["muted"])
            g.put(78 - len(badge), y, badge, fg=bfg, bg=rbg, bold=dirty)
    paint_preview_pane(g, 11, 23, "crates/strop-view/src/statusline.rs", ":95", "Rust", preview_lines[:10], focus_line=95)
    paint_keyrow(
        g, 23, "BUFFERS", "insert",
        [("enter", "open"), ("alt-v", "vsplit"), ("ctrl-x", "close"), ("tab", "files"), ("esc", "close")],
    )
    g.save("buffers-narrow.svg")


# ─────────────────────────────────────────────────────────────────────────────
# 3. PROJECT SEARCH & REPLACE (3 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def gen_search_replace():
    # 1. search-replace-find.svg
    g = Grid(100, 30, "copper", "Project search & replace (Find ready) — v2")
    t = g.t
    g.fill(0, 0, 100, 29, t["surface"])
    # Row 0: title + live counts
    g.put(2, 0, "replace", fg=t["text"], bg=t["surface"], bold=True)
    g.put_right(0, "7 hits · 5 files", margin=2, fg=t["muted"], bg=t["surface"])
    # Row 1-2: raised 2-row input well with toggle chips (Aa .* \b)
    g.fill(0, 1, 100, 2, t["raised"])
    g.put(2, 1, "  Find ", fg=t["muted"], bg=t["raised"])
    g.put(10, 1, "total_cents", fg=t["text"], bg=t["raised"])
    # Toggle chips on right of Find row
    g.put(86, 1, "Aa", fg=t["text"], bg=t["pair"], bold=True)
    g.put(90, 1, ".*", fg=t["muted"], bg=t["raised"])
    g.put(94, 1, r"\b", fg=t["text"], bg=t["pair"], bold=True)

    g.put(2, 2, "❯", fg=t["accent"], bg=t["raised"], bold=True)
    g.put(4, 2, "With ", fg=t["secondary"], bg=t["raised"], bold=True)
    g.beam_cursor(10, 2)
    g.put(12, 2, "type replacement — Enter on empty reviews deletion", fg=t["muted"], bg=t["raised"], italic=True)

    # Results list
    items = [
        ("head", "src/ledger.rs", "1"),
        ("hit", 30, "    pub fn ", "total_cents", "(&self) -> i64 {", True, False),
        ("head", "src/main.rs", "1"),
        ("hit", 22, '    println!("total {}", report::money(ledger.', "total_cents", "()));", False, False),
        ("head", "src/report.rs", "2"),
        ("hit", 24, "/// A share of the ledger's ", "total_cents", ", in whole percent.", False, False),
        ("hit", 26, "    match ledger.", "total_cents", "() {", False, False),
        ("head", "tests/report.rs", "2"),
        ("hit", 12, "fn ", "total_cents", "_sums_every_entry() {", False, False),
        ("hit", 13, "    assert_eq!(sample().", "total_cents", "(), 303900);", False, False),
        ("head", "README.md", "1"),
        ("hit", 8, "Amounts are kept as whole cents; `", "total_cents", "` never goes through a float.", False, False),
    ]
    for i, item in enumerate(items):
        y = 3 + i
        if item[0] == "head":
            _, path, cnt = item
            d, f = (path.rsplit("/", 1)[0] + "/", path.rsplit("/", 1)[1]) if "/" in path else ("", path)
            col = 2
            if d:
                col = g.put(col, y, d, fg=t["muted"], bg=t["surface"])
            g.put(col, y, f, fg=t["text"], bg=t["surface"], bold=True)
            g.put_right(y, cnt, margin=2, fg=t["muted"], bg=t["surface"])
        else:
            _, lno, pre, hit, suf, active, _ = item
            rbg = t["raised"] if active else t["surface"]
            if active:
                g.fill(0, y, 99, 1, rbg)
                g.left_bar(0, y)
            g.put(2, y, f"{lno:>4}", fg=t["secondary"], bg=rbg)
            cx = g.put(8, y, pre, fg=t["text"], bg=rbg)
            cx = g.put(cx, y, hit, fg=t["text"], bg=t["pair"], bold=True)
            g.put(cx, y, suf, fg=t["text"], bg=rbg, max_x=98)

    prev = [
        (26, "        self.entries.is_empty()"),
        (27, "    }"),
        (28, ""),
        (29, "    /// The sum of every entry, in cents."),
        (30, "    pub fn total_cents(&self) -> i64 {"),
        (31, "        self.entries.iter().map(|entry| entry.cents).sum()"),
        (32, "    }"),
        (33, ""),
        (34, "    /// The sum per account, in account order."),
        (35, "    pub fn by_account(&self) -> BTreeMap<&str, i64> {"),
        (36, "        let mut totals = BTreeMap::new();"),
        (37, "        for entry in &self.entries {"),
    ]
    paint_preview_pane(g, 16, 29, "src/ledger.rs", ":30", "hit 1 of 7", prev, focus_line=30, mark_focus_bar=True)
    paint_keyrow(
        g, 29, "SEARCH", "insert",
        [("enter", "review 7"), ("tab", "field"), ("^x", "skip hit"), ("^d", "skip file"), ("alt-w", "word"), ("esc", "close")],
    )
    g.save("search-replace-find.svg")

    # 2. search-replace-live.svg (with sum_cents typed, 1 hit skipped with gutter ×, AND live diff in preview!)
    g = Grid(100, 30, "copper", "Project search & replace (live diff preview) — v2")
    t = g.t
    g.fill(0, 0, 100, 29, t["surface"])
    g.put(2, 0, "replace", fg=t["text"], bg=t["surface"], bold=True)
    g.put_right(0, "6 of 7 hits · 5 files · 1 skipped", margin=2, fg=t["muted"], bg=t["surface"])
    g.fill(0, 1, 100, 2, t["raised"])
    g.put(2, 1, "  Find ", fg=t["muted"], bg=t["raised"])
    g.put(10, 1, "total_cents", fg=t["text"], bg=t["raised"])
    g.put(86, 1, "Aa", fg=t["text"], bg=t["pair"], bold=True)
    g.put(90, 1, ".*", fg=t["muted"], bg=t["raised"])
    g.put(94, 1, r"\b", fg=t["text"], bg=t["pair"], bold=True)

    g.put(2, 2, "❯", fg=t["accent"], bg=t["raised"], bold=True)
    g.put(4, 2, "With ", fg=t["secondary"], bg=t["raised"], bold=True)
    cx = g.put(10, 2, "sum_cents", fg=t["text"], bg=t["raised"])
    g.beam_cursor(cx, 2)

    live_items = [
        ("head", "src/ledger.rs", "1"),
        ("hit", 30, "    pub fn ", "total_cents", "sum_cents", "(&self) -> i64 {", False, False),
        ("head", "src/main.rs", "1"),
        ("hit", 22, '    println!("total {}", report::money(ledger.', "total_cents", "sum_cents", "()));", False, False),
        ("head", "src/report.rs", "1/2"),
        ("hit", 24, "/// A share of the ledger's ", "total_cents", "sum_cents", ", in whole percent.", False, True),
        ("hit", 26, "    match ledger.", "total_cents", "sum_cents", "() {", True, False),
        ("head", "tests/report.rs", "2"),
        ("hit", 12, "fn ", "total_cents", "sum_cents", "_sums_every_entry() {", False, False),
        ("hit", 13, "    assert_eq!(sample().", "total_cents", "sum_cents", "(), 303900);", False, False),
        ("head", "README.md", "1"),
        ("hit", 8, "Amounts are kept as whole cents; `", "total_cents", "sum_cents", "` never goes through a float.", False, False),
    ]
    for i, item in enumerate(live_items):
        y = 3 + i
        if item[0] == "head":
            _, path, cnt = item
            d, f = (path.rsplit("/", 1)[0] + "/", path.rsplit("/", 1)[1]) if "/" in path else ("", path)
            col = 2
            if d:
                col = g.put(col, y, d, fg=t["muted"], bg=t["surface"])
            g.put(col, y, f, fg=t["text"], bg=t["surface"], bold=True)
            g.put_right(y, cnt, margin=2, fg=t["muted"], bg=t["surface"])
        else:
            _, lno, pre, old, new, suf, active, skipped = item
            rbg = t["raised"] if active else t["surface"]
            if active:
                g.fill(0, y, 99, 1, rbg)
                g.left_bar(0, y)
            if skipped:
                # v2 upgrade: crisp left gutter × for instant vertical scanning!
                g.put(1, y, "×", fg=t["muted"], bg=rbg, bold=True)
                g.put(3, y, f"{lno:>3}", fg=t["faint"], bg=rbg)
                g.put(8, y, pre + old + suf, fg=t["muted"], bg=rbg, strike=True, max_x=88)
                g.put_right(y, "skipped", margin=2, fg=t["muted"], bg=rbg, italic=True)
            else:
                g.put(2, y, f"{lno:>4}", fg=t["secondary"], bg=rbg)
                cx = g.put(8, y, pre, fg=t["text"], bg=rbg)
                cx = g.put(cx, y, old, fg=t["diff_del"], bg=t["diff_del_bg"])
                cx = g.put(cx, y, "→", fg=t["muted"], bg=rbg)
                cx = g.put(cx, y, new, fg=t["diff_add"], bg=t["diff_add_strong"], bold=True)
                g.put(cx, y, suf, fg=t["text"], bg=rbg, max_x=98)

    # Preview pane with LIVE diff on line 26!
    g.fill(0, 16, 100, 13, t["surface"])
    g.hrule(0, 16, 100, fg=t["guide"], bg=t["surface"])
    g.put(2, 16, " ", bg=t["surface"])
    g.put(3, 16, "src/", fg=t["muted"], bg=t["surface"])
    g.put(7, 16, "report.rs", fg=t["text"], bg=t["surface"], bold=True)
    g.put(16, 16, ":26 ", fg=t["secondary"], bg=t["surface"])
    g.put(80, 16, " live diff preview ", fg=t["muted"], bg=t["surface"])

    p_ctx = [
        (22, "}", "ctx"),
        (23, "", "ctx"),
        (24, "/// A share of the ledger's total_cents, in whole percent.   (skipped)", "skip"),
        (25, "pub fn share(ledger: &Ledger, cents: i64) -> i64 {", "ctx"),
        (26, "    match ledger.total_cents() {", "del"),
        (26, "    match ledger.sum_cents() {", "add"),
        (27, "        0 => 0,", "ctx"),
        (28, "        total => cents * 100 / total,", "ctx"),
        (29, "    }", "ctx"),
        (30, "}", "ctx"),
    ]
    for idx, (lno, code, kind) in enumerate(p_ctx):
        y = 17 + idx
        if kind == "del":
            g.fill(0, y, 100, 1, t["diff_del_bg"])
            g.put(2, y, f"{lno:>4}", fg=t["muted"], bg=t["diff_del_bg"])
            g.put(7, y, "-", fg=t["diff_del"], bg=t["diff_del_bg"], bold=True)
            cx = g.put(9, y, "    match ledger.", fg=t["text"], bg=t["diff_del_bg"])
            cx = g.put(cx, y, "total_cents", fg=t["text"], bg=t["diff_del_strong"], bold=True)
            g.put(cx, y, "() {", fg=t["text"], bg=t["diff_del_bg"])
        elif kind == "add":
            g.fill(0, y, 100, 1, t["diff_add_bg"])
            g.left_bar(0, y, color=t["accent"])
            g.put(2, y, f"{lno:>4}", fg=t["text"], bg=t["diff_add_bg"], bold=True)
            g.put(7, y, "+", fg=t["diff_add"], bg=t["diff_add_bg"], bold=True)
            cx = g.put(9, y, "    match ledger.", fg=t["text"], bg=t["diff_add_bg"])
            cx = g.put(cx, y, "sum_cents", fg=t["text"], bg=t["diff_add_strong"], bold=True)
            g.put(cx, y, "() {", fg=t["text"], bg=t["diff_add_bg"])
        elif kind == "skip":
            g.put(2, y, f"{lno:>4}", fg=t["faint"], bg=t["surface"])
            g.put(9, y, "/// A share of the ledger's total_cents, in whole percent.", fg=t["muted"], bg=t["surface"], italic=True)
            g.put(70, y, "skipped", fg=t["muted"], bg=t["surface"], italic=True)
        else:
            g.put(2, y, f"{lno:>4}", fg=t["muted"], bg=t["surface"])
            paint_rust(g, 9, y, code, bg=t["surface"])

    paint_keyrow(
        g, 29, "SEARCH", "insert",
        [("enter", "open excerpt (6)"), ("tab", "field"), ("^x", "skip hit"), ("^d", "skip file"), ("esc", "close")],
    )
    g.save("search-replace-live.svg")

    # 3. search-replace-done.svg (returned to file with crisp undo hint)
    g = Grid(100, 30, "copper", "Project replace applied — v2")
    t = g.t
    paint_code_buffer(
        g, LEDGER_RS, cur_line=18, cur_col_offset=13, rows_count=28,
        git_signs={17: "add", 18: "add"}, scrollbar_pos=(0, 9),
    )
    # Row 28: calm echo confirmation
    g.fill(0, 28, 100, 1, t["surface"])
    g.put(1, 28, "✓", fg=t["diff_add"], bg=t["surface"], bold=True)
    g.put(3, 28, "Replaced 6 hits across 5 files (1 skipped).", fg=t["text"], bg=t["surface"])
    g.put_right(28, "u undo all   Space g g inspect diff", margin=2, fg=t["muted"], bg=t["surface"])
    paint_modeline(
        g, 29, "NORMAL", "normal", "src/", "ledger.rs",
        scope=["impl Ledger", "push"], branch="main*", pos="18:14",
    )
    g.save("search-replace-done.svg")


# ─────────────────────────────────────────────────────────────────────────────
# 4. MODELINE & BOTTOM ROW (100, 80, 48 cols — 3 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def gen_modelines():
    # 100-col strip sheet (10 states, replacing obsolete TERMINAL with SHELL & EXCERPT!)
    g = Grid(100, 21, "copper", "Modeline & key rows at 100 cols — v2")
    t = g.t
    g.fill(0, 0, 100, 21, t["base"])
    # 0: Normal
    paint_modeline(g, 0, "NORMAL", "normal", "src/", "ledger.rs", scope=["impl Ledger", "push"], branch="main*", pos="18:14")
    # 2: After search
    paint_modeline(g, 2, "NORMAL", "normal", "src/", "ledger.rs", scope=["impl Ledger", "push"], search="2/7", branch="main*", pos="18:14")
    # 4: Pending key
    paint_modeline(g, 4, "PENDING", "pending", "src/", "ledger.rs", scope=["impl Ledger", "push"], pending="di", branch="main*", pos="18:14")
    # 6: Insert + diagnostics + dirty
    paint_modeline(g, 6, "INSERT", "insert", "src/", "ledger.rs", dirty=True, scope=["impl Ledger", "push"], errors=1, warnings=2, branch="main*", pos="18:27")
    # 8: Visual lines
    paint_modeline(g, 8, "V-LINE", "visual", "src/", "ledger.rs", scope=["impl Ledger", "push"], visual_lines="4 lines", branch="main*", pos="16:1")
    # 10: LSP failure + indent override
    paint_modeline(g, 10, "NORMAL", "normal", "src/", "ledger.rs", scope=["impl Ledger", "push"], lsp_fail=True, indent="2 spaces", branch="main*", pos="18:14")
    # 12: Remote SSH + recording
    paint_modeline(g, 12, "NORMAL", "normal", "src/", "ledger.rs", remote="ssh:prod", scope=["impl Ledger", "push"], rec="REC @q", branch="main*", pos="18:14")
    # 14: Shell output real buffer (REPLACES obsolete TERMINAL mode!)
    paint_keyrow(g, 14, "SHELL", "shell", [("gf", "jump"), ("R", "rerun"), ("q", "close"), ("^z", "shell")], left_label="cargo test · exit 0", right_note="main*  14:1", right_fg=t["accent"])
    # 16: Carbon 5 Unified Excerpt Buffer
    paint_keyrow(g, 16, "EXCERPT", "excerpt", [(":w", "apply 6"), ("x", "skip"), ("gf", "open"), ("u", "undo")], left_label="replace · 5 files", right_note="main*  30:12", right_fg=t["accent"])
    # 18: Picker key row
    paint_keyrow(g, 18, "FILES", "insert", [("enter", "open"), ("alt-v", "vsplit"), ("alt-s", "split"), ("ctrl-x", "close"), ("tab", "open"), ("esc", "close")])
    # 20: Command / Unix filter prompt
    g.fill(0, 20, 100, 1, t["surface"])
    paint_chip(g, 0, 20, "FILTER", "pending")
    g.put(12, 20, ":'<,'>!", fg=t["muted"], bg=t["surface"])
    cx = g.put(19, 20, "jq -S .", fg=t["text"], bg=t["surface"], bold=True)
    g.beam_cursor(cx, 20)
    g.put_right(20, "enter pipe 12 lines   esc cancel", margin=2, fg=t["muted"], bg=t["surface"])
    g.save("modeline-100.svg")

    # 80-col
    g = Grid(80, 5, "copper", "Modeline at 80 cols — v2")
    g.fill(0, 0, 80, 5, g.t["base"])
    paint_modeline(g, 0, "NORMAL", "normal", "src/", "ledger.rs", scope=["impl Ledger", "push"], branch="main*", pos="18:14")
    paint_modeline(g, 2, "PENDING", "pending", "src/", "ledger.rs", scope=["impl Ledger", "push"], pending="space g", branch="main*", pos="18:14")
    paint_keyrow(g, 4, "SHELL", "shell", [("gf", "jump"), ("R", "rerun"), ("q", "close")], left_label="cargo test · 0", right_note="14:1", right_fg=g.t["accent"])
    g.save("modeline-80.svg")

    # 48-col (v2 preserves `… › push` when dir & branch yield!)
    g = Grid(48, 5, "copper", "Modeline at 48 cols — v2")
    g.fill(0, 0, 48, 5, g.t["base"])
    paint_modeline(g, 0, "NORMAL", "normal", "", "ledger.rs", scope=["…", "push"], branch="", pos="18:14")
    paint_modeline(g, 2, "PENDING", "pending", "", "ledger.rs", scope=[], pending="di", branch="", pos="18:14")
    paint_modeline(g, 4, "INSERT", "insert", "", "ledger.rs", dirty=True, errors=1, branch="", pos="18:27")
    g.save("modeline-48.svg")


# ─────────────────────────────────────────────────────────────────────────────
# 5. COMPLETION, HOVER, HUNK PREVIEW & WHICH-KEY CARDS (6 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def gen_cards():
    # 1. completion-menu.svg
    g = Grid(100, 30, "copper", "Insert completion menu — v2")
    t = g.t
    lines = list(LEDGER_RS)
    lines[17] = "        self.entries.pu"
    paint_code_buffer(g, lines, cur_line=18, cur_col_offset=23, git_signs={17: "add", 18: "add"}, scrollbar_pos=(0, 9))
    g.beam_cursor(7 + 23, 17)

    # Borderless elevated card anchored under line 18 (rows 18..27, cols 26..90)
    cx0, cy0, cw, ch = 26, 18, 64, 10
    g.fill(cx0, cy0, cw, ch, t["surface"])
    g.hrule(cx0, cy0, cw, fg=t["guide"], bg=t["surface"])
    g.put(cx0 + 2, cy0, " completions ", fg=t["muted"], bg=t["surface"])
    g.put(cx0 + cw - 11, cy0, " rust-lsp ", fg=t["syn_type"], bg=t["surface"])

    cands = [
        ("push", "(&mut self, value: Entry)", "meth", True),
        ("push_within_capacity", "(&mut self, value: Entry) -> Result<…>", "meth", False),
        ("pub", "", "kw", False),
    ]
    for i, (name, sig, kind, sel) in enumerate(cands):
        y = cy0 + 1 + i
        rbg = t["raised"] if sel else t["surface"]
        if sel:
            g.fill(cx0, y, cw, 1, rbg)
            g.left_bar(cx0, y)
        nx = g.put(cx0 + 2, y, name[:2], fg=t["text"], bg=rbg, bold=True, underline=True)
        nx = g.put(nx, y, name[2:], fg=t["text"], bg=rbg, bold=sel)
        if sig:
            g.put(nx + 1, y, sig, fg=t["muted"], bg=rbg, max_x=cx0 + cw - 7)
        kfg = t["syn_type"] if kind == "meth" else t["syn_kw"]
        g.put(cx0 + cw - 1 - len(kind), y, kind, fg=kfg, bg=rbg)

    # Doc divider + documentation
    g.hrule(cx0, cy0 + 4, cw, fg=t["guide"], bg=t["surface"])
    g.put(cx0 + 2, cy0 + 5, "pub fn ", fg=t["syn_kw"], bg=t["surface"])
    g.put(cx0 + 9, cy0 + 5, "push", fg=t["text"], bg=t["surface"], bold=True)
    g.put(cx0 + 13, cy0 + 5, "(&mut self, value: Entry)", fg=t["secondary"], bg=t["surface"])
    g.put(cx0 + 2, cy0 + 6, "Appends an element to the back of a collection.", fg=t["secondary"], bg=t["surface"])
    g.put(cx0 + 2, cy0 + 7, "Panics if the new capacity exceeds isize::MAX bytes.", fg=t["muted"], bg=t["surface"])
    g.hrule(cx0, cy0 + 8, cw, fg=t["guide"], bg=t["surface"])
    g.put(cx0 + 2, cy0 + 9, "enter", fg=t["text"], bg=t["surface"], bold=True)
    g.put(cx0 + 8, cy0 + 9, "accept", fg=t["muted"], bg=t["surface"])
    g.put(cx0 + 17, cy0 + 9, "tab", fg=t["text"], bg=t["surface"], bold=True)
    g.put(cx0 + 21, cy0 + 9, "next", fg=t["muted"], bg=t["surface"])
    g.put(cx0 + 28, cy0 + 9, "esc", fg=t["text"], bg=t["surface"], bold=True)
    g.put(cx0 + 32, cy0 + 9, "dismiss", fg=t["muted"], bg=t["surface"])

    paint_modeline(g, 29, "INSERT", "insert", "src/", "ledger.rs", dirty=True, scope=["impl Ledger", "push"], branch="main*", pos="18:24")
    g.save("completion-menu.svg")

    # 2. completion-sig.svg (1-row signature help strip)
    g = Grid(100, 30, "copper", "Signature help strip — v2")
    t = g.t
    lines2 = list(LEDGER_RS)
    lines2[17] = "        self.entries.push("
    paint_code_buffer(g, lines2, cur_line=18, cur_col_offset=26, git_signs={17: "add", 18: "add"}, scrollbar_pos=(0, 9))
    g.beam_cursor(7 + 26, 17)
    sx, sy, sw = 26, 18, 44
    g.fill(sx, sy, sw, 1, t["surface"])
    g.left_bar(sx, sy, color=t["syn_type"], width_frac=0.35)
    c = g.put(sx + 2, sy, "push", fg=t["secondary"], bg=t["surface"])
    c = g.put(c, sy, "(&mut self, ", fg=t["muted"], bg=t["surface"])
    c = g.put(c, sy, "value: Entry", fg=t["text"], bg=t["raised"], bold=True, underline=True)
    g.put(c, sy, ")", fg=t["muted"], bg=t["surface"])
    paint_modeline(g, 29, "INSERT", "insert", "src/", "ledger.rs", dirty=True, scope=["impl Ledger", "push"], branch="main*", pos="18:27")
    g.save("completion-sig.svg")

    # 3. hover-card.svg (Space k — under-line hover + diagnostic bar)
    g = Grid(100, 30, "copper", "Hover & diagnostic card — v2")
    t = g.t
    paint_code_buffer(g, LEDGER_RS, cur_line=18, cur_col_offset=21, git_signs={17: "add", 18: "add"}, scrollbar_pos=(0, 9))
    hx, hy, hw, hh = 22, 18, 66, 10
    g.fill(hx, hy, hw, hh, t["surface"])
    g.hrule(hx, hy, hw, fg=t["guide"], bg=t["surface"])
    g.put(hx + 2, hy, " hover ", fg=t["muted"], bg=t["surface"])
    g.put(hx + 2, hy + 1, "pub fn ", fg=t["syn_kw"], bg=t["surface"])
    g.put(hx + 9, hy + 1, "push", fg=t["text"], bg=t["surface"], bold=True)
    g.put(hx + 13, hy + 1, "(&mut self, value: Entry)", fg=t["secondary"], bg=t["surface"])
    g.hrule(hx, hy + 2, hw, fg=t["guide"], bg=t["surface"])
    g.put(hx + 2, hy + 3, "Appends an element to the back of a collection.", fg=t["secondary"], bg=t["surface"])
    g.put(hx + 2, hy + 4, "Allocates if length equals capacity; amortized O(1).", fg=t["muted"], bg=t["surface"])
    g.hrule(hx, hy + 5, hw, fg=t["guide"], bg=t["surface"])
    # Diagnostic section with clean severity left bar
    g.left_bar(hx, hy + 6, color=t["warning"], width_frac=0.4)
    g.left_bar(hx, hy + 7, color=t["warning"], width_frac=0.4)
    g.put(hx + 2, hy + 6, "▲ warning", fg=t["warning"], bg=t["surface"], bold=True)
    g.put(hx + 13, hy + 6, "clippy::vec_init_then_push", fg=t["muted"], bg=t["surface"])
    g.put(hx + 2, hy + 7, "Consider pre-allocating with Vec::with_capacity if count is known.", fg=t["secondary"], bg=t["surface"], italic=True)
    g.hrule(hx, hy + 8, hw, fg=t["guide"], bg=t["surface"])
    g.put(hx + 2, hy + 9, "enter", fg=t["text"], bg=t["surface"], bold=True)
    g.put(hx + 8, hy + 9, "open page", fg=t["muted"], bg=t["surface"])
    g.put(hx + 20, hy + 9, "any key", fg=t["text"], bg=t["surface"], bold=True)
    g.put(hx + 28, hy + 9, "close", fg=t["muted"], bg=t["surface"])
    g.put(hx + hw - 12, hy + 9, "5 more rows", fg=t["muted"], bg=t["surface"])
    paint_modeline(g, 29, "NORMAL", "normal", "src/", "ledger.rs", scope=["impl Ledger", "push"], warnings=1, branch="main*", pos="18:22")
    g.save("hover-card.svg")

    # 4. hunk-card.svg (Space g p — under-line hunk preview with 1-key card actions!)
    g = Grid(100, 30, "copper", "Under-line Git hunk preview — v2")
    t = g.t
    paint_code_buffer(g, LEDGER_RS, start_line=14, cur_line=18, cur_col_offset=8, git_signs={18: "chg"}, scrollbar_pos=(4, 9))
    # Caret is on row 4 (line 18) -> card opens rows 5..12 aligned to code col 7
    kx, ky, kw, kh = 7, 5, 88, 8
    g.fill(kx, ky, kw, kh, t["surface"])
    g.hrule(kx, ky, kw, fg=t["guide"], bg=t["surface"])
    g.put(kx + 2, ky, " unstaged · hunk 1 of 3 ", fg=t["text"], bg=t["surface"], bold=True)
    g.put(kx + kw - 10, ky, " +1 -1 ", fg=t["diff_add"], bg=t["surface"], bold=True)
    g.put(kx + kw - 6, ky, "-1", fg=t["diff_del"], bg=t["surface"], bold=True)

    g.put(kx + 1, ky + 1, "     pub fn push(&mut self, entry: Entry) {", fg=t["muted"], bg=t["surface"])
    # Deletion row with word-level emphasis
    g.fill(kx, ky + 2, kw, 1, t["diff_del_bg"])
    g.put(kx + 1, ky + 2, "-", fg=t["diff_del"], bg=t["diff_del_bg"], bold=True)
    c = g.put(kx + 3, ky + 2, "        self.entries.push(", fg=t["text"], bg=t["diff_del_bg"])
    c = g.put(c, ky + 2, "entry", fg=t["text"], bg=t["diff_del_strong"], bold=True)
    g.put(c, ky + 2, ");", fg=t["text"], bg=t["diff_del_bg"])
    # Addition row with word-level emphasis
    g.fill(kx, ky + 3, kw, 1, t["diff_add_bg"])
    g.put(kx + 1, ky + 3, "+", fg=t["diff_add"], bg=t["diff_add_bg"], bold=True)
    c = g.put(kx + 3, ky + 3, "        self.entries.push(", fg=t["text"], bg=t["diff_add_bg"])
    c = g.put(c, ky + 3, "entry.normalized()", fg=t["text"], bg=t["diff_add_strong"], bold=True)
    g.put(c, ky + 3, ");", fg=t["text"], bg=t["diff_add_bg"])
    g.put(kx + 1, ky + 4, "     }", fg=t["muted"], bg=t["surface"])

    g.hrule(kx, ky + 6, kw, fg=t["guide"], bg=t["surface"])
    # v2 upgrade: direct 1-key card actions while card is open!
    col = kx + 2
    for k, desc in [("s", "stage"), ("X", "discard"), ("]c/[c", "next/prev"), ("enter", "full diff"), ("esc", "close")]:
        col = g.put(col, ky + 7, k, fg=t["text"], bg=t["surface"], bold=True)
        col = g.put(col + 1, ky + 7, desc, fg=t["muted"], bg=t["surface"]) + 3

    paint_modeline(g, 29, "NORMAL", "normal", "src/", "ledger.rs", scope=["impl Ledger", "push"], branch="main*", pos="18:9")
    g.save("hunk-card.svg")

    # 5. which-key-space.svg (Space card — removes dead `t terminal`, adds `! shell`, bold key / secondary label hierarchy)
    g = Grid(100, 30, "copper", "Which-key Space card — v2")
    t = g.t
    paint_code_buffer(g, LEDGER_RS, cur_line=18, cur_col_offset=8, rows_count=18, scrollbar_pos=(0, 6))
    y0 = 18
    g.fill(0, y0, 100, 11, t["surface"])
    g.hrule(0, y0, 100, fg=t["guide"], bg=t["surface"])
    g.put(2, y0, " space ", fg=t["text"], bg=t["surface"], bold=True)
    groups = [
        (2, "Find", [
            ("f", "file"), ("b", "open buffer"), ("/", "text in project"),
            ("R", "find and replace"), ("e", "this folder"), ("s", "symbol in file"),
            ("S", "symbol in project"), ("j", "jump list"),
        ]),
        (36, "Code", [
            ("a", "actions here"), ("k", "hover docs"), ("d", "diagnostics"),
            ("m", "selections …"), ("u", "undo tree"), ("=", "format buffer"),
            ("|", "filter via shell"),
        ]),
        (68, "Workspace", [
            ("g", "git …"), ("!", "shell command"), ("o", "remote host"),
            ("w", "window …"), ("?", "every key"),
        ]),
    ]
    for gx, heading, entries in groups:
        g.put(gx, y0 + 1, heading, fg=t["muted"], bg=t["surface"])
        for i, (k, desc) in enumerate(entries):
            g.put(gx, y0 + 2 + i, k, fg=t["text"], bg=t["surface"], bold=True)
            g.put(gx + 3, y0 + 2 + i, desc, fg=t["secondary"], bg=t["surface"])
    paint_modeline(g, 29, "PENDING", "pending", "src/", "ledger.rs", scope=["impl Ledger", "push"], pending="space", branch="main*", pos="18:9")
    g.save("which-key-space.svg")

    # 6. which-key-g.svg (g card — crisp 5-column key/label contrast)
    g = Grid(100, 30, "copper", "Which-key g card — v2")
    t = g.t
    paint_code_buffer(g, LEDGER_RS, cur_line=18, cur_col_offset=8, rows_count=17, scrollbar_pos=(0, 6))
    y0 = 17
    g.fill(0, y0, 100, 12, t["surface"])
    g.hrule(0, y0, 100, fg=t["guide"], bg=t["surface"])
    g.put(2, y0, " g ", fg=t["text"], bg=t["surface"], bold=True)
    ggroups = [
        (2, "Go to", [("d", "definition"), ("D", "declaration"), ("y", "type"), ("I", "implementers"), ("rr", "references"), ("f", "file:line"), ("g", "top of file"), (";", "older change"), (",", "newer change")]),
        (22, "Move", [("e", "word end back"), ("E", "WORD end back"), ("_", "last non-blank"), ("0", "line start"), ("^", "first non-blank"), ("$", "line end"), ("j", "screen line down"), ("k", "screen line up")]),
        (43, "Change", [("c", "comment"), ("J", "join as is"), ("u", "lowercase"), ("U", "uppercase"), ("~", "toggle case"), ("p", "put, go after"), ("P", "before, same"), ("&", "repeat last :s")]),
        (63, "Select", [("v", "last visual"), ("n", "next match"), ("N", "prev match"), ("b", "add next word"), ("B", "add every word"), ("i", "insert again")]),
        (82, "More", [("ra", "actions"), ("rn", "rename"), ("m<a>", "set mark"), ("*", "word, loose"), ("#", "back, loose"), ("t", "next tab"), ("T", "prior tab"), ("tab", "last tab")]),
    ]
    for gx, heading, entries in ggroups:
        g.put(gx, y0 + 1, heading, fg=t["muted"], bg=t["surface"])
        kw = 5 if gx == 82 else 3
        for i, (k, desc) in enumerate(entries):
            g.put(gx, y0 + 2 + i, k, fg=t["text"], bg=t["surface"], bold=True)
            g.put(gx + kw, y0 + 2 + i, desc, fg=t["secondary"], bg=t["surface"])
    paint_modeline(g, 29, "PENDING", "pending", "src/", "ledger.rs", scope=["impl Ledger", "push"], pending="g", branch="main*", pos="18:9")
    g.save("which-key-g.svg")


# ─────────────────────────────────────────────────────────────────────────────
# 6. WORKSPACE SURFACES (8 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def gen_workspace():
    # 1. welcome.svg
    g = Grid(100, 30, "copper", "Welcome screen — v2")
    t = g.t
    x0 = 24
    g.put(x0, 6, "strop", fg=t["text"], bold=True)
    g.put(x0 + 6, 6, "0.85", fg=t["muted"])
    g.put(x0 + 12, 6, "·", fg=t["faint"])
    g.put(x0 + 14, 6, "tally", fg=t["secondary"], bold=True)
    g.put(x0 + 20, 6, "(main*)", fg=t["muted"])
    g.put(x0, 7, "Vim's keys. Nothing to configure.", fg=t["secondary"])

    skeys = [
        ("space f", "find a file", ""),
        ("space /", "search the project", ""),
        ("space e", "browse this folder", ""),
        ("space g g", "git status", "2 changed, 1 new"),
        ("space ?", "every key", ""),
    ]
    for i, (k, desc, note) in enumerate(skeys):
        y = 10 + i
        g.put(x0, y, k, fg=t["text"], bold=True)
        g.put(x0 + 12, y, desc, fg=t["secondary"])
        if note:
            g.put(x0 + 34, y, note, fg=t["muted"])
    g.put(x0, 16, ":w", fg=t["text"], bold=True)
    g.put(x0 + 12, 16, "save", fg=t["secondary"])
    g.put(x0, 17, ":q", fg=t["text"], bold=True)
    g.put(x0 + 12, 17, "quit", fg=t["secondary"])
    g.put(x0, 18, "ctrl-z", fg=t["text"], bold=True)
    g.put(x0 + 12, 18, "suspend to shell", fg=t["muted"])

    g.put(x0, 21, "Last here", fg=t["muted"])
    g.put(x0, 22, "enter", fg=t["text"], bold=True)
    c = g.put(x0 + 12, 22, "src/", fg=t["muted"])
    c = g.put(c, 22, "ledger.rs", fg=t["text"])
    g.put(c, 22, ":18   and 3 more buffers", fg=t["muted"])
    paint_modeline(g, 29, "NORMAL", "normal", "", "[no file]", branch="main*", pos="1:1")
    g.save("welcome.svg")

    # 2. splits.svg (3 panes, crisp copper ▌ active bar, high-contrast ┬/┤ junctions, file-first modeline)
    g = Grid(100, 30, "copper", "Three split panes — v2")
    t = g.t
    # Left pane: cols 0..49, divider at col 50, right panes: cols 51..99 (top 0..14, bottom 15..28)
    # Left title (inactive)
    g.put(0, 0, "─ 1 ", fg=t["faint"])
    g.put(4, 0, "src/", fg=t["muted"])
    g.put(8, 0, "ledger.rs", fg=t["muted"], bold=True)
    g.put(17, 0, " " + "─" * 32, fg=t["faint"])
    # Divider col 50
    for r in range(29):
        ch = "┬" if r == 0 else "├" if r == 15 else "│"
        g.put(50, r, ch, fg=t["faint"])
    # Top-right title (inactive)
    g.put(51, 0, "─ 2 ", fg=t["faint"])
    g.put(55, 0, "src/", fg=t["muted"])
    g.put(59, 0, "report.rs", fg=t["muted"], bold=True)
    g.put(68, 0, " " + "─" * 31, fg=t["faint"])
    # Bottom-right title (ACTIVE!)
    g.left_bar(51, 15, color=t["accent"])
    g.put(53, 15, "3 ", fg=t["text"])
    g.put(55, 15, "src/", fg=t["secondary"])
    g.put(59, 15, "main.rs", fg=t["text"], bold=True)
    g.put(66, 15, " " + "─" * 33, fg=t["muted"])

    # Paint left pane (inactive, no cursor ghost!)
    for idx in range(28):
        y = 1 + idx
        if idx < len(LEDGER_RS):
            g.put(0, y, f"{idx+1:>4}", fg=t["faint"])
            paint_rust(g, 6, y, LEDGER_RS[idx], max_x=49)
    # Paint top-right pane (inactive)
    for idx in range(14):
        y = 1 + idx
        if idx < len(REPORT_RS):
            g.put(51, y, f"{idx+1:>4}", fg=t["faint"])
            paint_rust(g, 57, y, REPORT_RS[idx], max_x=99)
    # Paint bottom-right pane (active!)
    main_rs = [
        "use std::{env, fs, process};",
        "",
        "use tally::{parse, report};",
        "",
        "fn main() {",
        '    let path = env::args().nth(1).unwrap_or_else(|| {',
        '        eprintln!("usage: tally LEDGER");',
        "        process::exit(2);",
        "    });",
        "    let text = fs::read_to_string(&path).unwrap();",
        "    let ledger = parse::parse(&text);",
        '    print!("{}", report::render(&ledger));',
        "}",
    ]
    for idx, line in enumerate(main_rs):
        y = 16 + idx
        is_cur = (idx == 4)
        rbg = t["cursorline"] if is_cur else t["base"]
        if is_cur:
            g.fill(51, y, 49, 1, rbg)
            g.put(52, y, f"{idx+1:>3}", fg=t["on_accent"], bg=t["accent"], bold=True)
        else:
            g.put(51, y, f"{idx+1:>4}", fg=t["muted"])
        paint_rust(g, 57, y, line, bg=rbg, max_x=99)
        if is_cur:
            g.block_cursor(57 + 3, y, "m")
    paint_modeline(g, 29, "NORMAL", "normal", "src/", "main.rs", scope=["main"], branch="main*", pos="5:4")
    g.save("splits.svg")

    # 3. git-status-merge.svg (Merge conflict status + refusal)
    g = Grid(100, 30, "copper", "Git status during merge — v2")
    t = g.t
    g.put(2, 1, "Head:", fg=t["muted"])
    g.put(9, 1, "main", fg=t["text"], bold=True)
    g.put(2, 2, "Merging ", fg=t["warning"], bold=True)
    g.put(10, 2, "voided", fg=t["text"], bold=True)
    g.put(16, 2, " into main · 1 file to resolve", fg=t["secondary"])

    g.put(2, 4, "─ ", fg=t["guide"])
    g.put(4, 4, "Conflicts", fg=t["error"], bold=True)
    g.put(14, 4, "─" * 80, fg=t["guide"])
    g.put(95, 4, " 1 ", fg=t["error"], bold=True)

    g.fill(0, 5, 100, 1, t["raised"])
    g.left_bar(0, 5)
    g.put(2, 5, "U", fg=t["error"], bg=t["raised"], bold=True)
    g.put(5, 5, "src/", fg=t["secondary"], bg=t["raised"])
    g.put(9, 5, "ledger.rs", fg=t["text"], bg=t["raised"], bold=True)
    g.put_right(5, "1 conflict block", margin=2, fg=t["error"], bg=t["raised"])

    g.put(2, 7, "─ ", fg=t["guide"])
    g.put(4, 7, "Staged", fg=t["diff_add"], bold=True)
    g.put(11, 7, "─" * 83, fg=t["guide"])
    g.put(95, 7, " 1 ", fg=t["muted"])
    g.put(2, 8, "M", fg=t["diff_add"], bold=True)
    g.put(5, 8, "src/", fg=t["muted"])
    g.put(9, 8, "report.rs", fg=t["text"])
    g.put_right(8, "+4 -1", margin=2, fg=t["muted"])

    # Warning notice above keyrow
    g.fill(0, 28, 100, 1, t["surface"])
    g.put(1, 28, "▲ src/ledger.rs still has conflict markers — press enter to resolve, or s again to stage anyway", fg=t["warning"], bg=t["surface"])
    paint_keyrow(g, 29, "GIT", "normal", [("enter", "resolve"), ("s", "stage"), ("u", "unstage"), ("cc", "commit"), ("r", "refresh"), ("q", "close")], right_note="main (merging)")
    g.save("git-status-merge.svg")

    # 4. git-conflict.svg (In-buffer conflict resolution with side washes + Space a)
    g = Grid(100, 30, "copper", "Merge conflict resolution — v2")
    t = g.t
    clines = [
        (26, "        self.entries.is_empty()", "code"),
        (27, "    }", "code"),
        (28, "", "code"),
        (29, "    /// The sum of every entry, in cents.", "code"),
        (30, "    pub fn total_cents(&self) -> i64 {", "code"),
        (31, "<<<<<<< ours: main", "ours_head"),
        (32, "        self.entries.iter().map(|e| e.cents).sum()", "ours"),
        (33, "=======", "sep"),
        (34, "        self.entries.iter().filter(|e| !e.voided).map(|e| e.cents).sum()", "theirs"),
        (35, ">>>>>>> theirs: voided", "theirs_head"),
        (36, "    }", "code"),
        (37, "}", "code"),
    ]
    for i, (lno, txt, kind) in enumerate(clines):
        y = i
        if kind == "ours_head":
            g.fill(0, y, 100, 1, t["diff_add_strong"])
            g.put(1, y, f"{lno:>4}", fg=t["on_accent"], bg=t["accent"], bold=True)
            g.put(7, y, txt, fg=t["diff_add"], bg=t["diff_add_strong"], bold=True)
            g.put_right(y, "conflict 1 of 1", margin=2, fg=t["text"], bg=t["diff_add_strong"])
        elif kind == "ours":
            g.fill(0, y, 100, 1, t["diff_add_bg"])
            g.left_bar(0, y, color=t["diff_add"], width_frac=0.35)
            g.put(1, y, f"{lno:>4}", fg=t["muted"], bg=t["diff_add_bg"])
            paint_rust(g, 7, y, txt, bg=t["diff_add_bg"])
        elif kind == "sep":
            g.fill(0, y, 100, 1, t["surface"])
            g.put(1, y, f"{lno:>4}", fg=t["muted"], bg=t["surface"])
            g.put(7, y, "─" * 40, fg=t["faint"], bg=t["surface"])
        elif kind == "theirs":
            g.fill(0, y, 100, 1, t["pair"])
            g.left_bar(0, y, color=t["syn_kw"], width_frac=0.35)
            g.put(1, y, f"{lno:>4}", fg=t["muted"], bg=t["pair"])
            paint_rust(g, 7, y, txt, bg=t["pair"])
        elif kind == "theirs_head":
            g.fill(0, y, 100, 1, t["selection"])
            g.put(1, y, f"{lno:>4}", fg=t["muted"], bg=t["selection"])
            g.put(7, y, txt, fg=t["syn_kw"], bg=t["selection"], bold=True)
        else:
            g.put(1, y, f"{lno:>4}", fg=t["muted"])
            paint_rust(g, 7, y, txt)

    # Actions card docked at bottom (Space a)
    ay = 22
    g.fill(0, ay, 100, 7, t["surface"])
    g.hrule(0, ay, 100, fg=t["guide"], bg=t["surface"])
    g.put(2, ay, " actions · conflict 1 of 1 ", fg=t["text"], bg=t["surface"], bold=True)
    acts = [
        ("1", "Keep ours (main)", "self.entries.iter().map(|e| e.cents).sum()", True),
        ("2", "Keep theirs (voided)", "filter(|e| !e.voided).map(|e| e.cents).sum()", False),
        ("3", "Keep both", "ours followed by theirs", False),
    ]
    for i, (num, label, desc, sel) in enumerate(acts):
        y = ay + 2 + i
        rbg = t["raised"] if sel else t["surface"]
        if sel:
            g.fill(0, y, 100, 1, rbg)
            g.left_bar(0, y)
        g.put(2, y, num, fg=t["muted"], bg=rbg, bold=True)
        g.put(5, y, label, fg=t["text"], bg=rbg, bold=sel)
        g.put(30, y, desc, fg=t["muted"], bg=rbg)
    paint_keyrow(g, 29, "ACTIONS", "pending", [("enter", "apply"), ("1-3", "choose"), ("]c", "next conflict"), ("esc", "close")])
    g.save("git-conflict.svg")

    # 5. undo-tree.svg
    g = Grid(100, 30, "copper", "Undo tree browser — v2")
    t = g.t
    g.put(2, 0, "undo history", fg=t["text"], bold=True)
    g.put(16, 0, "src/", fg=t["muted"])
    g.put(20, 0, "ledger.rs", fg=t["text"])
    g.put_right(0, "5 changes · 1 branch", margin=2, fg=t["muted"])
    g.hrule(0, 1, 100, fg=t["guide"])

    urows = [
        ("◆", "#5", "here · just now", "-", '"    }↵"', "line 31", False, True),
        ("○", "#4", "1 undo · 2m ago", "+", '"/// The total.↵"', "line 18", True, False),
        ("│ ○", "#3", "side · 5m ago", "+", '"// check voided↵"', "line 18", False, False),
        ("○", "#2", "2 undos · 9m ago", "+", '"pub fn total_cents"', "line 17", False, False),
        ("○", "#1", "3 undos · 14m ago", "+", '"initial load"', "line 1", False, False),
    ]
    for i, (graph, rid, dist, sign, summ, lstr, sel, is_cur) in enumerate(urows):
        y = 2 + i
        rbg = t["raised"] if sel else t["base"]
        if sel:
            g.fill(0, y, 100, 1, rbg)
            g.left_bar(0, y)
        g.put(2, y, graph, fg=t["accent"] if is_cur else t["secondary"], bg=rbg, bold=is_cur)
        g.put(7, y, rid, fg=t["muted"], bg=rbg)
        g.put(12, y, dist, fg=t["text"] if is_cur else t["secondary"], bg=rbg, bold=is_cur)
        sfg = t["diff_add"] if sign == "+" else t["diff_del"]
        g.put(32, y, sign, fg=sfg, bg=rbg, bold=True)
        g.put(34, y, summ, fg=t["text"], bg=rbg)
        g.put_right(y, lstr, margin=2, fg=t["muted"], bg=rbg)

    # Preview diff below
    g.hrule(0, 11, 100, fg=t["guide"])
    g.put(2, 11, " what restoring #4 changes ", fg=t["secondary"], bg=t["base"])
    g.put(2, 13, "  30", fg=t["muted"])
    g.fill(0, 14, 100, 1, t["diff_add_bg"])
    g.put(2, 14, "  31", fg=t["muted"], bg=t["diff_add_bg"])
    g.put(8, 14, "+", fg=t["diff_add"], bg=t["diff_add_bg"], bold=True)
    g.put(10, 14, "    }", fg=t["text"], bg=t["diff_add_bg"])
    g.put(2, 15, "  32", fg=t["muted"])
    paint_keyrow(g, 29, "UNDO", "normal", [("enter", "restore #4"), ("j k", "move"), ("q", "close")])
    g.save("undo-tree.svg")

    # 6. folder-view.svg
    g = Grid(100, 30, "copper", "Editable folder buffer — v2")
    t = g.t
    g.put(2, 0, "src/", fg=t["text"], bold=True)
    g.put(8, 0, "6 items", fg=t["muted"])
    g.hrule(0, 1, 100, fg=t["guide"])
    frows = [
        (1, "ledger.rs", "976 B", "", False),
        (2, "money.rs", "", "new", True),
        (3, "lib.rs", "47 B", "", False),
        (4, "main.rs", "649 B", "", False),
        (5, "totals.rs", "1.4 K", "was parse.rs", False),
        (6, "report.rs", "878 B", "", False),
    ]
    for idx, (lno, name, size, note, cur) in enumerate(frows):
        y = 2 + idx
        rbg = t["cursorline"] if cur else t["base"]
        if cur:
            g.fill(0, y, 100, 1, rbg)
            g.put(1, y, f"{lno:>4}", fg=t["on_accent"], bg=t["accent"], bold=True)
        else:
            g.put(1, y, f"{lno:>4}", fg=t["muted"])
        g.put(7, y, name, fg=t["text"], bg=rbg, bold=cur)
        if cur:
            g.block_cursor(7, y, name[0])
        if size:
            g.put(32, y, f"{size:>6}", fg=t["muted"], bg=rbg)
        if note:
            nfg = t["diff_add"] if note == "new" else t["warning"]
            g.put(41, y, note, fg=nfg, bg=rbg, italic=True)
    g.fill(0, 28, 100, 1, t["surface"])
    g.put(1, 28, "› 2 pending changes: 1 new, 1 rename", fg=t["warning"], bg=t["surface"])
    g.put_right(28, ":w review & apply   :e! discard", margin=2, fg=t["muted"], bg=t["surface"])
    paint_keyrow(g, 29, "FOLDER", "normal", [("enter", "open"), ("-", "up"), ("o", "new"), ("cw", "rename"), ("dd", "trash"), ("g.", "dotfiles")])
    g.save("folder-view.svg")

    # 7. substitute-confirm.svg (:%s/entries/rows/gc with live inline replacement preview!)
    g = Grid(100, 30, "copper", "Substitute confirm — v2")
    t = g.t
    slines = list(LEDGER_RS)
    slines[12] = "    rows: Vec<Entry>,"
    paint_code_buffer(g, slines, cur_line=18, cur_col_offset=13, rows_count=28, scrollbar_pos=(0, 9))
    # Replace row 17 (line 18) with inline old->new preview right in the buffer!
    y = 17
    g.fill(7, y, 92, 1, t["cursorline"])
    c = g.put(7, y, "        self.", fg=t["text"], bg=t["cursorline"])
    c = g.put(c, y, "entries", fg=t["diff_del"], bg=t["diff_del_bg"], strike=True)
    c = g.put(c, y, "→", fg=t["muted"], bg=t["cursorline"])
    c = g.put(c, y, "rows", fg=t["diff_add"], bg=t["diff_add_strong"], bold=True)
    g.put(c, y, ".push(entry);", fg=t["text"], bg=t["cursorline"])

    g.fill(0, 28, 100, 1, t["surface"])
    c = g.put(2, 28, "› replace ", fg=t["secondary"], bg=t["surface"])
    c = g.put(c, 28, "entries", fg=t["diff_del"], bg=t["diff_del_bg"])
    c = g.put(c, 28, " with ", fg=t["secondary"], bg=t["surface"])
    c = g.put(c, 28, "rows", fg=t["diff_add"], bg=t["diff_add_bg"], bold=True)
    g.put(c, 28, "?", fg=t["secondary"], bg=t["surface"])
    g.put_right(28, "3 of 7", margin=2, fg=t["accent"], bg=t["surface"], bold=True)
    paint_keyrow(g, 29, "CONFIRM", "pending", [("y", "yes"), ("n", "no"), ("a", "all remaining"), ("l", "this & stop"), ("q", "stop")])
    g.save("substitute-confirm.svg")

    # 8. disk-changed.svg
    g = Grid(100, 30, "copper", "Changed on disk notice — v2")
    t = g.t
    dlines = ["// local unsaved note"] + LEDGER_RS[:-1]
    paint_code_buffer(g, dlines, cur_line=1, cur_col_offset=3, rows_count=28, scrollbar_pos=(0, 9))
    g.fill(0, 28, 100, 1, t["surface"])
    g.put(1, 28, "▲ src/ledger.rs changed on disk (your edits are kept)", fg=t["warning"], bg=t["surface"], bold=True)
    g.put_right(28, ":diff compare   :e! reload disk   :w! keep mine", margin=2, fg=t["text"], bg=t["surface"])
    paint_modeline(g, 29, "NORMAL", "normal", "src/", "ledger.rs", dirty=True, branch="main*", pos="1:4")
    g.save("disk-changed.svg")


# ─────────────────────────────────────────────────────────────────────────────
# 7. NEW TUI-FIRST SHELL & CARBON 5 EXCERPT BUFFERS (3 SVGs)
# ─────────────────────────────────────────────────────────────────────────────
def gen_unix_and_carbon5():
    # 1. shell-output.svg — REPLACES obsolete n-terminal-1.svg!
    g = Grid(100, 30, "copper", "Real-buffer [Shell Output] (:!cargo test) — v2")
    t = g.t
    # Top pane (inactive): src/ledger.rs rows 0..14
    g.put(0, 0, "─ 1 ", fg=t["faint"])
    g.put(4, 0, "src/", fg=t["muted"])
    g.put(8, 0, "ledger.rs", fg=t["muted"], bold=True)
    g.put(17, 0, " " + "─" * 82, fg=t["faint"])
    for idx in range(13):
        y = 1 + idx
        g.put(1, y, f"{idx+1:>4}", fg=t["faint"])
        paint_rust(g, 7, y, LEDGER_RS[idx], max_x=98)

    # Bottom pane (ACTIVE): [Shell Output] real buffer rows 14..28
    g.left_bar(0, 14, color=t["accent"])
    g.put(2, 14, "2 ", fg=t["text"])
    g.put(4, 14, "[Shell Output]", fg=t["text"], bold=True)
    g.put(19, 14, "cargo test --quiet", fg=t["secondary"])
    g.put(38, 14, "─" * 39, fg=t["muted"])
    g.put(78, 14, " exit 101 · 0.42s ", fg=t["error"], bold=True)
    g.put(96, 14, "────", fg=t["muted"])

    shell_lines = [
        (1, "running 6 tests", "muted"),
        (2, ".....F", "err"),
        (3, "failures:", "bold"),
        (4, "", "plain"),
        (5, "---- report::tests::total_cents_sums_every_entry stdout ----", "bold"),
        (6, "thread 'report::tests::total_cents_sums_every_entry' panicked at ", "jump", "src/ledger.rs:31:9", ":"),
        (7, "  assertion `left == right` failed", "err"),
        (8, "    left: 298400", "del"),
        (9, "   right: 303900", "add"),
        (10, "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace", "muted"),
        (11, "", "plain"),
        (12, "test result: FAILED. 5 passed; 1 failed; 0 ignored; finished in 0.42s", "err"),
    ]
    for idx, item in enumerate(shell_lines):
        y = 15 + idx
        lno = item[0]
        kind = item[2]
        is_cur = (lno == 6)
        rbg = t["cursorline"] if is_cur else t["base"]
        if is_cur:
            g.fill(0, y, 100, 1, rbg)
            g.put(1, y, f"{lno:>4}", fg=t["on_accent"], bg=t["accent"], bold=True)
        else:
            g.put(1, y, f"{lno:>4}", fg=t["muted"])
        if kind == "jump":
            _, pre, _, target, suf = item
            c = g.put(7, y, pre, fg=t["text"], bg=rbg)
            # Clickable / gf jump target highlighted cleanly!
            c = g.put(c, y, target, fg=t["syn_link"], bg=rbg, bold=True, underline=True)
            g.put(c, y, suf, fg=t["text"], bg=rbg)
            g.block_cursor(7 + len(pre), y, "s")
        elif kind == "err":
            g.put(7, y, item[1], fg=t["error"], bg=rbg, bold=(lno == 12))
        elif kind == "del":
            g.put(7, y, item[1], fg=t["diff_del"], bg=rbg)
        elif kind == "add":
            g.put(7, y, item[1], fg=t["diff_add"], bg=rbg)
        elif kind == "bold":
            g.put(7, y, item[1], fg=t["text"], bg=rbg, bold=True)
        elif kind == "muted":
            g.put(7, y, item[1], fg=t["muted"], bg=rbg)

    paint_keyrow(
        g, 29, "SHELL", "shell",
        [("gf", "jump to file:line"), ("R", "rerun"), ("/", "search"), ("q", "close"), ("^z", "suspend")],
        right_note="6:66", right_fg=t["accent"],
    )
    g.save("shell-output.svg")

    # 2. shell-filter.svg — Visual Unix filter (:'<,'>!sort -u / jq) with operator preview wash
    g = Grid(100, 30, "copper", "Unix text filter (:'<,'>!sort) — v2")
    t = g.t
    json_lines = [
        "use crate::ledger::Entry;",
        "",
        "const ACCOUNTS: &[&str] = &[",
        '    "utilities",',
        '    "groceries",',
        '    "rent",',
        '    "transit",',
        '    "groceries",',
        '    "books",',
        "];",
        "",
        "pub fn default_accounts() -> &'static [&'static str] {",
        "    ACCOUNTS",
        "}",
    ]
    for idx, code in enumerate(json_lines):
        y = idx
        in_sel = 3 <= idx <= 8
        rbg = t["preview"] if in_sel else t["base"]
        if in_sel:
            g.fill(0, y, 100, 1, rbg)
            g.left_bar(0, y, color=t["accent"], width_frac=0.35)
        if idx == 8:
            g.put(1, y, f"{idx+1:>4}", fg=t["on_accent"], bg=t["accent"], bold=True)
        else:
            g.put(1, y, f"{idx+1:>4}", fg=t["secondary"] if in_sel else t["muted"], bg=rbg)
        paint_rust(g, 7, y, code, bg=rbg)
    # Subtle operator preview badge
    g.fill(0, 28, 100, 1, t["surface"])
    g.put(2, 28, "› pipe lines 4..9 (6 lines) through Unix command — applies as 1 undo step on exit 0", fg=t["muted"], bg=t["surface"])
    g.fill(0, 29, 100, 1, t["surface"])
    paint_chip(g, 0, 29, "FILTER", "pending")
    g.put(12, 29, ":'<,'>!", fg=t["muted"], bg=t["surface"])
    cx = g.put(19, 29, "sort -u", fg=t["text"], bg=t["surface"], bold=True)
    g.beam_cursor(cx, 29)
    g.put_right(29, "enter run   esc cancel", margin=2, fg=t["muted"], bg=t["surface"])
    g.save("shell-filter.svg")

    # 3. excerpt-buffer.svg — Carbon 5 Unified Multi-File Excerpt Buffer (DocumentSource::ExcerptSet)
    g = Grid(100, 30, "copper", "Carbon 5 Unified Multi-File Excerpt Buffer — v2")
    t = g.t
    # Top summary chrome (row 0)
    g.fill(0, 0, 100, 1, t["surface"])
    g.put(2, 0, "excerpt", fg=t["text"], bg=t["surface"], bold=True)
    g.put(11, 0, "replace: total_cents → sum_cents", fg=t["secondary"], bg=t["surface"])
    g.put_right(0, "6 edits · 4 files · 1 skipped · rev-checked", margin=2, fg=t["muted"], bg=t["surface"])

    # Editable multi-file excerpts with protected seam headers
    erows = [
        ("seam", "src/ledger.rs", "1 hunk · +1 -1", True),
        ("ctx", 29, "    /// The sum of every entry, in cents."),
        ("del", 30, "    pub fn total_cents(&self) -> i64 {", "total_cents"),
        ("add", 30, "    pub fn sum_cents(&self) -> i64 {", "sum_cents"),
        ("ctx", 31, "        self.entries.iter().map(|entry| entry.cents).sum()"),
        ("blank",),
        ("seam", "src/main.rs", "1 hunk · +1 -1", True),
        ("ctx", 21, "    let ledger = parse::parse(&text);"),
        ("del", 22, '    println!("total {}", report::money(ledger.total_cents()));', "total_cents"),
        ("add", 22, '    println!("total {}", report::money(ledger.sum_cents()));', "sum_cents"),
        ("ctx", 23, "}"),
        ("blank",),
        ("seam", "src/report.rs", "1 active · 1 skipped", True),
        ("skip", 24, "/// A share of the ledger's total_cents, in whole percent."),
        ("ctx", 25, "pub fn share(ledger: &Ledger, cents: i64) -> i64 {"),
        ("del", 26, "    match ledger.total_cents() {", "total_cents"),
        ("add", 26, "    match ledger.sum_cents() {", "sum_cents"),
        ("ctx", 27, "        0 => 0,"),
        ("blank",),
        ("seam", "tests/report.rs", "2 hunks · +2 -2", True),
        ("del", 12, "fn total_cents_sums_every_entry() {", "total_cents"),
        ("add", 12, "fn sum_cents_sums_every_entry() {", "sum_cents"),
        ("del", 13, "    assert_eq!(sample().total_cents(), 303900);", "total_cents"),
        ("add", 13, "    assert_eq!(sample().sum_cents(), 303900);", "sum_cents"),
        ("ctx", 14, "}"),
    ]
    for i, row in enumerate(erows):
        y = 1 + i
        if y >= 28:
            break
        kind = row[0]
        if kind == "seam":
            _, path, meta, included = row
            g.fill(0, y, 100, 1, t["surface"])
            g.hrule(0, y, 100, fg=t["guide"], bg=t["surface"])
            d, f = path.rsplit("/", 1)
            c = g.put(2, y, " " + d + "/", fg=t["muted"], bg=t["surface"])
            c = g.put(c, y, f + " ", fg=t["text"], bg=t["surface"], bold=True)
            ms = f" {meta} "
            g.put(98 - len(ms), y, ms, fg=t["secondary"], bg=t["surface"])
        elif kind == "ctx":
            _, lno, code = row
            g.put(1, y, f"{lno:>4}", fg=t["muted"])
            paint_rust(g, 8, y, code)
        elif kind == "skip":
            _, lno, code = row
            g.put(1, y, "×", fg=t["muted"], bold=True)
            g.put(2, y, f"{lno:>3}", fg=t["faint"])
            g.put(8, y, code, fg=t["muted"], italic=True, strike=True)
            g.put_right(y, "skipped (x to include)", margin=2, fg=t["muted"], italic=True)
        elif kind == "del":
            _, lno, code, em = row
            g.fill(0, y, 100, 1, t["diff_del_bg"])
            g.put(1, y, f"{lno:>4}", fg=t["muted"], bg=t["diff_del_bg"])
            g.put(6, y, "-", fg=t["diff_del"], bg=t["diff_del_bg"], bold=True)
            paint_rust(g, 8, y, code, bg=t["diff_del_bg"], highlight_substr=(em, t["text"], t["diff_del_strong"], True))
        elif kind == "add":
            _, lno, code, em = row
            is_cur = (y == 4)
            g.fill(0, y, 100, 1, t["diff_add_bg"])
            if is_cur:
                g.left_bar(0, y, color=t["accent"])
                g.put(1, y, f"{lno:>4}", fg=t["on_accent"], bg=t["accent"], bold=True)
            else:
                g.put(1, y, f"{lno:>4}", fg=t["muted"], bg=t["diff_add_bg"])
            g.put(6, y, "+", fg=t["diff_add"], bg=t["diff_add_bg"], bold=True)
            paint_rust(g, 8, y, code, bg=t["diff_add_bg"], highlight_substr=(em, t["text"], t["diff_add_strong"], True))
            if is_cur:
                g.block_cursor(8 + 11, y, "s")

    g.right_thumb(99, 1, 9)
    # Row 28: real-buffer editing notice
    g.fill(0, 28, 100, 1, t["surface"])
    g.put(2, 28, "› real buffer — edit any line directly with Vim motions or multi-cursor; :w writes all 4 files atomically", fg=t["muted"], bg=t["surface"])
    paint_keyrow(
        g, 29, "EXCERPT", "excerpt",
        [(":w", "apply 6"), ("x", "toggle skip"), ("gf", "open file"), ("u", "undo cohort"), ("q", "discard")],
        right_note="30:12", right_fg=t["accent"],
    )
    g.save("excerpt-buffer.svg")


def main():
    gen_code_palettes()
    gen_find_and_buffers()
    gen_search_replace()
    gen_modelines()
    gen_cards()
    gen_workspace()
    gen_unix_and_carbon5()
    files = sorted(f for f in os.listdir(OUT_DIR) if f.endswith(".svg"))
    print(f"Generated {len(files)} v2 SVGs in {OUT_DIR}:")
    for f in files:
        print(f"  {f}")


if __name__ == "__main__":
    main()
