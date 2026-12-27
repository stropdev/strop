# Replacement review rows

## Purpose and code

Show the exact prepared Search edits as a real read-only buffer, with the same visual vocabulary and hunk movement as Git status ([#1041](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1041-find-and-replace)). `strop-engine::editor::changes::review` builds the text and typed rows together. `strop-paint::rows::review` describes them; `strop-view` draws them in the pane's normal row loop.

## Interface and rules

- `RowFacts::review_row(doc: DocumentId, line: usize) -> Option<&ReviewRow>` borrows one row by zero-based buffer line. No side or stop is inferred from the text. Filesystem and language-server reviews retain their existing formats and keys.
- The first two rows hold the operation and any exclusions or refusals. Show the included edit and file counts as a fact; start on the first file when opening in the foreground. One file row names the path with added and removed **line** counts at right. Keep unsaved-source notices and named refusals.
- Show one line of context either side of an edit, merging adjacent or overlapping windows into a hunk. One changed source line is shown once per side even with multiple hits. The `-`, `+` and space prefixes are buffer text. Highlight the individual edit ranges, not the unchanged text between them.
- The old and new one-based numbers are a display rail, not buffer bytes. It disappears as a pair at the same width boundary as Git status. Mouse, cursor and paint include the same inset. Double-click selects text, never applies the review. The prefix remains visible on horizontal scroll.
- `]c` and `[c` move strictly forward and back to the first changed line of each hunk, across files. A count repeats the movement without wrapping. On exhaustion keep the last reached position and say `no more hunks`. Git status retains its file fallback when no diff is expanded; a refusal-only review has no hunk keys.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| REVIEW-1 | One typed row accompanies each content line, including after a heading rewrite or refusal append. | `test`: `editor/changes/review/tests.rs::search_review_rows_survive_heading_and_refusals` |
| REVIEW-2 | Both sides of a changed line retain their source numbers and every changed byte range. | `test`: `editor/changes/review/render.rs::replacement_rows_keep_each_hit_and_number_both_sides` |
| REVIEW-3 | A counted hunk movement stops at the boundary without wrapping or leaving a pending prefix. | `test`: `editor/changes/review/tests.rs::search_hunks_take_counts_and_stop_at_the_ends` |
| REVIEW-4 | The two numbers share one width decision with Git status; a narrow pane keeps the sign. | `test`: `editor/changes/review/tests.rs::search_review_rail_fits_the_row_budget`; `strop-view/src/frame_tests.rs::same_line_replacements_share_one_exact_styled_review`; `editor/changes/review/tests.rs::review_double_click_selects_text_not_write` |
