# Git hunk commands

## Purpose and code

The gutter and commands under the cursor use one diff of HEAD, the index
and the live buffer. `strop-engine::editor::git` requests it;
`git_memory::jobs` admits the result by ticket and `HunkKey`. The same
snapshot supplies live conflict blocks to navigation, `editor::actions`
and the pane. [D-070](decisions.md)

## Rules

- `Space g s` and `Space g X` use the unstaged signs; `Space g u` uses the
  staged signs mapped to buffer rows. `Space g p` uses the unstaged hunk on
  the cursor row, or the staged hunk when the row has no unstaged change; in
  Insert mode it is not offered. An explicit command retries a failed load.
  If the matching diff is running, including one the command just started,
  hold the command for that ticket without blocking input.
- Only a successful result for the same document, revision, file, repository
  and Git view can answer. Another key drops the command, not the gutter job.
  The same focus and cursor must still hold when it resumes. Once admitted,
  an index write follows the normal mutation queue.
- `Space g p` opens an [under-line card](under-line.md) that pins its hunk,
  edge (`unstaged` or `staged`), origin document, revision, repository and Git
  view. `Esc` and `q` close the card; `Enter` opens the full read-only
  `git hunk` buffer for that pinned hunk; `Space g s`, `Space g X` and
  `Space g u` act on that pinned hunk even if the gutter refreshed, or refuse
  cleanly if the buffer revision or Git view changed or the edge does not
  match. Any other key (moving, editing, switching panes, entering Insert)
  closes the card and forwards the key.
- Discarding a hunk in the active buffer (directly or from the card) emits a
  [notice](notices.md) `hunk discarded` with hint `u` (`brings it back`).
- A file hint still triggers guarded disk reconciliation. The echo of `:w`
  does not invalidate a live-buffer diff. A reload that changes the revision
  changes the key. A `.git` hint or rescan clears the signs and requires a new
  diff at the next preparation even if the buffer did not change.

## Conflict blocks

- The cached local index records native paths with both Git stages 2 and
  3, independently of stage 0. Only for those paths does the gutter worker
  [scan](git-status.md) the live text of the requested revision. No scan in
  paint, no repository read at a key. A revision change (including undo),
  new file or Git invalidation retires the old answer immediately.
- `PaneBody::conflict_row(line)` borrows the prepared block for a zero-based
  row of the current document. The opener and closer carry the marker's
  side name. Resolve `HEAD` to its actual branch or detached commit. During
  rebase, ours is still Git's first side and theirs the replayed change.
- `]c` and `[c` wait on the same ticket and cursor guards as hunk commands.
  In an unmerged document, stop at each hunk's first signed row outside a
  block and each complete block's opening marker, in order, without duplicate
  stops. Ordinary documents keep the changed-line walk.
- On any row of a complete block, `Space a` adds Keep ours, Keep theirs,
  Keep both (ours then theirs) under `conflict N of M`, without displacing
  other action owners. An incomplete block offers nothing. A pending read
  may report that conflicts are loading, never offer stale edits.
- Acceptance rechecks focus, document, cursor, revision, file and exact Git
  snapshot. Replace just that block, removing the markers and any diff3 base,
  with the chosen side bytes in one [edit](edit.md); land at its start.
  No write or stage. `u` restores the whole block.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| HUNK-1 | The first command on a marked row finds its hunk; only a settled diff can report a miss. | `test`: `strop-server/tests/git_flows/hunks.rs::first_hunk_command_after_save`, `::a_miss_waits_for_the_diff` |
| HUNK-2 | A superseded command never acts on a later target. | `test`: `git_flows/hunks.rs::input_drops_a_pending_hunk_command`, `git_memory/tests/ownership.rs::a_moved_target_cannot_resume_a_hunk_command` |
| HUNK-3 | File hints preserve an unchanged diff; repository hints invalidate it even without cursor movement. | `test`: `editor/notify/tests.rs::save_echo_keeps_a_pending_hunk_but_git_changes_refresh_it` |
| HUNK-4 | Only a current, two-sided unmerged file supplies blocks to the pane and the ordered walk. | `test`: `strop-server/tests/git_flows/conflicts.rs`, `editor/actions/tests/conflicts.rs` |
| HUNK-5 | A Keep action edits its original block once or refuses stale or read-only input without an edit. | `test`: `editor/actions/tests/conflicts.rs`, `strop-server/tests/git_flows/conflicts.rs` |
| HUNK-6 | An open hunk card pins its exact hunk and origin; `Esc` and cursor motion close it; stale or mismatched-edge actions refuse cleanly; discard emits `u brings it back`. | `test`: `strop-server/tests/git_flows/hunks.rs`, `editor/git_memory/tests/ownership.rs`, `conformance/scenarios/hunk-preview-card.strop` |

## Errors

`no hunk here` or `no staged hunk here` means the selected edge has no mark
on this row. A failed diff reports the worker error instead. Without a Git
context or an eligible file there is no buffer diff to consult.
