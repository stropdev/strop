# Git status: conflict staging

## Purpose and code

Keep a first press of `s` from silently recording conflict markers as a resolution.
`strop-git` owns the pure scanner and snapshot, `strop-git-io` reads Git and
the worktree on the status job, `strop-engine::editor::git_work` decides keys,
and `strop-paint::rows::status` supplies the file facts. [D-062](decisions.md)

## Interface and rules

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

## Errors

A missing working file has no markers; other read failures fail the status
job (`GitError`). A refusal is a status message, not a failed write. Eligible
entries still use the FIFO mutation job and a write failure takes precedence.
