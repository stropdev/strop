# Cursor-line diagnostics

[Round one, #1043](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1043-hover-and-diagnostics). The active pane shows one revision-current diagnostic on the cursor line. Prefer a diagnostic starting at the cursor byte, then severity. The gutter always shows the line's worst severity. `]d` and `[d` move as before; a successful jump does not write a second copy into the command message.

- The engine chooses one destination on every preparation, including resizes and diagnostic publications with no edit. Measure from the line's absolute end cell to the prepared pane's right text edge, after horizontal scroll, row insets and the reserved scrollbar. Use the row's tab stops for source and note. A missing layout or a substitution replacing the row leaves no inline space.
- The inline note starts with `  ▍ `, joins lines with ` · ` and uses full severity ink on the cursor-line ground. Clip at grapheme boundaries, reserving one cell for `…` only when clipped. At least one complete, nonblank message grapheme must remain visible; a prefix or clipping mark alone is not a note.
- Otherwise offer the diagnostic to the [echo row](notices.md). Ordinary messages and notices, retained feedback and I/O all take precedence. The picker and terminal-input suppression rules stay in force. This is presentation only: it takes no input, adds no message history and never uses text equality to identify a diagnostic.

| ID | Statement | Held by |
|---|---|---|
| INLINE-1 | The prepared note and diagnostic echo are mutually exclusive, including at a width boundary and on resize. | `strop-engine` diagnostic tests; `strop-view` buffer diagnostics grids and goldens |
| INLINE-2 | Another message wins even when its text matches the diagnostic. | `strop-engine` diagnostic tests |
| INLINE-3 | Every severity clears 4.5:1 on the cursor line in every built-in theme. | `strop-view` theme grid tests |
