# A card under a line

## Purpose

Place a borderless overlay next to the line it explains without moving text or hiding that line. Insert completion, hover (`Space k`), and Git hunk preview (`Space g p`) share this placement ([A5](../rfcs/2026-12-25-next-release-design/shared.md#a5-a-card-under-a-line), [#1042](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1042-completion), [#1057](../rfcs/2026-12-25-next-release-design/cards-round-two.md#1057-hunk-preview-under-its-line)).

## Code and interface

`strop_paint::geometry::under_line(line_row: u16, column: u16, wanted: ViewGeometry, pane: CellRect) -> CellRect` takes absolute screen cells and a requested size. `strop-view/src/completion.rs` paints the engine's `CompletionView` inside the active pane's text budget (no scrollbar or bottom row).

## Rules

- Start at `column`, clipped to the pane, and stop at its right edge or the requested width. Use at most half the pane height, rounded down. Place the card immediately below the line when four or more rows remain there, otherwise immediately above. If there is no row above, use the space below. An absent line or no space returns an empty rectangle.
- Align the completion name with the start of the replacement, allowing two cells before it for the bar and a space. Shift left if needed to leave 32 cells (or the available width in a narrower pane). Omit the card below 12 cells. The typed prefix, not preview text, determines which letters are bold.
- The first item has a faint bar until a choice is made. Only an explicit choice has a raised band and accent bar. Put the signature next to the name and the kind at the right; no candidate source tags. Show unsupported reasons in place of signatures. Keep provider explanations when the list is empty and action or limit notes when space permits. Keys belong to the [bottom row](bottom-row.md).
- Give candidates the available rows first, keeping the choice visible. Below them, separate the documentation with a rule. Wrap on whole graphemes and use the supplied syntax spans. Show the omitted **display** row count on the rule when clipped; provider truncation is a separate fact, not a guessed count.

## Hover (`Space k`)

- Negotiate Markdown, then plain text. The LSP reply retains the original text for Enter and a separate markup source when appropriate, including the language of legacy marked strings. An empty reply settles silently; an actual error is a message.
- A current, nonempty reply hands the document, revision and server request to a cancellable `hover.prepare` read. The analysis result settles its own ticket even after cancellation. Only the same live request in the current document can publish a card. New input revokes pending work. The card never takes input from a modal field; Enter opens the original page, other keys dismiss, and Insert forwards the key.
- The shared documentation worker highlights tagged fences and projects supported Markdown (headings, lists, inline code, emphasis) to bounded text and byte spans. Plain text and HTML remain literal; an unknown language has no invented syntax. Painting only wraps prepared text. Leading fenced signatures are separated from a nonempty body by a rule; no body means no rule. Reflow on resize without asking the server again.
- The overlay uses the active text area, aligned with the source and shifted left for short lines of available space, with a top hairline rule separating it from the source line above when height allows. Keep the normal modeline and fit whole actions and the omitted display-row count on the card's own last row. Count hidden wrapped lines, not source lines. A bounded source cut is labelled separately.

## Hunk preview (`Space g p`)

- Uses `under_line` inside the active pane's text budget, aligned with the code column (after the gutter) to the right edge of the text area, covering rows below (or above when fewer than four rows remain below) without pushing buffer lines down.
- Title rule names the edge, 1-based hunk number and count (`unstaged · hunk N of M` or `staged · hunk N of M`) and non-zero line counts (`+N`, `-M`, or `+N -M`).
- Body draws the hunk's diff rows with leading and trailing context trimmed to at most one line each, add/del row grounds, bold signs, and intra-line emphasis, clipped to the available height.
- Footer fits whole key hints on the card's last row without replacing the modeline: `s stage   X discard   ]c/[c next/prev   esc close` for an unstaged hunk, or `u unstage   ]c/[c next/prev   esc close` for a staged hunk (`Space g s/X/u` also continue to work). When rows are clipped, include `enter full view` and the omitted row count; `Enter` opens the full read-only `git hunk` buffer whenever pressed.
- Registered as `InputOwner::HunkCard` right after `InputOwner::HoverCard`: never takes input from modal fields, handles direct `s`/`u`/`X` and `]c`/`[c` (reopening the card on the next/previous hunk), forwards in Insert mode, and closes on `Esc`, `q`, or any other cursor motion, edit, or pane switch.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| UNDER-1 | The overlay stays within the pane, never overlaps its own line and never exceeds half the pane height. | `test`: `strop-paint/src/geometry/under_line.rs::tests::{contained_and_off_the_line, four_rows_below_is_the_threshold}` |
| UNDER-2 | Late documentation cannot steal input or resurrect an obsolete hover. | `test`: `editor/dispatch.rs`, `editor/lsp/tests.rs` and `lsp/tests/hover.rs` |
| UNDER-3 | Supported markup is projected off the input path, without displaying fence or inline delimiters. | `test`: shared documentation tests and hover grids above and below the source |
| UNDER-4 | A hunk card aligns with the active pane's code column, stays within `under_line` bounds, clips long hunks with `enter full view`, and never steals modal input. | `test`: `strop-view/src/hunk_card.rs`, `strop-view/src/golden_git_tests.rs`, `editor/dispatch.rs` |
| COMPLETE-VIEW-1 | The bar, name, signature and kind distinguish an offered item from an explicit choice without showing its source. | `test`: `strop-view/src/completion/tests.rs::offered_and_chosen_rows` |
| COMPLETE-VIEW-2 | Documentation keeps its syntax styles and counts hidden wrapped rows without displacing candidates. | `test`: `strop-view/src/completion/tests.rs::documentation_yields_to_the_list_and_counts_wrapped_rows` |
| COMPLETE-VIEW-3 | A refusal or an empty provider failure remains visible. | `test`: `strop-view/src/completion/tests.rs::unsupported_and_provider_failures_remain_visible` |
