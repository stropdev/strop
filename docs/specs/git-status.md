# Git status: conflicts and operations

## Purpose and code

Name an operation in progress and keep a first press of `s` from silently
recording conflict markers as a resolution.
`strop-git` owns the pure scanner and snapshot, `strop-git-io` reads Git and
the worktree on the status job, `strop-engine::editor::git_work` decides keys,
and `strop-paint::rows::status` supplies the file facts. [D-062](decisions.md)

## Interface and rules

- `WorkingTree.in_progress: Option<strop_git::conflict::InProgress>` records
  the operation and labels in the status job, independently of `head` and
  the presence of markers. The status buffer and replay use that snapshot.
  `ours` is the destination, `theirs` the source, including during rebase:

  | `Operation` | Head row | Source of labels |
  |---|---|---|
  | `Merge` | Merging voided into main | `MERGE_HEAD` into HEAD |
  | `Rebase` | Rebasing topic onto main | `head-name` (or `orig-head`) onto `onto` in the active rebase directory, not the temporary detached HEAD |
  | `CherryPick` | Cherry-picking a1b2c3d onto main | `CHERRY_PICK_HEAD` onto HEAD |
  | `Revert` | Reverting a1b2c3d on main | `REVERT_HEAD` on HEAD |

  For a merge source or rebase base known only by ID, show a branch name
  only for a unique matching tip. Otherwise show seven hex digits; cherry-pick
  and revert always name the commit. Missing or unsafe labels read `(unknown)`.
- Append ` · 1 file to resolve` or ` · N files to resolve` for the number
  of unmerged **paths**, including those with no markers. At zero keep the
  operation without a count or a clean-tree message until Git ends it.
  Outside these operations the usual `Head:` row remains.
- `strop_git::conflict::scan(&str) -> Vec<Conflict>` returns complete two-way
  or diff3 blocks in order. Marker lines are zero-based; the side ranges are
  half-open, excluding the markers. At column zero, seven `<`, optional seven
  `|`, seven `=`, then seven `>` must each end or continue with a space.
- Only for unmerged paths with both sides and a regular nonbinary working
  file, the status job records the first start (one-based `StatusEntry.marker_line`)
  and count for the right-hand fact. These observations are not row identities.
- Status `s` stages a file, a section or the file rows in a visual range;
  `S` stages all files. Skip marked files, naming the first in display order.
  `-` obeys the guard too. Only a single marked file row and `s` can arm
  `Step::StageMarked`; only the next `s` on that same native path can accept it.
  The second notice line explains the override only while it is armed.
- `cc` refuses while any entry remains in Conflicts, even after editing out
  all the markers. The normal commit draft job (`cc` or `Space g c`) repeats
  the check on its fresh snapshot (`GitError::Unmerged`). Stage the resolution first.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| GIT-1 | No incomplete block or lone separator is a conflict | `test`: `strop-git/src/conflict.rs::tests` |
| GIT-2 | The override is one key on one file; a batch never grants it | `test`: `git_work/keys/tests.rs`, `strop-server/tests/git_flows/work/conflicts.rs` |
| GIT-3 | A refused file stays unmerged and blocks `cc` | `test`: `git_flows/work/conflicts.rs` |
| GIT-4 | The operation and its Git sides survive a snapshot round trip, without guessing between branch names | `test`: `strop-git-io/src/status/tests/operation.rs` |
| GIT-5 | The head row counts unmerged files, not blocks, and remains one line until the operation ends | `test`: `strop-paint/src/rows/status.rs::tests` |

## Errors

A missing working file has no markers; a missing state file supplies no
label. Other read failures fail the status job (`GitError`). A refusal is
a status message, not a failed write. Eligible entries still use the FIFO
mutation job and a write failure takes precedence.
