# List layout

## Purpose

Give a picker its rows and the selected source the remaining space. The list, the preview window and the mouse use one cell layout ([#1039](https://github.com/stropdev/strop/issues/1039), [A2](../rfcs/2026-12-25-next-release-design/shared.md#a2-list-layout-a-pure-function-of-content-and-size)).

## Code and interface

`strop_paint::geometry::list_layout(spec: ListSpec, area: CellRect) -> ListLayout` places the head, list, rules and optional preview (`Side::Below` or `Side::Right`). `ListMode` selects the layout policy; `ListLayout.docked` records the result so clearing and painting agree after a resize. `prepare_picker(picker: &Picker, geometry: ViewGeometry) -> PreparedPicker` supplies display-line counts from `strop_paint::results` and separates theme detail from clickable results. `strop-engine` commits this in `editor/prepare`, then `editor/paint_view/picker`, `editor/mouse/picker` and `strop-view/src/picker` consume it.

## Rules

- `area` is the frame above the [bottom row](bottom-row.md). Files, Search, Symbols, Workspace Symbols, Jumps and Locations own it. The title and prompt take two rows, three with With, then one rule. A status or located error can use the rule. Without results the explanation, including both Search help lines, gets the full width. A nonempty query waiting for its first ranked results shows progress, not a negative verdict. On a tiny frame the active field wins; no list means no scroll adjustment.
- Below 130 columns, subtract the head and two rules. Of the remaining rows the list gets the lesser of its display lines plus one and 45% rounded down (half with With). A titled rule separates it from the preview below. If fewer than four preview rows would remain, omit that preview and its rule, giving the list up to its display lines plus one. At 130 columns and above the list gets 55% of the columns, rounded to the nearest cell (ties up); the preview at right has its own heading and divider.
- Diagnostics (`Space d`, [#1043](../rfcs/2026-12-25-next-release-design/cards-round-one.md#1043-hover-and-diagnostics)) use the same **below** layout even at 130 columns and above. Without a selection or room for four preview rows they dock. A row shows severity and message first, then a right-aligned file and line. After the marker and severity, reserve up to half the remaining cells for the message before fitting the place. Clip the path from the left; drop the place rather than crowd out the message or lose a remote authority. A standalone `text:` ranks the whole row exactly, including the path. Boolean content atoms test the message, not the path ([0109](../rfcs/2026-11-17-one-filter-language.md)). Spaces in paths or messages never separate fields; preview and open use the same filesystem identity.
- All other lists dock immediately above the bottom row: one titled rule including the editable field, then their display lines up to half the area height. No source preview. Remote address help and the theme chooser's selected description are content, not selectable rows.
- Each Search file heading and each hit take one display line, even when With is visible. When only one line fits, show the selected hit rather than its heading. Mouse and analysis use the preview's body, not its title or divider.
- With shows `old→new` in place only for included hits with a single positive target and nonempty replacement input. Expand captures for that hit; keep whole graphemes and expand tabs. Empty With shows the original evidence and explains that Enter reviews deletion. Without a unique target show evidence, never edits. An excluded hit shows the source and `left out`, not a deletion. Count included hits and files, and report how many hits were left out.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| LIST-1 | Parts lie inside the area and do not overlap; preview placement follows the frame width and row count. | `test`: `strop-paint/src/geometry.rs::tests::{list_parts_are_disjoint_and_contained, mock_list_heights, preview_changes_side_at_130}` |
| LIST-2 | A visible list includes the selection after resize, without changing the query or selected item. | `test`: `strop-engine/src/editor/prepare/picker_tests.rs::selection_survives_resize_and_scroll`; `strop-view/src/frame_tests.rs::search_keeps_outer_geometry_and_recovers_active_field_after_tiny_resize` |
| LIST-3 | Replacing a query clears stale hits without announcing no matches before the search settles. | `test`: `strop-view/src/frame_tests.rs::respawn_never_renders_stale_rows` |
| LIST-4 | A click selects the logical row painted at that cell. | `test`: `strop-view/src/picker/rows/tests.rs::the_painted_search_lines_are_the_ones_a_click_reads`, `strop/tests/terminal_editor/mouse.rs::a_click_selects_the_painted_picker_row` |
| LIST-5 | With never paints an excluded hit, an empty field or ambiguous search evidence as an edit. | `test`: `strop-view/src/picker/workspace_tests/paired_ink.rs`, `strop-view/src/picker/rows/tests.rs` |
| LIST-6 | Diagnostics keep the message first and the selected source below when it fits, never previewing a local twin of a remote document. | `test`: `strop-view/src/picker/rows/tests.rs`, `strop-engine/src/editor/prepare/picker_tests.rs::diagnostics_preview_below_or_dock`, `strop-engine/src/editor/lsp/tests/remote.rs::remote_diagnostics_never_alias_local_paths` |
