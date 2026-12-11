# The edit transaction

## Purpose

There is exactly one function through which a document's text changes. It takes a change stated against a base revision, validates all of it before touching anything, applies it, moves every position holder, and returns the new revision with the map that moved them. Nothing else can mutate a buffer.

Counted on `main` at `51adeb18`, production code only: text changes enter through 63 `buf_mut()` leases, 29 `doc_mut()` leases, 20 `Editor::apply` batches, 9 `replace_system` calls, 11 `system_edit()` calls and 3 history moves. This spec is the contract that #496 and #497 replace them with.

## Code

| Layer | Target | Today |
|---|---|---|
| kernel | `strop-kernel::editmap` (batch admission, position maps; proved) and `strop-kernel::edit` (byte semantics, journal; #510) | `editmap.rs`; `edit` does not exist |
| core | `strop-core::buffer::Buffer::commit`: the one site that mutates the rope | `buffer/mutation.rs`: `prepare_replacements` `:169`, `apply_prepared` `:219`, `replace_validated` `:255`, `UserEdit` `:338`, `SystemEdit` `:370`, `replace_rope` `:412`, `move_history` `:472` |
| engine | `strop-engine::editor::transact`: `Editor::transact`, the only caller of `Buffer::commit` | `editor/transact.rs`: `apply` `:32`, `replace_system` `:67`, `sync_document_positions` `:124`; the leases in `transact/capability.rs` |

## Interface

```rust
// strop-core::buffer
pub struct Replacement { pub range: Range, pub text: String }   // range in bytes of the base revision

pub enum Change {
    /// Replacements that all address the same base text. Delete plus insert is one replacement.
    Batch(Vec<Replacement>),
    /// A whole new text built off the reducer thread (reload, terminal projection, folder
    /// refresh), with the correspondence from old positions to new ones as data.
    Snapshot { text: ropey::Rope, map: SnapshotMap },
    /// Undo, redo or a jump: the edits come from the document's history (history.md).
    Travel(Travel),
}
pub enum Travel { Undo, Redo, Jump(RevisionId) }

pub enum SnapshotMap {
    /// The same row and column, clamped to the row's content and to a character boundary.
    SameLine,
    /// Listed old rows go to the given new rows; the others behave as `SameLine`.
    Lines(Vec<(usize, usize)>),          // sorted by old row
    /// Bytes were dropped at the front: `p` goes to `p - dropped`, clamped to `0..=len`.
    DroppedPrefix { dropped: u64 },
}

pub enum Origin<'s> {
    User(&'s Step),      // a key, an ex command, a put, `.`, a macro, a completion or snippet accept
    Service(&'s Step),   // an applied change plan: language-server edit, format, rename, project replace, hunk discard
    History,             // undo, redo, jump: replays recorded edits
    Generated,           // text the editor owns: surfaces, collection views, output, the stdin stream, the terminal
    Reload,              // the file's content was read again: watcher reload, `:e!`
}

pub struct Committed { pub revision: BufferRevision, pub map: EditMap }

/// What every holder is moved through. Entries are in application order (a batch is applied
/// back to front, so its entries descend), each in the coordinates that edit addressed.
pub struct EditMap { pub base: BufferRevision, pub edits: Vec<Applied>, pub snapshot: Option<SnapshotMap> }
pub struct Applied {
    pub start: usize, pub old_end: usize, pub new_end: usize,            // bytes: the kernel's extent
    pub start_row: usize, pub old_end_row: usize, pub new_end_row: usize,
    pub starts_line: bool,       // `start` is column 0 of its row
    pub ends_in_break: bool,     // the inserted text ends with a line break
}

// strop-engine::editor::transact
impl Editor {
    pub(crate) fn transact(&mut self, doc: DocumentId, base: BufferRevision,
                           change: Change, origin: Origin<'_>) -> Result<Committed, TransactError>;
}
```

`Step` and `RevisionId` are defined in [history.md](history.md). `EditMap::is_empty()` means nothing changed. `Committed` is returned by value: there is no journal left in the buffer for someone to drain later.

## Rules

**The order inside `transact`.** Each step either refuses with nothing changed or cannot fail.

1. The document exists (`NoDocument`).
2. A `Batch` loses its no-op replacements (empty range and empty text). An empty batch returns `Committed { revision: base, map: empty }`.
3. If the document is a collection view, the view admits the whole batch or none of it (`Excerpt`).
4. The origin's policy is checked: read-only (`ReadOnly`), then the base revision (`StaleRevision`).
5. The batch is validated: every range is ordered, in bounds and on character boundaries (`InvalidRange`); sorted by start, no two start at the same offset and none reaches into the next (`Overlap`). This is `strop_kernel::editmap::validate_batch`.
6. The revision has room for one step per replacement (`RevisionExhausted`).
7. Commit: for a recording origin the removed and inserted text is recorded in the step; the replacements are applied to the rope back to front; the revision advances.
8. Remap: every position holder of the document moves through the `EditMap` ([positions.md](positions.md)).
9. Notify, in this fixed order: collections (a source edit refreshes its views; a view edit is written to its sources), analysis, completion. The list is closed; it is not a registration interface. An observer may transact on another document and never on this one.

**What an origin decides.** One row per variant; no flag outside this table changes how an edit is applied.

| Origin | Read-only document | History | Sets `dirty` | Typical base |
|---|---|---|---|---|
| `User` | refused | recorded in the step | yes | the current revision |
| `Service` | refused | recorded in the step | yes | the revision the plan was computed against |
| `History` | refused | not recorded: it is the walk | `dirty` is "the position is not the saved one" | the current revision |
| `Generated` | allowed | not recorded; a `Snapshot` or a replacement of the whole text forgets the history | no | the current revision |
| `Reload` | allowed | forgotten | no: the text is the file's | the revision the read was started for |

**Revisions.** A document's revision only grows and is never reused. A commit of n effective replacements advances it by exactly n; a `Snapshot` advances it by one; a `Travel` by the number of recorded edits it replays. The revision is not the undo position: undo moves the text back and the revision forward.

**Base revision.** Every change names the revision it was computed against, whatever its origin. A change whose base is not the document's current revision is refused. A caller that computed its replacements in the same event passes the current revision; a result that comes back from a worker passes the revision its ticket names.

**Atomicity.** For one document a change applies completely or not at all. A refusal changes no text, revision, history, `dirty` flag or holder. Atomic change across several documents is not provided: a change plan that touches several files is one transaction per file, grouped for undo by the plan's record (`editor/changes/mod.rs:61`).

**What a validated batch is.** After step 2 and sorting by `(start, end)`: starts strictly ascend, every range is inside the base text and on character boundaries, and `end[i] <= start[i+1]`. Such a batch can be applied back to front with every replacement still addressing its original coordinates. Two insertions at the same offset are one replacement; the caller concatenates them.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `EDIT-1` | A document's rope is mutated at one site, called only from `Buffer::commit`. The terminal projection builds a rope of its own off the buffer (`strop-terminal/src/projection.rs:51,92,94,125`) and publishes it as a `Snapshot` | `gate`: tauten ban on `ropey::Rope::insert` and `remove` (TAU-A000, `[[workspace.metadata.tauten.ban]]`). The eight call sites (the one in `Buffer::replace_validated`, the two in `history/validate.rs` that replay onto a scratch rope, and the four in `strop-terminal/src/projection.rs`) are accepted by `tauten-baseline.json` until tauten supports an exception that holds in test builds and in plain clippy (tauten-dev/tauten#142); no new site may be added |
| `EDIT-2` | No code outside `editor/transact` can obtain `&mut Buffer` | `type`: the lease `DocumentEdit` has no `DerefMut` and `Document::buf` is private (reads go through `buf()`, everything but text through `meta()`), so only `transact` reaches `text_mut`; `gate`: `.github/scripts/edit-gate.py` (`EDIT-1` gate) fails any direct buffer write outside `transact`, `transact/capability.rs` and the picker's own line editor; `grep "buf_mut()"` is empty |
| `EDIT-3` | A refused change changes nothing: text, revision, history, `dirty` and every holder are as before | `test`: `transaction_conformance.rs::rejected_batches_change_nothing`, `::editor_apply_refuses_dead_and_stale_without_side_effects`, `transact/tests.rs::a_refused_change_moves_no_holder_and_records_nothing`; every origin planned #497 step 6 |
| `EDIT-4` | A change whose base is not the current revision is refused, for every origin | `test`: `transaction_conformance.rs::prepared_batches_are_bound_to_their_buffer_and_revision` (`User`); `transaction_conformance/spine.rs` (`History`: a stale base for an undo, redo or jump is refused, and a batch under `History` or a move under `User` is `TransactError::Origin`); `Generated` planned #497 step 4 |
| `EDIT-5` | An accepted batch is strictly ascending, in bounds and non-overlapping, and each refusal names a real defect | `lean`: `validate_batch_spec` (`proofs/Kernel/EditMap.lean`) |
| `EDIT-6` | Applying a validated batch back to front gives the base text with every range replaced at once: `t[..s0] x0 t[e0..s1] x1 … t[e(n-1)..]` | `lean`: planned #510; `test`: `transaction_conformance.rs::a_valid_batch_replaces_every_range_at_once_and_maps_the_bytes_outside_them` (the text against the `t[..s0] x0 t[e0..s1] x1 ...` oracle over generated multi-replacement batches), `::batch_oracle_generated_streams_match_the_contract` |
| `EDIT-7` | A byte outside every replaced range is at `map(p)` afterwards, unchanged, where `map` is `map_through_edits` over the returned entries | `lean`: planned #510 (composition already proved: `map_through_edits_composition`); `test`: `transaction_conformance.rs::a_valid_batch_replaces_every_range_at_once_and_maps_the_bytes_outside_them` (every byte outside the replaced ranges, through `map_through_edits` over the journal) |
| `EDIT-8` | The returned map has one entry per replacement applied, in application order, with `new_end = start + len(text)` | `lean`: planned #510; `test`: `transaction_conformance.rs::a_valid_batch_replaces_every_range_at_once_and_maps_the_bytes_outside_them` (entry count, order and extents), `::batch_oracle_generated_streams_match_the_contract` (the journal against the model's entries) |
| `EDIT-9` | A commit of n effective replacements advances the revision by exactly n, and by nothing on refusal | `test`: `transaction_conformance.rs::batch_oracle_generated_streams_match_the_contract` |
| `EDIT-10` | When `transact` returns, every holder of the document is at the new revision: no code observes new text with old positions | `test`: `transact/tests.rs::a_holder_is_moved_by_the_time_apply_returns` and the holders of `editor/holders.rs` (`POS-2`); `type` once `EDIT-2` holds |
| `EDIT-11` | `User`, `Service` and `History` changes on a read-only document are refused, read-only before stale; `Generated` and `Reload` never set `dirty` or record history | `test`: `transaction_conformance/traces.rs::readonly_delivery_refused_before_freshness` and `editor/tests/undo_tests.rs::readonly_buffers_refuse_undo` for the refusals; the rest planned #497 step 4 |
| `EDIT-12` | Every edit family (typing, operators and puts, ex commands, service and generated edits, history moves) is driven by the conformance model | `test`: the model drives every origin (`transaction_conformance/spine.rs`: batch, undo, redo, jump, generate, snapshot, snapshot as user); the per-family drive is still planned #497 step 6 |

`EDIT-6` to `EDIT-8` are the sentences #510 proves. Its fourth statement, that the recorded undo restores the removed bytes, is `HIST-3` in [history.md](history.md).

## Errors

```rust
pub enum EditError {                    // strop-core, unchanged (buffer/mutation.rs:36)
    ReadOnly, InvalidRange, Overlap, WrongBuffer,
    StaleRevision { expected: BufferRevision, found: BufferRevision },
    RevisionExhausted,
}
pub enum TransactError {                // strop-engine; today TransactError (editor/transact.rs:17)
    NoDocument,
    Edit(EditError),
    Excerpt(ExcerptRefusal),            // a collection view refused the batch
    Step,                               // the step belongs to another document
}
```

`transact` returns the error; it does not write the message line. The caller reports it. **today:** `BufferEdit::insert` and `delete` return `bool` and `String` and write `Editor.message` themselves (`transact/capability.rs:71-126`).

## Migration

**today:** three admission styles and a journal drained on `Drop`.

| Today | Where | Becomes | Issue |
|---|---|---|---|
| `buf_mut()` lease, then `UserEdit::insert`/`delete`/`replace`, no base check | `editor/document/mod.rs:306`; 63 sites in 23 files | `transact(.., Change::Batch, Origin::User(step))` | #497 steps 1 to 3 |
| `doc_mut(id)` lease with `DerefMut<Target = Document>` | `editor/document/mod.rs:351`; 29 sites in 21 files | reads use `doc(id)`; writes use `transact` | #497 steps 2 to 4 |
| `Editor::apply(doc, base, ChangeSet { edits, undo_open })` | `editor/transact.rs:32`; 20 sites in 16 files | `transact`; `undo_open` is the step (D-010) | #497 steps 1 to 4 |
| `replace_system`, `system_edit().replace`/`replace_all` | `editor/transact.rs:67`; `buffer/mutation.rs:374,395` | `Origin::Generated` | #497 step 4 |
| `DocumentEdit::replace_snapshot(rope, closure)` | `transact/capability.rs:28`; callers `document/snapshot.rs:109`, `terminal/lifecycle.rs:329` | `Change::Snapshot` with `SnapshotMap::Lines`/`SameLine` and `DroppedPrefix` | #497 step 4 |
| `Buffer::undo`/`redo`/`restore_revision` through a lease | `buffer/mutation.rs:447-455`; `editor/undo.rs:79,131,203` | `Change::Travel`, `Origin::History` | #497 step 2 |
| The journal `Buffer.changes`, drained by `sync_document` when the lease drops | `buffer/mutation.rs:99,329`; `transact/capability.rs:57-61`; `editor/transact.rs:118` | `Committed.map`, consumed inside `transact` (step 8) | #495, then #497 |
| `map_active = false`: the command's own pane is skipped by the remap | `transact/capability.rs:68`, `editor/transact.rs:225` | removed (D-009): a converted site computes its landing before the edit or from the map | #497, per family |
| The prompt is cancelled inside `apply` when its origin pane shows the document | `editor/transact.rs:53-59` | a holder with the rule "dropped by any edit" ([positions.md](positions.md)) | #495 |

Order: #495 (the registry is called from `sync_document`, behaviour unchanged), #496 (`Step`), then #497's families. Where a site computes its edit from the live buffer in several stages, it builds the batch first and transacts once. Each pull request removes the old route for the family it converts; #497 step 5 removes `DerefMut` from the lease and deletes `UserEdit`, `SystemEdit`, `ChangeSet`, `PreparedReplacements` and `Buffer::changes`.

The kernel step (#510) can land before or after: `Buffer::commit` calls `strop_kernel::edit` for the geometry it computes inline today (`buffer/mutation.rs:258-274`).

## Out of scope

Atomic edits across several documents. A proved text store (decision F8: Ropey is trusted and checked by a differential test). Changing what any command does to the text or where its cursor lands. The effect of an edit on language servers, syntax and Git gutters beyond the notification in rule 9.
