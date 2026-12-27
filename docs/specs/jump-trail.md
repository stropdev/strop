# Jump trail

`Space j` and `:jumps` show the active pane's jump history, newest first. A row tells how far the same place is by `Ctrl-O` (back) or `Ctrl-I` (ahead). This is the [#1055](../rfcs/2026-12-25-next-release-design/cards-round-two.md#1055-jump-list) part of [A3](../rfcs/2026-12-25-next-release-design/shared.md#a3-one-row-model-for-files-buffers-terminals-and-places).

## Code and interface

`strop-engine::editor::jumps` owns the indexed walk, view restoration, closed file targets and [notices](notices.md). `editor::picker` builds, previews and accepts the rows. `strop-picker` keeps the presentation alongside the immutable catalog, indexed by `row.item` even after filtering:

```rust
pub struct JumpRow {
    pub lead: String,    // here, N back or N ahead
    pub name: String,    // basename or buffer name; keep remote authority
    pub folder: String,  // workspace-relative with trailing slash, or empty
    pub line: usize,     // one-based
    pub excerpt: String,
}
impl Picker {
    pub fn jumps(rows: impl IntoIterator<Item = (Item, JumpRow)>) -> Self;
    pub fn jump_row(&self, item: usize) -> Option<&JumpRow>;
}
```

`Payload::Jump` keeps the document ID and byte offset. Free text ranks the label, line and excerpt (`Item.text` is `label:line  excerpt`); path filters use `facts.path`, content filters just the excerpt (`facts.subject` in bytes). Leads are not searchable. In narrow lists the excerpt gives way before the name.

## Rules

- The per-pane [Vim history](../rfcs/2026-11-05-vim-jump-history-and-quiet-feedback.md) holds at most 100 records. A new jump records the origin, replacing its document line, without truncating newer history. Only the first backward step from below the newest entry snapshots the live position. The list anticipates that same replacement and cap without mutating history. Traversal restores the full stored view, ahead of any [remembered buffer view](positions.md#switching-buffers-d-054).
- `here` is the live cursor, once, in the current index's slot or above the newest stored origin. Small motions do not add jumps. Distances count actual traversable steps, skipping dead non-files. Do not show the same document and byte twice, and do not merge different offsets merely because edits brought them onto one line. Start on `1 back` when available, otherwise `here`.
- Enter is a new jump, not a history traversal; `Ctrl-O` can return to the origin. [Split rules](list-actions.md) apply. Closing a local or remote file retains its absolute target and line and byte column only for entries still in the trail, not a pane's remembered view or a copy of discarded text. A subsequent open rebinds those entries, clamped to the new text. Project sessions still save only eligible open buffers.
- A traversal notice uses `EchoKind::Trail`: distance back from newest, basename and actual line, and steps remaining (`2 back · open.rs:40 · 8 older`), or the symmetric `ahead` from oldest and `newer`. At the ends say `oldest` or `newest`. Offer the opposite key and `space j list`. One counted command and repeated keys at the same landing agree.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| PLACE-1 | Each place occurs at most once and exactly one row is `here`. | `test`: `editor::picker::tests::jumps::place_1_generated_walks_have_one_live_place_and_no_duplicates`, `search_repeat_three_back_one_ahead_lists_here_once`; conformance `jump-trail.strop` |
| PLACE-2 | Enter on a row lands at the document and byte reached by its displayed number of steps from `here`. | `test`: `editor::picker::tests::jumps::place_2_enter_matches_each_displayed_distance_in_both_directions`; conformance `jump-count.strop` |
| TRAIL-1 | Reopening a closed file changes neither pane nor trail on stale, cancelled or failed work. | `test`: `editor::jumps::closed_tests` |
| TRAIL-2 | Repeated and counted traversals report the same depth and landing. | `test`: `editor::jumps::tests::counted_and_repeated_traversals_report_the_same_depth_and_landing` |

## Errors

A closed file uses ordinary asynchronous open admission with the original filesystem and endpoint, never a label or a new file. A missing file, directory or failed read reports the open error; stale results have no authority. A failed split creates no pane. A closed non-file cannot be reopened and is skipped.
