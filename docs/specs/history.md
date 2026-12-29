# History: the undo tree and steps

## Purpose

Every document has an undo tree. A **step** groups the edits of one command, or of one Insert session, into one node of the tree. Undo walks to the parent, redo walks to the child last visited, and a jump goes to any node. Editing after an undo forks a branch and keeps the old one. This spec says what a step is, what opens and closes one, what the three moves guarantee, and what is persisted.

## Code

| Layer | Target | Today |
|---|---|---|
| kernel | `strop-kernel::history`: the tree walk over node indices (#511) | `crates/strop-kernel/src/history.rs` (`valid`, `commit`, `undo`, `redo`, `jump`) |
| core | `strop-core::history`: `History`, `Step`, the edit payloads, validation | `history.rs`, `history/validate.rs` |
| engine | `editor/transact` (steps), `editor/undo.rs` (the three commands and the undo browser) | `tx_begin`/`tx_commit` `editor/transact.rs:75,82`; `one_step` `editor/selecting.rs:226`; `compound_begin`/`compound_end` `editor/ex/global.rs:209,219` |

## Interface

```rust
// strop-core::history
pub struct RevisionId(u32);     // a node of the tree; 0 is the root: the text as loaded, or as last
                                // replaced by a Generated or Reload change

/// An open undo group on one document. Not Clone, not Copy; `close` consumes it.
#[must_use]
pub struct Step { /* the history it belongs to and the group's serial; private */ }

pub enum Closed {
    Committed(RevisionId),   // the outermost step closed and the group held edits: a new node
    Empty,                   // the outermost step closed and nothing was recorded: no node
    Joined,                  // an inner step closed: the group stays open
}

pub enum Distance {
    Here,
    Undos(usize),
    Redos(usize),
    Side,
}

pub struct RevisionRow {
    pub index: usize,
    pub parent: usize,
    pub depth: usize,
    pub distance: Distance,
    pub line: usize,
    pub summary: String,
    pub at: Option<u64>,
    pub is_current: bool,
    pub branches: bool,
}

pub fn age(now: u64, at: u64) -> String;

impl History {
    pub fn open_step(&mut self) -> Step;                               // opens a group, or joins the open one
    pub fn close_step(&mut self, step: Step, at: Option<u64>) -> Closed;
    pub fn committed_position(&self) -> Option<usize>;                 // None while an open group holds edits
    pub fn witness(&self) -> HistoryWitness;                           // constant size: node count, position, pending counts
    pub fn tree_rows(&self, text: &ropey::Rope) -> Vec<RevisionRow>;   // newest-first rows for the undo browser
    pub fn text_at(&self, current: &ropey::Rope, target: usize) -> Option<ropey::Rope>; // revision text on a clone
    pub fn snapshot(&self, revisions: usize, text_bytes: usize) -> History; // what is persisted
    pub fn validate_for(&self, text: &ropey::Rope) -> Result<(), HistoryError>;
}

// strop-engine::editor
impl Editor {
    /// Run `body` as one step on `doc`. The step is closed when `body` returns, however it returns.
    pub(crate) fn step<R>(&mut self, doc: DocumentId, body: impl FnOnce(&mut Editor, &Step) -> R) -> R;
    /// For a session that outlives the event: the caller stores the step and closes it later.
    pub(crate) fn open_step(&mut self, doc: DocumentId) -> Step;
    pub(crate) fn close_step(&mut self, step: Step) -> Closed;
}
```

Edits are recorded only by `transact` with `Origin::User(&step)` or `Origin::Service(&step)` ([edit.md](edit.md)); `History::record` is not public. Undo, redo and jump are `transact(doc, base, Change::Travel(..), Origin::History)`.

A node holds its parent, its last visited child, the edits that undo it, the edits that redo it, and an optional commit timestamp (`#[serde(default)] at: Option<u64>`, wall-clock unix seconds). Both directions are stored, so redo replays exactly what undo removed.

**Timestamps (#1067).** When the outermost step closes in the engine (`Editor::close_step`), it passes the action tick's wall-clock second (`self.tape.now().unix_seconds`, converted to `Option<u64>`). History travel (`undo`, `redo`, `Jump`) never creates a revision and never alters `at` on any node. Tree order always comes from revision indices and parent links, never from timestamps. `strop-core` reads no clock; relative display ages are formatted by the pure `age(now, at)` helper (`just now` under a minute or for a future timestamp, `N min ago`, `N hr ago`, then `YYYY-MM-DD`).

**Undo browser rows and preview (#1049).** `History::tree_rows(text)` walks a clone of the current rope without mutating the document (`EDIT-1`) and computes, newest first, each revision's `distance` from the current node (`Here`, `Undos(n)`, `Redos(n)`, `Side`), its 1-based first touched `line` in that revision's text, a coalesced `summary` clipped at 40 display cells, and its optional `at`. `History::text_at(current, target)` computes any revision's text on a clone of `current` so the undo browser can show a diff preview of restoring the selected row without mutating the live buffer.

## Rules

**Steps join.** A document has at most one open group. `open` while a group is open joins it and returns an inner step; only the outermost `close` commits. So a command that runs other commands (`:g`, `:normal` over a range, a command at every cursor, a macro) is one step, whatever its parts do.

**What opens and closes a step.**

| Command | The step |
|---|---|
| A Normal or Visual command that edits (`x`, `dd`, `p`, `J`, `~`, `>`, `r`, an operator with a motion) | `Editor::step` around the command |
| An ex command that edits (`:d`, `:m`, `:t`, `:j`, `:>`, `:sort`, `:s`) | `Editor::step` around the command |
| Entering Insert (`i`, `a`, `o`, `A`, …) | `open_step`; the Insert session owns the step and closes it on leaving Insert |
| An operator that ends in Insert (`c`, `s`, `C`, `S`) | the operator opens the step and hands it to the Insert session, so the deletion and the typed text are one step |
| `:s///c` | the confirm session owns the step and closes it when the session ends |
| `:g`, `:v`, `:normal` over a range, a command at every cursor | one outer `Editor::step`; the inner commands join it |
| A change plan (rename, format, project replace) | one step per document it touches; the plan's record groups them for one `u` |
| A collection view | closing a step in the view also closes the step in each source it wrote to |

A step owned by a session is a field of that session's state. At the end of every event, a document has an open group only if a live session owns its step.

**Moves.** A move first closes any open group on the document. Undo applies the current node's undo edits in reverse and makes the parent current. Redo applies the redo edits of the last visited child and makes it current. `Jump(t)` undoes from the current node up to the nearest common ancestor and redoes down to `t`; afterwards redo from any node on that path retraces it. A move records nothing. At the root, undo does nothing; without a visited child, redo does nothing; both return an empty `Committed`.

**The saved position.** A buffer remembers the node whose text was last saved or loaded. `dirty` after a move is "the position is not that node", as Vim's `'modified'`.

**Selections.** A node keeps the selections its step began from and ended with when either had more than one cursor. Undo restores the first and redo the second; with one cursor on that side the cursor lands at the start of the change (undo) or its end (redo). They are in memory only.

**Bounds.** In memory the tree is not capped; it lives as long as the document. A `Generated` change that replaces the whole text and every `Reload` start a new tree: recorded offsets would point into text that is gone.

**Persistence.** The session file stores, for each file-backed writable buffer, `snapshot(200, 1 MiB)`: the newest linear path from the root to the current node, cut where either bound is reached. Retained revisions keep their optional `at` timestamp (`#[serde(default)] at: Option<u64>`), so older session files without timestamps load cleanly with `at: None`. Branches and kept selections are not stored. If the newest step alone exceeds the byte bound, nothing is stored. On restore the history is adopted only if the file's content hash (`undo_hash`, covering buffer text only, never `at`) equals the one captured and `validate_for` accepts it against the text; otherwise it is dropped with a message. Nothing else persists history.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `HIST-1` | The tree is well formed after every operation: node 0 is the root; every other node's parent has a smaller index; a node's last visited child, when set, is one of its children; the position is a node | `lean`: `valid_spec`, `commit_spec`, `undo_spec`, `redo_spec`, `jump_spec` (`proofs/Kernel/History.lean`); `test`: `History::validate` on every restore (`history/validate.rs:16`); `test`: `transaction_conformance/spine.rs` (`History::validate_for` after every operation of generated streams) |
| `HIST-2` | Undo then redo, and redo then undo, leave the text and the position exactly as they were | `lean`: `undo_redo_inverse`, `redo_undo_inverse` (`proofs/Kernel/History.lean`); `test`: `history.rs::linear_undo_redo`, `editor/tests/undo_tests.rs::edit_after_undo_forks_and_ctrlr_redoes_last_branch` |
| `HIST-3` | The undo edits recorded for a step, applied in reverse to the text after it, give the text before it byte for byte | `lean`: `splice_undo_inverse` (`proofs/Kernel/Edit.lean`); `test`: `crates/strop-core/tests/edit_spine_differential.rs`, `validate_for` (`history/validate.rs:36`) |
| `HIST-4` | `Jump(t)` leaves the text of revision `t` (the root text with the redo edits along the path to `t`) and makes `t` the position | `lean`: `jump_spec`, `jump_lands_on_target_text` (`proofs/Kernel/History.lean`); `test`: `history.rs::jumping_across_a_fork_undoes_to_the_fork_then_redoes_down_the_target`; `test`: `transaction_conformance/spine.rs` (every `Jump` against the model) |
| `HIST-5` | After `Jump(t)`, k undos followed by k redos return to `t`: the last-visited pointers along both legs are consistent | `lean`: `jump_spec`, `undo_k_redo_k_inverse` (`proofs/Kernel/History.lean`); `test`: `transaction_conformance/spine.rs::branch_jump_redo_ops` and the generated streams (a model of the undo tree) |
| `HIST-6` | A step is closed exactly once: closing twice does not compile, and no event ends with an open group that no session owns | `type`: `close(self, step: Step)` consumes a value that is not `Clone`; `test`: `editor/transact/tests.rs::an_early_return_inside_a_step_still_closes_it`; planned #496 (the end-of-event check) |
| `HIST-7` | A recorded edit names an open step of the same document | `type`: `Origin::User(&Step)`, planned #497 (today an edit names no step, so the type check is not there yet); `test`: `editor/transact/tests.rs::a_step_belongs_to_its_document_and_another_documents_edit_is_recorded_there` (what holds today: a step is one document's, an edit of another document inside it lands in that document's own history) |
| `HIST-8` | An Insert session is one step, together with the operator that opened it | `test`: `editor/tests/undo_tests.rs::insert_session_undoes_as_one_unit`, `::change_op_holds_one_undo_unit` |
| `HIST-9` | A compound command is one step | `test`: the Neovim comparison cases "g is one undo" and "g delete is one undo" (`crates/strop/tests/differential/ex.rs:185-186`); `editor/tests/each_cursor_tests.rs::undo_restores_the_cursors_the_step_began_from` |
| `HIST-10` | A move commits the open group first, and a move on a read-only document is refused | `test`: `history.rs::navigating_commits_the_open_step_first`, `editor/tests/undo_tests.rs::readonly_buffers_refuse_undo` |
| `HIST-11` | Undo back to the saved node clears `dirty`; leaving it sets it | `test`: `editor/tests/undo_tests.rs::undo_back_to_the_loaded_text_clears_modified`, `::the_save_point_moves_with_each_write` |
| `HIST-12` | A restored history is adopted only if it validates against the text it is attached to | `test`: `session/tests.rs::undo_history_crosses_when_disk_matches`; the refusal: `strop-core/src/buffer/edit_tests.rs::a_history_that_does_not_fit_the_text_is_refused_and_changes_nothing` |
| `HIST-13` | The per-action tape observation of a history has constant size | `test`: `crates/strop/tests/tracing.rs::full_recording_grows_linearly_replays_and_still_catches_a_changed_key` |
| `HIST-14` | History travel never assigns or alters `at`; tree order never depends on timestamps; `undo_hash` does not cover `at`; older session files without `at` load with `at: None` | `test`: `strop-core/src/history.rs::tests`, `strop-engine/src/editor/undo/mod.rs::tests`, `strop-engine/src/session/tests.rs` |

`HIST-1`, `HIST-2`, `HIST-4` and `HIST-5` are the sentences #511 proves; `HIST-3` belongs to #510.

## Errors

A move returns `TransactError` as any change does ([edit.md](edit.md)): `ReadOnly`, `RevisionExhausted` (the revision has no room for the edits the move replays), `NoDocument`. `Jump` to a node that does not exist returns an empty `Committed`.

```rust
pub enum HistoryError { Graph, Range, TextMismatch }   // strop-core, unchanged (history/validate.rs:6)
```

`HistoryError` is raised only when a persisted history is restored.

## Migration

| Today | Where | Becomes | Issue |
|---|---|---|---|
| `tx_begin()` and `tx_commit()` paired by hand: 25 and 24 sites; the 25th begin is closed by Insert's `tx_commit` | `grep -rn "tx_begin()\|tx_commit()" crates/strop-engine/src`; `editor/insert.rs:37,209` | `Editor::step`, or `open_step` stored in the session | #496 |
| `hold_undo_group`/`release_undo_group` and the `held` counter | `buffer/mutation.rs:143-148`, `history.rs:282-290`; `editor/selecting.rs:226-239`, `editor/ex/global.rs:209-229` | joining: an outer `Editor::step` | #496 |
| `History::record` opens a group by itself when none is open | `history.rs:316-318` | removed: an edit without a step does not compile | #496, then #497 |
| `Change::Batch.undo_open` | `editor/transact.rs:75`; `buffer/mutation.rs` (`apply_replacements`) | stays a field of the batch: a step holds the group open, `undo_open` tells the batch not to close it (decided in #497; the origin still carries the step) | #497 |
| `Editor.selecting.step` remembers the selections a step began from, by hand | `editor/transact.rs:77-79,100-112` | captured by `open_step` and stored by the outermost `close_step` | #496 |
| `commit` on an empty group is silent; the tree is `usize` indices | `history.rs:292-313` | `Closed::Empty`; `RevisionId` | #496, #511 |
| The walk (`commit`, `undo_ops`, `redo_ops`, `ops_to`) is in `strop-core` | `history.rs:221-270,292-366` | `strop-kernel::history`, called from here | #511 |
| The session file has no version field | `session.rs:157-174,338` | versioned (`HIST-12`'s refusal case) | #503 |

Two corrections to issue text. The acceptance lines of #496 and #511 name `crates/strop/tests/history.rs` as the undo regression suite; that file tests Git history. The undo tests are the ones named in the table above. And the comment at `history.rs:61` ("Depth cap") describes a cap that does not exist.

Issue #496 keeps today's grouping exactly: it converts the pairs and adds no step. A site whose `tx_begin` and `tx_commit` are in different functions is a session and gets `open_step`.

## Out of scope

Changing what counts as one undo step. Undo across documents beyond the change-plan grouping that exists. A time-based undo (`:earlier`). Persisting branches or selections. The undo browser's layout.
