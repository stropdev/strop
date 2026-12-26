# E. Matching the mocks

Part of [the next release design](../2026-12-25-next-release-design.md).

The mocks are the pictures the maintainer accepted. They are SVG files of a cell grid in [2026-12-24-flow-by-flow/](../2026-12-24-flow-by-flow/) and [2026-12-25-flow-by-flow-round-two/](../2026-12-25-flow-by-flow-round-two/). This file says how a built frame is compared with its mock, what counts as the same, and what to do when it is not.

## What was tried

The prototype SVG reader and frame comparison moved to [mock-compare.py](../../../.github/scripts/mock-compare.py). It uses the Python 3.11+ standard library. See [the capture fixtures](../../../crates/strop/tests/mocks/README.md) for commands and current coverage.

- **Reading.** All 72 SVG files in the two folders read back with no problem reported: every text run sits on whole cells, its `textLength` equals its cell count, no cell is written twice, and every drawn part-block (`▐ ▌ ▎ █ │`) is recognised. Sizes came back as 100×30, 80×24 (`open-7`, `jumps-4`) and the modeline strips (100×17, 100×9, 80×3, 48×3). Each cell has a character, foreground, background, bold, italic and underline.
- **A real frame.** `strop headless SCRIPT --log=FILE --log-content` writes every painted frame to the log as a `check` record with `cells`: per row, a list of runs `[count, symbol, fg, bg, underline, mods, skip]` in the bridge's codes (`1 << 24 | rgb` for a colour, `mods & 1` for bold, `mods & 4` for italic). This was run with the prebuilt 0.83.0 binary. No terminal or tmux is needed, and colours are exact.
- **Comparing.** The mock `welcome-today.svg` against a real welcome frame of that binary: 15 of 3,000 cells differ in text, all in the modeline where the capture had no Git branch, and **no cell differs in colour or weight**. So the reader, the capture and the comparison agree with each other on a frame that is known to be the same.
- **Sensitivity.** The mock `code.svg` (new Copper) against today's frame of the same file reports the line-number ink at once: mock `#968f85`, capture `#b5afa5`. That is #1035's change, seen by the tool.

## The tool to build

One small developer tool, built as the first pull request of the visible work. It is not product code.

**Where.** `.github/scripts/mock-compare.py` with `.github/scripts/test_mock_compare.py`, beside the other Python scripts and their tests. Start from the two prototypes. The capture scripts and the manifest live in *new* `crates/strop/tests/mocks/`.

**Commands.**

| Command | Does |
|---|---|
| `read FRAME.svg [--text] [--styles]` | prints the mock as a grid, or as style runs in the goldens' notation |
| `capture NAME` | runs the frame's script through `strop headless --log --log-content` in a temporary directory with the fixture, and writes the last frame as JSON |
| `compare NAME` | captures, compares with the mock, prints a report, exits 0 on a match |
| `sheet NAME... -o DIR` | writes a side-by-side picture per frame: mock left, capture right, differing cells outlined |
| `survey` | reads every SVG and fails if one cannot be read cleanly |

**Reading a mock.** Geometry is fixed by the drawing kit: padding 12, cell width 8.4 (font size 14 × 0.6), cell height 17.5. One `<rect>` per background run. One `<text>` per text run with `x`, `y` and `textLength`. A rect narrower than a cell is a part-block: offset and width as fractions of a cell are (0.5, 0.5) `▐`, (0, 0.5) `▌`, (0, 0.25) `▎`, (0.42, 0.16) `│`. A full-cell rect is background. The reader fails if a run is not on whole cells or a cell is written twice.

**Reading a capture.** The last `check` record that has `cells`. Expand runs to cells. After #1032 the colour and style decoding is checked against `strop-bridge`'s pin test, so the tool's table cannot drift from the bridge.

**Normalising**, on both sides, before comparing:

1. A blank cell has no foreground: compare only its background.
2. `█` is a blank cell whose background is its foreground.
3. The cursor. A mock draws the caret as a glyph (`▏`) or as a filled cell. A capture has the cursor as a position (`cursor` in the record). The cell at the capture's cursor is left out of the cell comparison; instead the tool checks that the mock has a caret or a filled cell there. For unmarked code frames the maintainer chose an exact zero-based `cursor = [column, row]` derived from the printed position and gutter. Check the position **and** the underlying cell; do not mask it.
4. Wide characters: the continuation cell is skipped on both sides.

**Comparing**, in three steps. Each step is reported separately.

1. **Text and layout.** Cell by cell. See "what counts as a match" for the two kinds of frame.
2. **Colour and weight, by role.** Each side maps its colours to role names (text, secondary, muted, faint, guide, base, surface, raised, cursor line, selection, pair, accent, keyword, type, string, warning, error, added, removed, ...). The mock's table is the drawing kit's constants, checked in as `crates/strop/tests/mocks/roles-mock.json`. The capture's table is printed from the theme by a test helper (`strop-dev theme-roles NAME`, or a test that writes the JSON). A cell matches when the foreground role, the background role, bold and italic are equal. Comparing by role lets the same check run on a theme whose exact values were tuned after the mock was drawn.
3. **The picture.** `sheet` draws both grids with the same cell geometry and outlines the differing cells. This is what goes in the pull request.

**The manifest.** `crates/strop/tests/mocks/frames.toml`, one entry per frame:

```toml
[find-1]
mock = "docs/rfcs/2026-12-24-flow-by-flow/find-1.svg"
issue = 1039
fixture = "strop"        # or "tally", "tally-merge", "none"
size = [100, 30]
theme = "copper"
script = "find-1.strop"  # headless directives
kind = "layout"          # or "exact"
exact_rows = [0, 2, 29]  # rows compared cell for cell in a layout frame
mask = []                # regions that may differ in an exact frame: [row, col, len, "why"]
differences = [3, 4]     # numbers from the list of differences below
```

**Fixtures.**

- `tally`: the small Rust project the site's screenshots use (`src/ledger.rs`, `src/report.rs`, `src/main.rs`, `tests/report.rs`, `README.md`). It lives in the site repository under `tools/fixture/project` with a second tree `tools/fixture/changes` for uncommitted edits. Copy it into `crates/strop/tests/mocks/tally/` so the strop repository can build the frames alone. The capture command turns it into a Git repository on a branch `main` in a temporary directory.
- `tally-merge`: `tally` with a branch `voided` that conflicts in `src/ledger.rs` at line 31, mid-merge. Built by a short script in the manifest's folder.
- `strop`: the mock was drawn with the strop repository's own files as sample content. A capture cannot reproduce it (the file count changes every day). These frames are `layout` frames.
- `none`: an empty directory.

A headless run does not load a session, uses a fixed 100×30 grid until `resize COLS ROWS`, and needs `settle` before a frame that depends on file loads, Git or a language server ([scripting.md](../../scripting.md)). Frames that need a language server (`completion-*`, `hover-new`) use the scripted stand-in server the completion tests use; rust-analyzer is not on the path in CI. The config for the theme is written with a `# file ../config/strop/config.toml` line as the acceptance scripts do.

## The table

Every frame captioned as new in the two flow RFCs, and `function-names-343`, which only issue #1037 links. `-today` frames are not targets. Size is 100×30 unless noted. Keys are the starting point for the script: they were read from the captions and the frames, not run (**unverified**), so expect to adjust them to the fixture.

### Round one

| Frame | Issue | Fixture | Keys | Notes |
|---|---|---|---|---|
| `code` | #1035, #1037 | tally | open `src/ledger.rs`, `18G` | exact |
| `search` | #1036 | tally | `/entr` Enter, `n` | exact; count `2/7` |
| `palette-343` | #1035 | tally | as `code`, theme `copper-light` | exact; difference 2 |
| `palette-268` | #1035 | tally | as `code`, the green theme | exact |
| `function-names-343` | #1037 | tally | as `code`, theme `copper-light` | exact; bold definitions |
| `modeline-new-100` | #1038 | tally | nine states, one per row pair | 100×17 strip: compare each state's bottom row with rows 0, 2, ..., 16 |
| `modeline-new-80` | #1038 | tally | `resize 80 30`, Normal | 80×3 strip: compare the bottom row |
| `modeline-new-48` | #1038 | tally | `resize 48 30`, Normal | 48×3 strip: compare the bottom row |
| `find-1` | #1039 | strop | `Space f` | layout; differences 3, 4 |
| `find-2` | #1039 | strop | `Space f`, `status` | layout; differences 3, 4 |
| `find-3` | #1039 | strop | `Space f`, `status`, `Ctrl-N` | layout; differences 3, 4 |
| `find-4` | #1039 | strop | as `find-3`, `Alt-V` | layout; two panes; the old pane titles |
| `replace-1` | #1041 | tally | `Space R`, `total_cents`, Tab | exact; differences 3, 4 |
| `replace-2` | #1041 | tally | as above, `sum_cents`, move to the third hit, `Ctrl-X` | exact; differences 3, 4 |
| `replace-3` | #1041 | tally | as `replace-1`, `sum_cents`, Enter | exact; differences 5 |
| `replace-4` | #1041 | tally | as `replace-3`, Enter | exact; difference 5 |
| `completion-1` | #1042 | tally + stand-in server | `19G`, `o`, `self.entries.` | exact; difference 4 |
| `completion-2` | #1042 | tally + stand-in server | as above, `pu` | exact; difference 4 |
| `completion-3` | #1042 | tally + stand-in server | as above, Tab | exact; differences 4, 9 |
| `completion-4` | none | — | — | "Later: parameters". **Not built in this release**; no comparison |
| `hover-new` | #1043 | tally + stand-in server | `18G`, cursor on `push`, `K` | exact; difference 6 |
| `keys-space-new` | #1044 | tally | `Space` | exact |
| `keys-g-new` | #1044 | tally | `g` | exact |
| `welcome-new` | #451 | none | start with no file | exact; mask the version; "Last here" needs a previous session, which a headless run does not load: capture this one through a PTY journey, or seed the last place by a directive (decision for the builder) |
| `quit-new` | #1045 | tally | `x`, `:q` Enter | exact |

### Round two

| Frame | Issue | Fixture | Keys | Notes |
|---|---|---|---|---|
| `open-1` | #1054 | strop | open seven buffers, `Space b` | layout |
| `open-2` | #1054 | strop | `Space f` | layout; difference 7 |
| `open-3` | #1054 | strop | `Space f`, `sh` | layout; difference 7 |
| `open-4` | #1054 | strop | `Space b`, move to `README.md`, `Ctrl-X` | layout; the notice `closed README.md` exact |
| `open-5` | #1054 | strop | `Space b`, move to `search.md`, `Ctrl-X` | layout; the notice row exact |
| `open-6` | #1054 | strop | `Space b`, `edito` | layout; the key row exact |
| `open-7` | #1054 | strop | `resize 80 24`, `Space b` | 80×24; layout; short labels |
| `open-alt` | none | — | — | the **refused** alternative. Not built; no comparison |
| `jumps-1` | #1055 | strop | make eleven jumps, `Space j` | layout |
| `jumps-2` | #1055 | strop | as above, `Ctrl-N` several times | layout |
| `jumps-3` | #1055 | strop | `Ctrl-O` twice | layout; the notice row exact; difference 1 |
| `jumps-4` | #1055 | strop | `resize 80 24`, part way back, `Space j` | 80×24; layout; `ahead` rows |
| `conflict-1` | #1053, #1056 | tally-merge | `Space g g`, on the `U` row, `s` | exact |
| `conflict-2` | #1056 | tally-merge | open `src/ledger.rs`, `31G`, `Space a` | exact |
| `hunk-1` | #1057 | tally with changes | `18G`, `Space g p` | exact; differences 6, 10 |
| `undo-1` | #1049 | tally | four changes with one side branch, `Space u`, `j` | exact |
| `remote-1` | #1060 | none, with an SSH config of two hosts | `Space o`, `build.example` | exact; needs `HOME` with the config |
| `split-1` | #1061 | tally | three files in two splits | exact for titles and the bar; difference 1 |
| `terminal-1` | #1062 | tally | `Space t`, a command | exact for the bottom row and the title; the shell's output is sample content |
| `disk-1` | #1063 | tally | edit, change the file on disk, `settle` | exact for the notice row; difference 1 |
| `folder-1` | #1064 | tally | open `src/`, `o` `money.rs`, rename one | exact |
| `substitute-1` | #1065 | tally | `:%s/entries/rows/gc` Enter, `y`, `y` | exact |

## Differences between mocks and accepted text

Where a mock and the accepted text of an issue or RFC differ, **the text wins**. Each difference is recorded here once, and named in the manifest entry of the frames it touches, so the comparison expects it.

| # | Frames | The mock shows | The accepted text says | Wins |
|---|---|---|---|---|
| 1 | `jumps-3`, `split-1`, `disk-1` | the old modeline: branch before the path, `LSP?3`, a percentage | the round-two RFC says these three still draw the old one; #1038 defines the new one | #1038 |
| 2 | `palette-343`, `function-names-343` | olive strings | strings are leaf green in all three palettes (#1035; the caption says "before its strings turn green") | #1035 |
| 3 | `find-1` to `find-3`, `replace-1`, `replace-2` | `esc close` while the prompt has focus | the row says `esc keys` first and `esc close` second (#1039); round two's frames say `esc keys` | #1039 |
| 4 | round one's key rows | `^x`, `^d`, `^y`, `^e`, `^space` | round two writes `ctrl-x`; the code spells `ctrl-y` | one spelling: `ctrl-x` in full, `^x` only as the short form when the row is narrow (decision F3) |
| 5 | `replace-3`, `replace-4` | `7 in 5 files` | `replace-2` left one hit out, so a run that continues from it has 6. The two frames continue from `replace-1` | script them from `replace-1`; no conflict |
| 6 | `hover-new`, `hunk-1` | a footer line inside the card | #1038: "cards lose their own footers" while a list, menu or review is open | no conflict: a card under a line does not own the bottom row and keeps one footer line ([A1](shared.md#a1-the-bottom-row-one-key-hint-surface)) |
| 7 | `open-2`, `open-3` | `1,139 + 2 open` then `394 of 1,141` | sample numbers | sample content; may differ |
| 8 | `open-1` to `open-5` | a 100-column key row with splits and `ctrl-x close` fits because the filters hint was left out | `find-1` shows the filters hint; with both, the row needs about 113 cells | the fitting rule of A1: short labels, then drop by rank. Filters is the first to go |
| 9 | `completion-3` | the bottom row is cut: `^e back to pu` | a key row is never cut mid-hint (`KEYROW-2`) | A1 |
| 10 | `hunk-1` | the card pushes the lines below it down | #1057: "a card under its line, like the new hover"; the hover covers the rows below | the text: the card covers the rows (the maintainer, F5). Compare the card itself cell for cell, and the rows under it as covered |
| 11 | none | — | withdrawn: the rule of [A2](shared.md#a2-list-layout-a-pure-function-of-content-and-size) now gives the 12 list rows and 12 preview rows that `replace-1` and `replace-2` draw | the mocks |
| 12 | `welcome-new` | one size, 100×30 | #451 asks for goldens at 100×30 and 60×20 | both sizes are built; 60×20 has no mock and follows the same layout rules |
| 13 | `find-4` | pane titles and modeline of the old look | #1061 (the bar) and #1038 | the issues |
| 14 | `completion-4`, `open-alt` | a later idea; a refused alternative | not accepted for this release | not built |
| 15 | `code`, `palette-343`, `palette-268`, `function-names-343` | muted addition signs in the left gutter | use the brighter `diff.add` ink and bold sign for legibility | the maintainer, 2026-12-26 (#1035) |

A difference found while building is added to this table in the pull request that finds it, with both pictures. If it is not clearly a slip of the mock, it is a question for the maintainer, not a choice for the builder.

## What counts as a match

**An exact frame** (fixture `tally`, `tally-merge` or `none`) matches when:

- the grid has the mock's size;
- every cell's text is equal after normalising, outside the manifest's `mask`;
- every cell's foreground role, background role, bold and italic are equal, outside the mask;
- the cursor is where the mock draws it;
- the only remaining differences are the numbered ones the manifest names.

**A layout frame** (fixture `strop`) matches when:

- the grid has the mock's size;
- the rows in `exact_rows` (title label, rules, key row, notice rows) are equal cell for cell, numbers masked;
- for every other row, the **kind** of row is the same (list row, preview row, blank) and each column starts at the same cell: the tool splits a row into segments at runs of two or more blanks and compares the start column of each segment and its role, not its text;
- right-aligned marks (`open · last`, `here`, `●`, `running`, `:95`) end at the same cell;
- the selected row's bar, ground and weight are on one row in both, with the same roles.

**May differ, always:** sample content (file names, code text, counts of files and hits); the version number; the branch name and its dirty mark where the fixture's state differs; a terminal program's output.

**May never differ:** where columns start and end; which row is selected; the words of chips, key rows, notices, titles and rules; roles, bold and italic; the size; the cursor's place.

## When a frame does not match

1. Read the report. Decide which side is wrong against the **accepted text** of the issue and RFC.
2. If the code is wrong, fix the code.
3. If the mock is wrong (it disagrees with the accepted text, or with itself), add a row to the table of differences in the same pull request, with the side-by-side picture, and name the number in the manifest.
4. If it is not clear, stop and ask the maintainer. Put both pictures in the question.

Never:

- edit a mock SVG;
- bless a golden (`STROP_UPDATE_GOLDEN=1`) or a tape (`STROP_BLESS_TAPES=1`) to make a comparison or a test pass without having read the grid diff;
- widen a mask or add a difference to make a report green.

Every visible pull request carries: the comparison report for its frames, the side-by-side pictures, and the list of golden files that changed with one sentence on why each group changed.

## Light themes and the green theme

Mocks exist almost only for Copper. Three frames show another theme: `palette-343` and `function-names-343` (Copper Light) and `palette-268` (green). They are compared in full, like any exact frame.

For every other frame, on Copper Light, on the green theme and on Carbide, the tool checks what does not need a mock:

1. **Same text.** The frame's text grid is equal, cell for cell, to the Copper capture of the same script. Layout must not depend on the theme.
2. **Same roles.** Each cell has the same foreground role, background role, bold and italic as on Copper. This catches a colour that was written for Copper alone, for example a literal value instead of a token.
3. **Contrast.** For each cell with text, the contrast of its two colours is at least 4.5:1, measured on the capture. This is the floor of #453 checked on real frames, on top of the theme tests' check of the palette. Guides, rules and the scrollbar are not text and follow their own rule (#1036).
4. **The accent.** A6's grid test runs on all four themes.
5. **A look.** `sheet` writes one contact sheet per theme with every frame. The maintainer looks at the three sheets once before the release. No automatic check replaces that.

A light theme has one more risk: grounds that are told apart on dark (cursor line, selection, pair, card, preview) can merge. The theme tests' `selection_is_visible_and_overlays_keep_their_order` holds the order; check 3 holds the text; the sheet holds the rest.

## In CI

The tool's own tests (`survey`, reading a known mock, comparing a known pair) run with the other script tests. The comparisons themselves need the built binary: run them in the lane that already builds it for the acceptance scripts. A frame joins a blocking list in the manifest (`matched = true`) once its pull request has made it match; until then its report is information. That way the list only grows, and a later pull request cannot quietly break a frame that matched.
