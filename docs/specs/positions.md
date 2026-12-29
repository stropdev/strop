# Position holders

## Purpose

A **holder** is anything that remembers a place in a document's text for longer than one command: a selection, a mark, a jump record, an excerpt's span. After every committed change, one registry moves every holder of that document through the change's `EditMap`, each by a rule chosen from a closed list. A holder that the registry does not know cannot exist, so none can be forgotten.

## Code

| Layer | Target | Today |
|---|---|---|
| kernel | `strop-kernel::editmap` (points and spans; proved) and `strop-kernel::anchors` (marks, line marks, line sets, fragile spans; #512) | `editmap.rs`, `anchors.rs` (`Rule`, `map_mark`, `map_line_mark`, `map_line_entry`, `map_fragile_span`, `map_view_counters`, `original_position`) |
| engine | `strop-engine::editor::holders`: the registry, called once from `transact` | `remap` (`editor/holders.rs:71`), called once per change by `settle` (`editor/transact.rs:557`) from every `transact` write; `map_navigation_records` (`editor/jumps.rs:49`); some holders are still also moved by the command that edits (see Migration) |

## Interface

```rust
// strop-kernel::anchors (new in #512; `Point` and the spans are today's editmap functions)
pub enum Rule {
    Point,                        // editmap::map_position
    Span { grow_at_end: bool },   // editmap::map_span
    ClosedSpan,                   // editmap::map_span_closed
    FragileSpan,                  // dropped when an edit overlaps it, else two Points
    Mark,                         // a Point that goes with its line
    LineMark,                     // (row, column): the row follows lines, the column stays
    LineSet,                      // whole lines; one is dropped when its first byte goes
    Dropped,                      // any edit of the document ends the holder
}

// strop-engine::editor::holders
impl Editor {
    /// Move every holder of `doc` through `map`. Called by `transact` and by nothing else.
    fn remap(&mut self, doc: DocumentId, map: &EditMap);
}
```

As landed, `map` is the buffer's journal entries for the change (`Committed.changes`, see [edit.md](edit.md)), turned into `holders::Applied` by `remap` itself: `remap(editor, id, &applied, &changes, &position_through)` (`editor/holders.rs:71`), with `position_through` chosen by `Positions` (journal fold, `SnapshotMap`, or a collection view's rule).

`remap` destructures the state it walks without `..`. A new field does not compile until `remap` says which rule it follows or that it holds no position. A holder stores its positions next to the `DocumentId` they refer to.

## Rules

Each rule is stated for one applied edit that replaced `start..old_end` with text ending at `new_end`. A map with several entries applies them in order, each in the coordinates it addressed. Over the entries of a validated batch this equals classifying the position once against the base text (`map_through_edits_composition`).

| Rule | In words | Affinity |
|---|---|---|
| `Point` | Before the edit: stays. At or after `old_end`: shifts by the edit's length change. Inside the replaced range: goes to `start` | right: text inserted at the point lands before it |
| `Span { grow_at_end }` | The start is a point with left affinity, so text inserted at the start lands inside. An end inside or at the end of the replaced range takes the whole replacement in. Text inserted exactly at the end is inside only when `grow_at_end` | start left; end by the flag |
| `ClosedSpan` | The start is a `Point`. The end follows the last byte of the span, so text typed right after it stays outside; an empty span stays empty | start right; end left |
| `FragileSpan` | If the edit overlaps the span (`start < span_end` and `old_end > span_start`), the span is dropped. Otherwise both ends move as `Point`s | right |
| `Mark` | A `Point`, except that an edit which deletes the mark's whole line removes the mark | right |
| `LineMark` | The row moves with lines inserted and deleted above it; a row inside a deleted range goes to the row where the range began. The column never changes and is clamped to the line when read | none: it is not a byte |
| `LineSet` | Lines after the edit shift. A line whose first byte the edit removed, or which the edit joined to the line above, is dropped. The others measure their end again | per line |
| `Dropped` | The holder is discarded, and its owner is told | none |

Through a `Change::Snapshot` there are no entries: `Point`, `Mark` and both ends of every span go through the `SnapshotMap`; a `LineMark`'s row goes through it; `FragileSpan`, `LineSet` and `Dropped` holders are dropped.

A selection set is merged after every remap, so cursors that met are one cursor (`strop_kernel::selections::merge`).

## Holders

Every holder, as inventoried at `51adeb18` (the "today: moved at" column is that inventory). "In sync" means `remap`, run by `settle` inside `transact`; anything else was one of the sites the registry absorbs.

| Holder | Declared at | Rule | today: moved at |
|---|---|---|---|
| Selections of every pane, in the current tab and in parked tabs | `editor/panes/mod.rs:34`, `editor/tabs/mod.rs:30` | `Point` per endpoint, then merge | in sync `:224-234`; also `cursor.rs:216`, `structural_indent.rs:451`, `collections/view_positions.rs:95` |
| Marks `a` to `z` | `editor/mod.rs:210` | `Mark` | in sync `:195-208` |
| Last Visual area (`gv`, `'<`, `'>`), last insert position (`gi`, `'^`) | `editor/mod.rs:218,220`; `visual/mod.rs:25`; `cursor.rs:12` | `LineMark` | in sync `:211-223`, only when the edited document is the current one |
| Remembered buffer views (D-054): each pane's 64 most recently left documents and each document's last view | `Pane.seen`, `Document.last_view` | `Point` for the caret, anchor, extra selections and top line's start byte | `map_navigation_records`, including parked tabs |
| Jump records: caret, anchor, extra selections, first visible line | `editor/jumps.rs:34` in `panes/mod.rs:43` | `Point` each (the visible line is stored as its start byte) | `jumps.rs:49-88` from sync `:141` |
| Return points of surface, output, help, remote and folder documents | `editor/document/surfaces.rs`, `document/directory.rs:28` | `Point` each | same |
| The search origin of the picker and of the retained search | `editor/picker/search.rs:20` | `Point` each | same |
| Saved folder views | `editor/directory/mod.rs:25` | `Point` each | same |
| A pane's first visible line | `editor/panes/mod.rs:35` | `LineMark` (row only) | not moved, only clamped at `prepare.rs:268`; moved by hand at `document/snapshot.rs:91-131` |
| Excerpt source span | `editor/collections/mod.rs:50-51` | `Span { grow_at_end }`: true when the view wrote the edit or the edit does not start a line | in sync `:249-261` |
| Excerpt hit anchors | `collections/mod.rs:55` | `Point` | in sync `:241-243` |
| Excerpt match spans | `collections/mod.rs:65` | `FragileSpan` | in sync `:263-272` |
| Excerpt geometry inside the view document, and the view's row counters | `collections/mod.rs:57-62,99` | `Span { grow_at_end: true }`; counters shift by the edit's row change | in `remap`, while a projected splice lands (`Collection::projecting`) |
| `:g` lines still to visit | `editor/ex/global.rs:34` | `LineSet` | `ex/global.rs:83-175` from sync `:283` |
| Snippet tab stops | `editor/snippet.rs:20` | `Point` per end | `snippet.rs:117` from `cursor.rs:219`, `structural_indent.rs:454`, `snippet.rs:208`; not in sync |
| Symbol scopes (the breadcrumb index) | `editor/symbols/scope.rs:44-53` | `ClosedSpan`; the index is dropped on a revision gap or past its work bound | `symbols/scope.rs:222-253` |
| Word-completion journal windows | `editor/completion/words/journal.rs:31` | `Span { grow_at_end: true }`, merged; reset on a gap | `words/journal.rs:72-150` |
| Interim syntax spans and indent rails | `editor/analysis/presentation.rs:35-47` | spans lose the replaced bytes (`strop_kernel::intervals::project`); rails are a `LineSet` | `analysis/presentation.rs:130,318` from sync `:284` |
| Folder-draft rows | `editor/filesystem/draft/mod.rs:100` | rows spliced by each edit's row change | `filesystem/draft/geometry.rs:3-70` from sync `:130` |
| Block insert rows and home cell | `editor/block.rs:10,17` | `LineMark` | not moved |
| Where this Insert's typing began (`Ctrl-W`, `Ctrl-U` stop there) | `editor/insert/keys.rs:18` | `Point` | not moved, clamped when read |
| The cursor `Q` planted | `editor/selecting.rs:32` | `Point` | not moved |
| The prompt's origin pane; an occurrence session; a `:s///c` session; an open undo browser | `editor/cmdline/mod.rs:28`, `occurrence.rs`, `ex/substitute/confirm.rs`, `undo.rs:13` | `Dropped` on an edit they did not make | each checks a revision or is cancelled in `apply` (`transact.rs:53-59`) |

The change list (`g;`, `g,`, `` `. ``) is not a holder: it is read from the history's nodes ([history.md](history.md)). **today:** it returns the recorded offsets unmoved by later steps (`history.rs:371-384`), and `` `. `` reads the oldest entry of a newest-first list (`cursor.rs:338`).

## Switching buffers (D-054)

A switch without a destination restores the pane's previous selection and scroll for the document, then the document's last view, then the beginning. The active view of a closing pane remains available to other panes. A same-buffer switch leaves its view alone. Explicit line, search, jump and language-server targets win. Directories and terminals retain their own view rules. Closing a document removes its places from all panes.

| ID | Statement | Held by |
|---|---|---|
| `SEEN-1` | Every remembered offset stays within its buffer on a character boundary through edits and reloads | `test`: `editor::places::tests` |
| `SEEN-2` | A switch back without an explicit target restores selection and scroll | `test`: `editor::places::tests`, conformance scenarios |
| `SEEN-3` | An explicit destination overrides the remembered view | `test`: `:e +N`, jump and LSP navigation tests |

## Derived state

These hold positions computed from one revision of the text. They are keyed by that revision and dropped or rebuilt when it changes; they are not remapped and are not holders: diagnostics (`editor/diagnostics.rs:48,75`), blame gutters, the hunk snapshot and [pending hunk command](git-hunks.md), held Git line maps, completion targets, change plans and pending code actions, resolution keys, the analysis cache, the bracket-pair match, the symbol store, language-server request stamps, collection build hits, the retained search's rows. The line-layout cache keeps the lines before an edit and drops the rest (`strop-core/src/buffer/layout_cache.rs:89`). The syntax tree is edited through the same entries (`strop-syntax/src/lib.rs:209-238`) and dropped on a revision gap.

A new cache follows this pattern. Remapping is for places the user chose.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `POS-1` | Every holder is moved by `remap`, and nothing else moves a holder | `type`: `remap` destructures `Editor` without `..`, so a new field fails to compile until it is moved or declared not to hold a position (`editor/holders.rs::remap`); `test`: `holders.rs::only_remap_and_the_listed_sites_move_holders` (the reachability test; the listed sites only shrink); `test`: `editor/holders_model.rs` (random holders and edit batches against a reference over plain offsets) |
| `POS-2` | Every holder names the document its positions refer to, and is moved only by that document's edits | `test`: `editor/holders.rs::a_holder_moves_with_its_own_documents_edits_and_no_other` (a mark, a Visual area, an Insert caret and jump records of A do not move when B is edited, and do when A is); `test`: `editor/holders_model.rs` (random holders and edit batches against a reference over plain offsets) |
| `POS-3` | A `Point` follows its byte: outside every replaced range it is at the same byte afterwards; inside one it is at the range's start; it never leaves the text, and two points keep their order | `lean`: `map_position_spec`, `mapSpec_monotone`, `mapSpec_in_bounds`, `map_through_edits_monotone`; the byte half planned #510 (`EDIT-7`) |
| `POS-4` | A `Span` stays ordered and inside the text; an edit inside it changes its length by the edit's length change, and an edit outside it does not; text at its end joins it only when the holder says so | `lean`: `map_span_spec`, `map_span_keeps_order`, `map_span_closed_spec`, `map_span_closed_keeps_order`. A test would restate the theorem: the proof covers every input and the engine calls `strop_kernel::editmap::map_span` and nothing else for a span, so no test is added |
| `POS-5` | A `Mark` follows its byte, collapses to the start of a replaced range, and is removed with a wholly deleted line and in no other case | `lean`: `map_mark_spec` (`proofs/Kernel/Anchors.lean`); `test`: `editor/tests/keys_tests.rs::a_mark_follows_its_text`, `::a_mark_on_a_deleted_line_is_not_set_any_more`; the Neovim comparison's mark cases |
| `POS-6` | A `LineMark` is on the same line of text after lines are inserted or deleted above it, including a line inserted at column 0 of its own row | `lean`: `map_line_mark_spec` (`proofs/Kernel/Anchors.lean`); `test`: `crates/strop/tests/differential/hand.rs` (the #454 witnesses), `editor/tests/keybinds_tests.rs::gv_reselects_and_gi_reinserts` |
| `POS-7` | A `LineSet` visits exactly the lines that still begin where a marked line began; a line deleted or joined away is not visited | `lean`: `map_line_entry_spec` (`proofs/Kernel/Anchors.lean`); `test`: the `:g` cases of the Neovim comparison (`differential/ex.rs`) |
| `POS-8` | A `FragileSpan` that survives covers the same bytes as before | `lean`: `map_fragile_span_spec`, `map_fragile_span_preserves_length` (`proofs/Kernel/Anchors.lean`) |
| `POS-9` | The row counters of a collection view equal the rows of its excerpts after every edit | `lean`: `map_view_counters_spec` (`proofs/Kernel/Anchors.lean`); `test`: the collection goldens |
| `POS-10` | After any change a selection set is sorted, disjoint and in bounds, and its primary is one of its members | `lean`: `merge_sorted`, `merge_apart`, `merge_covers`, `merge_primary`, `remap_after_inserts_spec` |
| `POS-11` | A holder with the rule `Dropped` is never read after an edit it did not make | `test`: `editor/holders.rs::a_prompt_a_confirmation_and_an_occurrence_session_end_with_a_foreign_edit` |
| `POS-12` | The word-completion journal's original positions invert its windows: a position outside every window maps back to the byte it came from | `lean`: `original_position_spec`, `original_position_inverts_outside` (`proofs/Kernel/Anchors.lean`) |

`POS-5` to `POS-9` and `POS-12` are the sentences #512 proves; `POS-10` is #513's.

## Migration

**today:** where the code does not yet follow the table. Each is closed by #495 unless another issue is named. A fix that changes what a user sees lands as its own small pull request with a Neovim comparison case, before the registry absorbs the site, as #454 did.

| Gap | Where | Becomes |
|---|---|---|
| The hand-written list in `sync_document_positions`, and `map_navigation_records` | done: `holders::remap` (`editor/holders.rs:71`) is the body, run by `settle` (`editor/transact.rs:557`) after each write; `jumps.rs:49` | landed in #627 (#495), `settle` in #853 |
| Selections and snippet stops are also moved by the command that edits | `cursor.rs:198-221`, `structural_indent.rs:410-456`, `snippet.rs:203-210` | `remap` moves them; the command places its cursors afterwards (D-009). The indentation site's zero-width `Span` becomes `Point` plus an explicit landing |
| The collection rebuild publishes through `transact` as a `Change::Snapshot`; the view is a holder whose rule is its excerpt table (the old table, the source's journal, the new table), carried by `Collection::projecting` for the duration of the change. A view's own marks, jumps, selections and first line follow it, parked tabs included | `collections/view_positions.rs`, `transact.rs` (`commit_snapshot`) | done in #497 step 4; the first visible line of a pane is still read by the caller |
| A reload publishes one whole-file entry: excerpt spans use the entry and widen to the whole file, matches are dropped | `editor/transact.rs:307` (`commit_snapshot`), `Positions` `:137` | done: points go through the `SnapshotMap` (or a collection view's rule) as `Positions::Snapshot`/`Rule` (#853, #727) |
| `gv`, `gi`, snippet stops, block insert state, the Insert origin and the planted cursor carry no document | declarations above | each stores its `DocumentId` (`POS-2`) |
| A `LineMark` on the row where a whole line is inserted at column 0 stays on that row, so the mark is one line above its text | `cursor.rs:36-43` | fixed to `POS-6`, with a comparison case |
| A `Mark` is removed by any deletion that starts at column 0 and covers it, not only by a deletion of its whole line (`0dw` removes a mark inside the first word) | `editor/transact.rs:201` | fixed to `POS-5` before #512 states the theorem |
| `` `. `` goes to the oldest change, and the change list is not moved by later edits | `cursor.rs:338`, `history.rs:371-384` | the newest; positions mapped through later steps |
| A pane that is not active keeps its first visible line number when lines are added above | `panes/mod.rs:35` | `LineMark` |
| Block insert rows, the Insert origin, the planted cursor are not moved | `block.rs`, `insert/keys.rs:18`, `selecting.rs:32` | registered with the rules above |

Then #512 moves the rules that are still engine code into `strop-kernel::anchors`, one theorem and one mutant each: `Mark` (`transact.rs:196-208`), `LineMark` (`cursor.rs:36-43`), `LineSet` (`ex/global.rs:83-175`), `FragileSpan` (`transact.rs:263-272`), the view counters (`collections/updates.rs:46,48`) and the journal's inverse (`words/journal.rs:156-179`).

## Out of scope

Who owns language-server and analysis spans (they are listed here so that they are counted, and stay with their service). Changing any rule a user can observe beyond the gaps listed. Positions in the session file (guarded by a content hash; #503). Positions in other processes (a language server's view of the text).
