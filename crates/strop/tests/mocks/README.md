# Flow comparisons

Run from the repository root with Python 3.11+ and Git:

```sh
cargo build --locked -p strop-editor --bin strop --bin strop-dev
python3 .github/scripts/test_mock_compare.py
python3 .github/scripts/mock-compare.py survey
python3 .github/scripts/mock-compare.py read docs/rfcs/2026-12-24-flow-by-flow/code.svg --styles
python3 .github/scripts/mock-compare.py capture code >target/code.json
python3 .github/scripts/mock-compare.py compare code
python3 .github/scripts/mock-compare.py sheet code search -o target/mock-review
```

`STROP_BIN` and `STROP_DEV` select a different build. Use the same revision for both. The comparison reads real headless frame checks, not stdout screenshots. Each capture gets a temporary home, config and working tree; `tally/project` and `tally/changes` are the site's fixture and its working edits. `tally-merge` creates a conflicting `voided` branch there. `roles-mock.json` comes from the three starting palettes in `docs/rfcs/2026-12-24-flow-by-flow/palettes.md`. The other side is the running `strop-dev theme-roles NAME`.

`compare` and `sheet` return nonzero for differences. Sheets mark differences in red and the capture cursor in cyan. The accompanying text gives zero-based column and row. Use `--theme carbide` (or another alternate theme) to compare the same script against Copper and measure text contrast. For a dedicated palette frame, omit `--theme` to compare directly to its SVG. A numbered difference is a reference to the design, **not** a waiver. Never change a mock or widen a mask to make a frame pass.

The manifest covers the 45 named targets in the two tables, excluding `completion-4` and `open-alt`. The first eight targets, `find-1` to `find-4`, `replace-1` to `replace-4`, `completion-1` to `completion-3`, `hover-new`, `keys-space-new`, `keys-g-new`, `quit-new`, `open-1` to `open-7`, `jumps-1` to `jumps-4`, `conflict-1`, `conflict-2`, `split-1`, `terminal-1`, `disk-1`, `substitute-1`, `folder-1`, `remote-1`, `hunk-1` and `undo-1` have scripts. The code frames actually show `src/report.rs` at 12:9; search highlights `entries` at 18:14 (2/7). Their images show the position but no separate block, so `cursor` pins the screen coordinates and the cell itself is still compared. The modeline strips run each state separately and take its last row. Recording is local, not an SSH connection; diagnostics, server failure and indentation need further fixture setup with #1038. Do not mark these strips matched on the basis of partial states.

For #1038, review the strips alongside `strop-view/src/statusline/tests/strips.rs`
(all nine states at 100, 80 and 48 columns). Expected differences to inspect,
not masks or waivers:

- The 48-column Normal sketch keeps `… › push`; the narrow card drops the scope.
- Pending keys are bold text, not accent, and grow right in their slot (ACCENT-1,
  0098 M2). The Visual position keeps the colon pinned (M4), so `16:1` ends one
  cell earlier than the drawing.
- Terminal input includes the escape chord (A1). Only the synthetic shell
  script in `terminal_capture` opts into `--log-terminal-content` in its
  temporary HOME. Its real row includes `REC`; its cursor and Git facts come
  from that session. An opaque log is an error, not a capture of the last
  command-line frame before the shell opened.
- Files shows only bound actions (KEYROW-1); the typing field shows `esc keys`,
  not `esc close`. Movement, split, paste and filters depend on the rows,
  register and field state.
- The live insertion has no fixture diagnostics, the status script injects no
  server failure or indent override, and the macro script has no SSH authority.
  The paint-value grids cover these combinations without changing a capture.

`find-1` uses real edits and opens in the tracked Strop fixture for the dirty,
open and last marks. `find-2` types `status`, `find-3` moves once, and `find-4`
opens that result with Alt-V. The inventory, ranking and preview contents come
from this checkout, not from the example counts and source text in the SVGs.
The 100-column capture has eleven list rows and a titled preview below. In
this fixture the existing familiarity bonus puts the open `statusline.rs`
first for `status`; one Ctrl-N selects the next row, not the third row drawn
in `find-3`. The key row says `esc keys` while typing and shows the real
Ctrl-C binding. It shortens the split labels to fit. The split still uses
the numbered titles tracked by #1061. In the alternate-theme comparison
its `┬` junction is reported as below text contrast; this is not masked.

`replace-1` through `replace-4` use the Tally tree with the caret at
`src/ledger.rs:18:14`. The first two have twelve result rows and twelve
preview rows. Search uses tree order (`README.md` first, not last); leaving
out the third hit therefore drops the only edit in `src/main.rs`, leaving
six in **four** files. The empty With prompt explains that Enter reviews
deletion, not that it deletes immediately. The last two scripts continue
from the first, not the second: seven changes across five files. The review
uses Git status ink and one context line each side throughout; it scrolls
rather than dropping context on later hunks. Search result and review rows
emphasize the edits, not syntax tokens; the source preview has syntax.
The final frame returns to the original caret with the Actions hint. The
comparison still reports cursor and style differences, alternate-palette
ink choices, and the low-contrast scope separator on the modeline. No
extra masks or accepted comparisons.

`completion-1` through `completion-3` run Tally with the scripted Rust server
(`completion_server.py --mode members`). The server offers five methods
after `.` and two after `pu`. The real buffer contributes other words,
including `pub`, so the documentation sits lower. The name, signature,
kind and documentation move together. Tab chooses `push`, then
`push_within_capacity`. As verified with rust-analyzer, server rows do not
preview an edit: the third capture keeps `pu` and its caret, and offers
`dismiss`, not `back to pu`. Other differences include full `ctrl-` names,
source syntax, rail ink and the palette's readable foreground on the chosen
band. These are comparisons, not matches; no mask or reference changed.

`hover-new` uses the same scripted server to publish diagnostics and answer
`Space k` over `push` in Tally. The capture puts the caret on `push` at
18:22, not 18:14 as in the sketch. The half-pane limit leaves space for
one more example line (five omitted rows rather than six). The diagnostic
has a separator and full italic severity ink. The mock also differs in
source highlighting, rail, modeline and key spacing. The alternate palettes
flag the modeline scope separator at column 38, row 29 for contrast (#1061).
The card and diagnostic did not trigger those warnings. This is not an
exact match.

`keys-space-new` and `keys-g-new` show the pending prefixes in Tally at
100×30. Space has all 19 choices on the same rows as the mock, with
`text in project` shortened to meet the label limit. The `g` card shows
all 41 choices in five columns. It starts one line higher because `I` and
`ri` are distinct spellings, each with a row. The selection actions name
matches rather than just words. Both captures keep the source caret,
ordinary pending-key ink, equal ink for keys and labels, and the editor's
source highlighting and rail. Neither is an exact match. The three other
palettes agree with the captures, including the contrast checks.

`open-1` to `open-7` share `open-setup.strop`: the tracked checkout,
seven open buffers, two unsaved edits and a real shell under a temporary
HOME. The list uses measured name widths, not a fixed folder column. The
source has changed since the drawings, as have the file count and rankings.
The key row distinguishes closing a buffer from cancelling the whole list.
`sh` still selects the terminal. In `open-6`, `edito` really matches the
folder of `crates/strop-engine/src/editor/picker/open.rs`; do not remove
that hit to match the drawing. The empty state has its own `open-empty`
grid and `open-fallthrough` journey. All seven comparisons retain their
unmasked differences; the three alternate palettes agree with the captures.

`quit-new` deletes the first character of Tally's `src/ledger.rs` and tries
`:q`. The refusal names the file and shows `:wq save and quit` before
`:q! discard` on the row above the modeline. The warning uses warning ink
throughout, the key spacing differs, and the caret stays at 1:1. The rail
and some source highlighting differ too. This is not an exact match. All
three alternate palettes agree with the capture, including contrast.

`jumps-1` to `jumps-4` share `jumps-setup.strop`: four files across the
checkout, eleven jump stops and a two-step `Ctrl-O` walk. `jumps-1` and
`jumps-2` align the distance, `name:line`, folder and line excerpt columns
across the trail; `jumps-4` drops the excerpt first at 80×24 before losing
the folder or `name:line`. `jumps-3` shows the `‹` trail notice above the
cursor line with #1038's modeline winning over the older drawing. Source
contents and the filter-help row differ from the drawings; `jumps-1`,
`jumps-2` and `jumps-4` match cleanly across all three alternate palettes,
while `jumps-3` carries the known modeline separator contrast entry on
row 29.

`conflict-1` and `conflict-2` run against `tally-merge`. `conflict-1` opens
`Space g g` and tries `s` on the conflicted file, showing the active merge
head (`Merging voided into main · 1 file to resolve`) and the #1053 staging
refusal. `conflict-2` opens `src/ledger.rs` at line 31 and presses `Space a`,
showing the ours/theirs side grounds, marker labels (`ours: main`, `theirs`),
and `conflict 1 of 1` Keep actions with muted descriptions. Tilde filler rows
and dimmed backdrop cells account for the alternate-palette contrast entries.

`split-1` opens three panes on Tally (`src/ledger.rs`, `src/report.rs`,
`src/main.rs`) with `▌` marking the active title rule and no filled block
cursor on inactive panes. The modeline follows #1038 rather than the older
drawing.

`terminal-1` opens Tally's `src/ledger.rs`, splits a local shell below with
`Space t`, and runs `cargo --version` under the temporary HOME with
`terminal_capture` enabled (`--log-terminal-content`). The bottom row uses
the shared `KeyRow` (`TERMINAL  sh in tally  ctrl-\ ctrl-n back to the editor
keys`) with `REC` from capture, the repository branch and the child cursor
position. Remaining differences against the drawing include the split pane
title format (`term://…` and the active pane bar, #1061), the absence of a
repo-wide dirty `*` mark on a terminal buffer, `REC` from capture, and
two-cell vs four-cell key spacing. This is not an exact match.

`disk-1` edits Tally's `src/ledger.rs`, rewrites it on disk, and shows the
warning notice naming both `:e! take the disk` and `:w! keep yours` above
#1038's modeline.

`substitute-1` runs `:%s/entries/rows/gc` on Tally's `src/ledger.rs`, accepts
two matches, and shows `replace entries with rows?` with `3 of 7` above the
`CONFIRM` key row.

`folder-1` opens Tally's `src/` folder, adds a new file row, renames an
existing row, and shows the chrome head line, aligned `new` / `was …` labels,
pending-changes notice, and `FOLDER` key row.

`remote-1` opens `Space o` and types `build.example`, showing the synthetic
`Connect to ssh://build.example` first row above the `REMOTE` key row.

`hunk-1` opens Tally's `src/ledger.rs` on a changed line and presses
`Space g p`, showing the A5 under-line hunk preview card (`unstaged · hunk …`)
with diff rows and `space g s stage   space g X discard   esc close`.

`undo-1` makes several edits with a side branch on Tally's `src/ledger.rs`
and opens `Space u`, showing readable distance/age/summary/line rows, the
A2 diff preview below, and the `UNDO` bottom row.

Add other scripts with their issue. Set `matched = true` only after reviewing the report and pictures per [mocks.md](../../../../docs/rfcs/2026-12-25-next-release-design/mocks.md). `gate` runs these comparisons in the hosted unit-differential lane. No target is accepted by default.
