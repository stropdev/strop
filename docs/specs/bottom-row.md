# Bottom row

## Purpose

Name the active file first. When a surface takes the keys, put its hints in one predictable place ([#1038](https://github.com/stropdev/strop/issues/1038), [A1](../rfcs/2026-12-25-next-release-design/shared.md#a1-the-bottom-row-one-key-hint-surface)).

## Code and interface

`strop-engine::editor::paint_view::bottom_row(&Editor) -> Option<BottomRow>` selects `Status(StatusLine)` or `Keys(KeyRow)` from the input owner. `None` means no pane or the command line owns the row. `strop-paint::keyrow::fit` fits the hints to display cells; `strop-view::statusline` draws the result after overlays.

## Rules

- Left: ten-cell mode chip, remote authority if any, folder and bold name, file marks, outer › inner scope. A terminal names its launched program and folder, not its buffer address or a title reported by an untrusted child.
- Right: pending keys in bold text, Visual line count, search count, diagnostics, failed servers (`LSP!`), non-default indent, recording, branch and `line:col`. Refusals, including missing executables and untrusted projects, remain in messages and `:explain`, never a badge. No percentage. The pending prefix grows right in an eight-cell slot when space allows; the position colon stays pinned across one- and two-digit columns (0098 M2, M4).
- Drop folder, branch, outer scope, non-default indent, search count and diagnostics in order. At 48 columns and below keep the chip, name with marks, pending keys, failure and position; retain remote, recording identity, and `… › innermost` scope when space permits, with single-cell separators after the host and before recording. Tiny grids fall back to the chip with safety marks and position.
- Pickers (including suggestions), review, undo browser (`UNDO  enter restore   j k move   q close`, with `j k move` leaving first on narrow rows), substitute confirmation, terminal input, folder navigation and Insert completion show their own keys. Never advertise a future binding. Offer filters only where the same suggestion traversal as Ctrl-Space finds a match; offer paste only for a nonempty single-line yank. Cards under a line retain their own footer. A command field keeps its row.
- In a folder view in Normal mode, `FOLDER` replaces the modeline with `enter open`, `- up` (when the folder has a parent), `o new`, `cw rename`, `dd trash` (`dd delete` on an SSH host; `o`, `cw` and `dd` omitted on read-only listings over 512 entries), and `g. dotfiles`, with no right-hand position. A pending key or count stays on the `FOLDER` row in bold text at the right and drops the lowest-ranked hints as needed (`g.`, `dd`, `cw`, `o`).
- In a `[Shell Output]` buffer in Normal mode, `SHELL` replaces the modeline with `gf jump`, `R rerun`, `q close` at rank zero and `ctrl-z`/`^z suspend` at rank one, with cursor `line:col` on the right.
- While typing a ranged Unix filter (`:'<,'>!cmd`, `!<motion>cmd`), the command-line chip reads `FILTER` (Pending tone) and the target lines wear the live `bg.preview` wash.
- Search's With field offers `enter review N` for the included hits only, never for an empty workset, failed or incomplete coverage, a read-only search or a query without a single positive target. For ambiguous evidence the row says `replace needs one search term`, including at 48 columns. Tab returns to Find, where Enter still opens the hit. With shows `ctrl-x skip hit`, `ctrl-d skip file` and the current Esc step as space permits.
- In Insert completion, offer Tab to choose and Ctrl-Y to accept the first supported suggestion when it leads the menu. Enter is a newline until a deliberate choice, then it accepts that choice. Ctrl-E dismisses or restores the prefix. Never promise an edit on an empty or unsupported row.
- In TERMINAL mode (`InputOwner::Terminal`), show the `TERMINAL` chip, launch context (`sh in <folder>`), `ctrl-\ ctrl-n` → `back to the editor keys` at rank zero (falling back to `editor` when narrow so the chip and escape chord survive while context drops before the keys), and remote host or branch plus cursor position on the right. While `ctrl-\` pends, show `ctrl-n` → `back to the editor keys` (short `editor`) at rank zero and `any other key` `sends to child` at rank one. A program-set title (`Effect::Title`) never overwrites or spoofs the bottom-row launch context. In NORMAL mode on a terminal buffer, show the ordinary Normal modeline with the short launch name, not the `TERMINAL` key row.
- Substitute confirmation (`CONFIRM`) names all five keys: `y yes`, `n no` and `q stop` at rank zero, with `a all the rest` (`a all`) and `l this and stop` (`l last`) at rank one so narrow widths shorten before dropping them.
- Try full hints, then short forms (`ctrl-x` → `^x`), then remove the highest rank first. Separate keys from labels by one cell and hints by three. Preserve the chip, right-hand facts, pending keys and rank-zero hints ahead of context. If even these cannot physically fit, show only whole hints that fit beside the chip.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| KEYROW-1 | Hints follow the keys the current owner handles. | `test`: `strop-engine/src/editor/paint_view/keyrow.rs` owner tests; `strop-picker/src/query/suggest.rs::availability_matches_the_list_at_every_caret`; `strop-view/src/terminal_tests.rs::terminal_and_normal_present_distinct_states`; `strop-view/src/statusline/tests.rs::terminal_program_title_never_replaces_launch_context_or_exit_keys` |
| KEYROW-2 | Fitting stays within the width and preserves the chip and rank-zero hints whenever they fit. | `test`: `strop-paint/src/keyrow.rs::whole_hints_at_every_width`, `strop-paint/src/keyrow.rs::terminal_key_row_drops_context_before_keys_at_narrow_widths` |
| KEYROW-3 | A picker or completion card never repeats its bottom hints. | `test`: `strop-view/src/picker/covered_tests.rs::picker_keys_only_on_the_bottom_row`, `completion/tests.rs::completion_keys_only_on_the_bottom_row` |
| MODEL-1 | File first, stable priority and narrow essentials at the three design widths. | `test`: `strop-view/src/statusline/tests/strips.rs`, `statusline/layout.rs::tests` |
