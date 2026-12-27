# Git hunk commands

## Purpose and code

The gutter and commands under the cursor use one diff of HEAD, the index
and the live buffer. `strop-engine::editor::git` requests it;
`git_memory::jobs` admits the result by ticket and `HunkKey`. [D-070](decisions.md)

## Rules

- `Space g p`, `Space g s` and `Space g X` use the unstaged signs; `Space g u`
  uses the staged signs mapped to buffer rows. An explicit command retries a
  failed load. If the matching diff is running, including one the command just
  started, hold the command for that ticket without blocking input.
- Only a successful result for the same document, revision, file, repository
  and Git view can answer. Another key drops the command, not the gutter job.
  The same focus and cursor must still hold, including when a preview returns.
  Once admitted, an index write follows the normal mutation queue.
- A file hint still triggers guarded disk reconciliation. The echo of `:w`
  does not invalidate a live-buffer diff. A reload that changes the revision
  changes the key. A `.git` hint or rescan clears the signs and requires a new
  diff at the next preparation even if the buffer did not change.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| HUNK-1 | The first command on a marked row finds its hunk; only a settled diff can report a miss. | `test`: `strop-server/tests/git_flows/hunks.rs::first_hunk_command_after_save`, `::a_miss_waits_for_the_diff` |
| HUNK-2 | A superseded command never acts on a later target. | `test`: `git_flows/hunks.rs::input_drops_a_pending_hunk_command`, `git_memory/tests/ownership.rs::a_moved_target_cannot_resume_a_hunk_command` |
| HUNK-3 | File hints preserve an unchanged diff; repository hints invalidate it even without cursor movement. | `test`: `editor/notify/tests.rs::save_echo_keeps_a_pending_hunk_but_git_changes_refresh_it` |

## Errors

`no hunk here` or `no staged hunk here` means the selected edge has no mark
on this row. A failed diff reports the worker error instead. Without a Git
context or an eligible file there is no buffer diff to consult.
