# The edit transaction

## Purpose

There is exactly one function through which a document's text changes. It takes a change stated against a base revision, validates all of it before touching anything, applies it, moves every position holder, and returns the new revision with the map that moved them. Nothing else can mutate a buffer.

Landed (#497, closed 2026-12-11): every production text change enters through `Editor::transact` (`Editor::apply`, `apply_meaning`, `step` and the Travel, Snapshot, Generated and Reload callers are thin wrappers over it). Before it, text entered through 63 `buf_mut()` leases, 29 `doc_mut()` leases, 20 `Editor::apply` batches, 9 `replace_system` calls, 11 `system_edit()` calls and 3 history moves (counted at `51adeb18`).

## Code

| Layer | Target | Landed |
|---|---|---|
| kernel | `strop-kernel::editmap` (batch admission, position maps; proved) and `strop-kernel::edit` (byte semantics, journal; #510) | `editmap.rs`; `edit` does not exist |
| core | `strop-core::buffer::Buffer::commit`: the one site that mutates the rope | `buffer/mutation.rs`: `admit_replacements` `:217` and `apply_replacements` `:243` (validate, then apply), `replace_validated` `:289`, `replace_rope` `:422`, `move_history` `:486`; `UserEdit` and `Buffer::edit()` are `test-support` only |
| engine | `strop-engine::editor::transact`: `Editor::transact`, the only caller of `Buffer::commit` | `editor/transact.rs`: `transact` `:255`, `commit_batch` `:202`, `commit_snapshot` `:307`, `travel` `:356`, `settle` `:557` (publishes the journal to every holder); the lease in `transact/capability.rs` is `#[cfg(test)]` only |

## Interface

```rust
// strop-core::buffer
pub struct Replacement { pub range: Range, pub text: String }   // range in bytes of the base revision

pub enum Change {
    /// Replacements that all address the same base text. Delete plus insert is one replacement.
    /// `undo_open` leaves the undo group open after the batch (the step holding it closes it).
    Batch { edits: Vec<Replacement>, undo_open: bool, intent: EditIntent },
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

pub struct Committed {
    pub revision: BufferRevision,
    pub moved: Option<Range>,        // the span a history move changed
    pub changes: Vec<Change>,        // the journal entries it published, in application order
}

/// What every holder is moved through: the buffer's journal entries (`strop_core::Change`), in
/// application order (a batch is applied back to front, so its entries descend), each in the
/// coordinates that edit addressed (`extent()` is `(start, old_end, new_end)` in bytes; the
/// entry also carries its points, so rows come with it). `holders::Applied` adds what the rules
/// need: `starts_line`, `ends_in_break`. A `Snapshot` has its own `SnapshotMap` instead
/// (`transact.rs` `Positions`).

// strop-engine::editor::transact
impl Editor {
    pub(crate) fn transact(&mut self, doc: DocumentId, base: BufferRevision,
                           change: Change, origin: Origin<'_>) -> Result<Committed, TransactError>;
}
```

`Step` and `RevisionId` are defined in [history.md](history.md). `changes.is_empty()` means nothing changed. `Committed` is returned by value and carries the journal: `settle` takes it from the buffer once (`Buffer::take_changes`), so there is no journal left in the buffer for someone to drain later.

## Rules

**The order inside `transact`.** Each step either refuses with nothing changed or cannot fail.

1. The document exists (`NoDocument`).
2. A `Batch` loses its no-op replacements (empty range and empty text). An empty batch returns `Committed { revision: base, moved: None, changes: [] }`.
3. If the document is a collection view, the view admits the whole batch or none of it (`Excerpt`).
4. The origin's policy is checked: read-only (`ReadOnly`), then the base revision (`StaleRevision`).
5. The batch is validated: every range is ordered, in bounds and on character boundaries (`InvalidRange`); sorted by start, no two start at the same offset and none reaches into the next (`Overlap`). This is `strop_kernel::editmap::validate_batch`.
6. The revision has room for one step per replacement (`RevisionExhausted`).
7. Commit: for a recording origin the removed and inserted text is recorded in the step; the replacements are applied to the rope back to front; the revision advances.
8. Remap: every position holder of the document moves through the journal (`settle`, [positions.md](positions.md)).
9. Notify, in this fixed order: collections (a source edit refreshes its views; a view edit is written to its sources), analysis, completion. The list is closed; it is not a registration interface. An observer may transact on another document and never on this one.

**Read-only dispatch (D-059).** `Binding::readonly` permits dispatch on a read-only current buffer. A row that directly edits that buffer or enters an editing mode requires write access. Navigation, selections, terminal launches, opening a picker and commands acting on other documents do not. Mixed grammar rows, aliases and macro playback defer to the operation they resolve or replay. A picker grants no write access: an action checks the actual target. Project replace may change writable targets from a read-only document.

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
| `EDIT-1` | A document's rope is mutated at one site, called only from `Buffer::commit`. The terminal projection builds a rope of its own off the buffer (`strop-terminal/src/projection.rs:51,92,94,125`) and publishes it as a `Snapshot` | `gate`: tauten ban on `ropey::Rope::insert` and `remove` in the core tier (TAU-A000, `[[workspace.metadata.tauten.ban]]`). The only calls are in `strop-rope-edit`, a kernel-tier crate the ban does not reach (an edge crate cannot be a dependency of core, TAU-T002) (tauten cannot scope a ban to one module, tauten-dev/tauten#142; the crate boundary is the scope, with no suppression). `.github/scripts/edit-gate.py` fails any mention of `strop_rope_edit` outside its two callers: `Buffer::replace_validated` and the history validation that replays onto a scratch rope (`history/validate.rs`). The four calls in `strop-terminal/src/projection.rs` stay in `tauten-baseline.json`; no new site may be added |
| `EDIT-2` | No code outside `editor/transact` can obtain `&mut Buffer` | `type`: `Document::buf` is private (reads go through `buf()`, everything but text through `meta()`) and `text_mut` is visible only inside `editor`; the mutation lease no longer exists in production (`DocumentEdit` is `#[cfg(test)]`, `transact.rs:2-6`), so only `transact` writes text; `gate`: `.github/scripts/edit-gate.py` (`EDIT-1` gate) fails any direct buffer write outside `transact`, `transact/capability.rs` (the test lease) and the picker's own line editor; `grep "buf_mut()"` is empty |
| `EDIT-3` | A refused change changes nothing: text, revision, history, `dirty` and every holder are as before | `test`: `transaction_conformance.rs::rejected_batches_change_nothing`, `::editor_apply_refuses_dead_and_stale_without_side_effects`, `transact/tests.rs::a_refused_change_moves_no_holder_and_records_nothing`; every origin planned #497 step 6 |
| `EDIT-4` | A change whose base is not the current revision is refused, for every origin | `test`: `transaction_conformance.rs::batches_are_bound_to_their_revision_and_write_authority` (`User`); `transaction_conformance/spine.rs` (`History`: a stale base for an undo, redo or jump is refused, and a batch under `History` or a move under `User` is `TransactError::Origin`); `Generated` planned #497 step 4 |
| `EDIT-5` | An accepted batch is strictly ascending, in bounds and non-overlapping, and each refusal names a real defect | `lean`: `validate_batch_spec` (`proofs/Kernel/EditMap.lean`) |
| `EDIT-6` | Applying a validated batch back to front gives the base text with every range replaced at once: `t[..s0] x0 t[e0..s1] x1 … t[e(n-1)..]` | `lean`: planned #510; `test`: `transaction_conformance.rs::a_valid_batch_replaces_every_range_at_once_and_maps_the_bytes_outside_them` (the text against the `t[..s0] x0 t[e0..s1] x1 ...` oracle over generated multi-replacement batches), `::batch_oracle_generated_streams_match_the_contract` |
| `EDIT-7` | A byte outside every replaced range is at `map(p)` afterwards, unchanged, where `map` is `map_through_edits` over the returned entries | `lean`: planned #510 (composition already proved: `map_through_edits_composition`); `test`: `transaction_conformance.rs::a_valid_batch_replaces_every_range_at_once_and_maps_the_bytes_outside_them` (every byte outside the replaced ranges, through `map_through_edits` over the journal) |
| `EDIT-8` | The returned map has one entry per replacement applied, in application order, with `new_end = start + len(text)` | `lean`: planned #510; `test`: `transaction_conformance.rs::a_valid_batch_replaces_every_range_at_once_and_maps_the_bytes_outside_them` (entry count, order and extents), `::batch_oracle_generated_streams_match_the_contract` (the journal against the model's entries) |
| `EDIT-9` | A commit of n effective replacements advances the revision by exactly n, and by nothing on refusal | `test`: `transaction_conformance.rs::batch_oracle_generated_streams_match_the_contract` |
| `EDIT-10` | When `transact` returns, every holder of the document is at the new revision: no code observes new text with old positions | `test`: `transact/tests.rs::a_holder_is_moved_by_the_time_apply_returns` and the holders of `editor/holders.rs` (`POS-2`); `type` once `EDIT-2` holds |
| `EDIT-11` | `User`, `Service` and `History` changes on a read-only document are refused, read-only before stale; `Generated` and `Reload` never set `dirty` or record history | `test`: `transaction_conformance/traces.rs::readonly_delivery_refused_before_freshness` and `editor/tests/undo_tests.rs::readonly_buffers_refuse_undo` for the refusals; the rest planned #497 step 4 |
| `EDIT-12` | Every edit family (typing, operators and puts, ex commands, service and generated edits, history moves) is driven by the conformance model | `test`: the model drives every origin (`transaction_conformance/spine.rs`: batch, undo, redo, jump, generate, snapshot, snapshot as user) and every family (`transaction_conformance/families.rs`: typing, operators, ex commands and service edits against a plain-text oracle, undo and redo round trips, and a replay of the real journal, `a_key_scripts_real_journal_replays_to_the_text_it_left`) |
| `EDIT-13` | Read-only dispatch admits non-editing commands without granting write access to a read-only target | `test`: `keymap/tests.rs::readonly_refusals_are_pinned_by_id`, `editor/tests/keybinds_tests.rs`, `editor/changes/tests.rs::readonly_code_action_is_refused_at_apply`, `editor/picker/replace.rs::readonly_origin_allows_replace_in_another_file`, conformance `terminal-readonly` |

`EDIT-6` to `EDIT-8` are the sentences #510 proves. Its fourth statement, that the recorded undo restores the removed bytes, is `HIST-3` in [history.md](history.md).

## Errors

```rust
pub enum EditError {                    // strop-core, unchanged (buffer/mutation.rs:36)
    ReadOnly, InvalidRange, Overlap, WrongBuffer,
    StaleRevision { expected: BufferRevision, found: BufferRevision },
    RevisionExhausted,
}
pub enum TransactError {                // strop-engine (editor/transact.rs:33)
    NoDocument,
    Edit(EditError),
    Excerpt(ExcerptRefusal),            // a collection view refused the batch
    Step,                               // the step belongs to another document
}
```

`transact` returns the error; it does not write the message line. The caller reports it. `BufferEdit` (which wrote `Editor.message` itself) is retired (#813).

## Migration

Done (#497, closed 2026-12-11). Each old route and what replaced it:

| Was | Became | Landed in |
|---|---|---|
| `buf_mut()` lease, then `UserEdit::insert`/`delete`/`replace`, no base check | `transact(.., Change::Batch, Origin::User(step))`; `UserEdit` and `Buffer::edit()` are `test-support` only | #772, #813, #826 |
| `doc_mut(id)` lease with `DerefMut<Target = Document>` | reads use `doc(id)`; writes use `transact`; the lease is `#[cfg(test)]` only (`transact/capability.rs`) | #772, #853 |
| `Editor::apply(doc, base, ChangeSet { edits, undo_open })` | `Change::Batch { edits, undo_open, intent }` (`transact.rs:75`); `apply(doc, base, edits, undo_open)`. `undo_open` stays a field of the batch: it decides whether the batch closes the undo group | #828, #835 |
| `replace_system`, `system_edit().replace`/`replace_all` | `Origin::Generated` and `Origin::Reload`; `SystemEdit` is deleted | #727, #796 |
| `DocumentEdit::replace_snapshot(rope, closure)` | `Change::Snapshot` with a `SnapshotMap`, or a collection view's rule (`Positions`, `transact.rs:137`) | #727, #783, #853 |
| `Buffer::undo`/`redo`/`restore_revision` through a lease | `Change::Travel`, `Origin::History` (`editor/undo.rs:85,143,219`) | #691, #725 |
| The journal `Buffer.changes`, drained by `sync_document` when the lease drops | taken once by `settle` (`Buffer::take_changes`) and returned in `Committed.changes`; `Buffer::changes()` is `test-support` only | #839, #853 |
| `PreparedReplacements` | `admit_replacements` (preview) and `apply_replacements` (validate against the buffer's own text, then apply) | #847 |
| `map_active = false`: the command's own pane is skipped by the remap | removed (D-009); a command that places its own cursors does so after the transaction (`apply_placed`) | #853 |
| `Document::buf` public | private; text only through `text_mut` inside `transact` | #772 |
| The prompt is cancelled inside `apply` when its origin pane shows the document | `commit_batch` cancels it once the batch is admitted and non-empty (`transact.rs`); a holder rule is still planned ([positions.md](positions.md)) | open |

The kernel step (#510) can land before or after: `Buffer::commit` will call `strop_kernel::edit` for the geometry it computes inline (`buffer/mutation.rs:258-274`).

## Out of scope

Atomic edits across several documents. A proved text store (decision F8: Ropey is trusted and checked by a differential test). Changing what any command does to the text or where its cursor lands. The effect of an edit on language servers, syntax and Git gutters beyond the notification in rule 9.
