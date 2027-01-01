---
rfc: 2027-01-01-git-management-complete
title: "Git management, complete: the task list, what v0.85.4 covers, and the gaps"
status: accepted
implementation: not-started
authors: [Claude, Tarek Nawara]
created: 2027-01-01
updated: 2027-01-01
issue: https://github.com/stropdev/strop/issues/1232
milestone: '0.87-M2: Git Management Complete'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Git management, complete

## Problem and observable outcome

Tracking issue: [#1232](https://github.com/stropdev/strop/issues/1232). Companion RFC: [First-party loops and the contract with Collet](2027-01-01-first-party-loops-and-collet-contract.md), which keeps git management in strop and moves its code out of the `Editor` core ([#1236](https://github.com/stropdev/strop/issues/1236)). That extraction comes first.

strop's git buffers close the everyday loop: see what changed, stage it, commit it, switch branch ([git.md](../git.md)). Rebase, stash, push and recovery still need a shell or another client. With `lazygit` out of the set, strop's subsystem has to cover them.

**Observable outcome.** Every row of the table below reads *present*. A person can do each task without leaving strop.

**Complete means the task list, not parity with lazygit.** Anything outside the list stays plain `git` in the shell.

### Inventory: required coverage against `v0.85.4`

*Present*: the whole row works. *Partial*: some of it works, or strop recognises it but cannot act on it. *Missing*: no action exists.

| # | Required | Today | Evidence | Gap |
|---|---|---|---|---|
| 1 | Status | present | [git.md, Status](../git.md#status--space-g-g); `strop-git/src/status.rs` | |
| 2 | Stage, unstage and discard by file | present | [git.md, Status](../git.md#status--space-g-g); `editor/git_work/keys.rs` | |
| 3 | Stage, unstage and discard by hunk | present | [git.md, Hunks in a file](../git.md#hunks-in-a-file); `editor/git/verbs.rs` | |
| 4 | Stage, unstage and discard by line | **missing** | a Visual selection on diff rows answers `no file or hunk here`; `stage_rows` in `git_work/keys.rs` takes file rows only | [#1242](https://github.com/stropdev/strop/issues/1242) |
| 5 | Commit and amend | present | [git.md, Commit](../git.md#commit--space-g-c-or-cc-in-the-status-buffer); `git_work/porcelain.rs` | |
| 6 | Fixup | **missing** | `Porcelain` in `reducers/git/types.rs` has commit, switch and create only | [#1243](https://github.com/stropdev/strop/issues/1243) |
| 7 | Log graph | present | [git.md, Log, history, blame](../git.md#log-history-blame); `strop-git/src/log.rs` | |
| 8 | File and line history | present | `Space g h`; `strop-host/src/git/log.rs` (`-L` for a range) | |
| 9 | Blame | present | `Space g B`; `strop-host/src/git/memory.rs` | |
| 10 | Branches: create, switch | present | [git.md, Branches](../git.md#branches--space-g-b); `git_work/porcelain.rs` | |
| 11 | Branches: rename, delete, set upstream | **missing** | no such `Porcelain` command | [#1244](https://github.com/stropdev/strop/issues/1244) |
| 12 | Rebase, with the todo buffer, and continue, skip and abort | **partial** | status names a rebase in progress (`git/status/operation.rs`) and its conflicts can be resolved; nothing starts, continues or aborts one | [#1247](https://github.com/stropdev/strop/issues/1247), [#1246](https://github.com/stropdev/strop/issues/1246) |
| 13 | Merge | **partial** | status names it and a commit can conclude it; nothing starts or aborts one | [#1248](https://github.com/stropdev/strop/issues/1248), [#1246](https://github.com/stropdev/strop/issues/1246) |
| 14 | Conflict resolution | present | [git-hunks.md, Conflict blocks](../specs/git-hunks.md#conflict-blocks); `strop-git/src/conflict.rs` | |
| 15 | Stash: list, show, apply, pop, drop | **missing** | no stash code in the workspace | [#1250](https://github.com/stropdev/strop/issues/1250) |
| 16 | Cherry-pick and revert | **partial** | status names either in progress; nothing starts, continues or aborts one | [#1249](https://github.com/stropdev/strop/issues/1249), [#1246](https://github.com/stropdev/strop/issues/1246) |
| 17 | Remotes: fetch, pull, push, push with `--force-with-lease` | **missing** | status shows the upstream and ahead/behind only | [#1251](https://github.com/stropdev/strop/issues/1251), [#1252](https://github.com/stropdev/strop/issues/1252) |
| 18 | Tags | **missing** | the log shows tag names; no tag action | [#1253](https://github.com/stropdev/strop/issues/1253) |
| 19 | Worktrees: list, add, switch, remove | **missing** | a linked worktree is read correctly (`git/status/operation.rs`); no worktree action | [#1254](https://github.com/stropdev/strop/issues/1254) |
| 20 | Reflog, for recovery | **missing** | no reflog code in the workspace | [#1255](https://github.com/stropdev/strop/issues/1255) |

Nine rows are present, three are partial and eight are missing. Paths without a crate name are under `strop-engine/src`, except `git/status/operation.rs`, which is under `strop-host/src`.

**Non-goals.** Parity with any other git client. Bisect, submodules, patch mail, notes, configuration editing. Pull requests and other forge features. Git work on a remote host beyond what strop on that host gives (`--on-host`, [#1224](https://github.com/stropdev/strop/issues/1224)).

## Proof and test obligations

- Each missing or partial row lands with a test that drives the keys against a real repository and compares the result with what the `git` binary reports.
- **`E3`:** a reply carries the repository and the view it was asked for. One that arrives after either changed is dropped. This holds for every new list as it does for status and the log.
- **`E5`:** new keys join the merged prefix-free tries and `Space ?`. There are no new Ex commands.
- **`E6`:** ref names, subjects, stash messages and remote output are badged before they are painted. Nothing here runs git on the input path.
- **Existing git invariants** `GIT-1` to `GIT-5` ([git-status.md](../specs/git-status.md)) keep holding. Continue obeys the same conflict rule as `cc`.
- The **completeness basis** needs rebase, stash, conflict and push tasks. Adding them belongs to the [first-principles model](2026-12-31-first-principles-model-axioms-and-basis.md).

## Decision and alternatives

### D1. Completeness is a task list

The twenty rows above are the whole of it. A new row enters only when a task needs it: from the basis, or from a repeated reach in the trial log ([#1241](https://github.com/stropdev/strop/issues/1241)).

### D2. strop drives git; it does not reimplement it

This is a **Drive** surface: an owned, interactive surface over a borrowed engine. Three constraints follow.

1. Git runs as a reified effect that owns a ticket. The reducer asks for it and never runs it.
2. strop uses only git's documented, stable interfaces: porcelain v2, `-z`, `--format`. It does not read output that is meant for people.
3. The surface can show the command it ran ([#1245](https://github.com/stropdev/strop/issues/1245)).

Everything git decides stays git's: whether a switch is allowed, whether a branch is merged, what a hook says. strop shows the answer.

This surface is never hosted in `seam`. `seam` reads untrusted bytes and starts no subprocess.

### D3. What the missing areas must do

**Every action** that can lose work asks first, as `X` does today: deleting a branch, dropping a stash, aborting an operation, forcing a push, removing a worktree. An action the person asked for runs the user's hooks and signing, as a commit does. A read still turns off everything a repository's own configuration could run.

**Operations in progress ([#1246](https://github.com/stropdev/strop/issues/1246)).** Rebase, cherry-pick and revert can be continued, skipped and aborted. A merge can be continued and aborted. This works the same when the operation began in a shell.

**Rebase ([#1247](https://github.com/stropdev/strop/issues/1247)).** The todo list is an ordinary buffer, so reordering and squashing are text edits. strop is git's sequence editor: the same buffer opens from strop and from `git rebase -i` in a shell.

**Merge ([#1248](https://github.com/stropdev/strop/issues/1248)), cherry-pick and revert ([#1249](https://github.com/stropdev/strop/issues/1249))** start from the row that names the branch or commit. Conflicts land in status.

**Lines ([#1242](https://github.com/stropdev/strop/issues/1242)).** A Visual selection of diff lines can be staged, unstaged and discarded. This is the line half of [#89](https://github.com/stropdev/strop/issues/89).

**Fixup ([#1243](https://github.com/stropdev/strop/issues/1243))** and **branches ([#1244](https://github.com/stropdev/strop/issues/1244))** complete rows that are half done.

**Stash ([#1250](https://github.com/stropdev/strop/issues/1250)), tags ([#1253](https://github.com/stropdev/strop/issues/1253)) and reflog ([#1255](https://github.com/stropdev/strop/issues/1255))** are lists of commits. Opening a row uses the commit view that exists.

**Remotes ([#1251](https://github.com/stropdev/strop/issues/1251), [#1252](https://github.com/stropdev/strop/issues/1252)).** They run as jobs that can be cancelled. git cannot ask for a password in the terminal while strop holds it, so such a run fails promptly and says why. The only forced push is `--force-with-lease`.

**Worktrees ([#1254](https://github.com/stropdev/strop/issues/1254)).** The maintainer works across more than a hundred linked worktrees, so the list must stay usable at that size.

### Alternatives considered

- **Hand rebase, branches and the log to `lazygit`.** Rejected by the [companion RFC](2027-01-01-first-party-loops-and-collet-contract.md), D1.
- **Match lazygit feature for feature.** Rejected: its feature list is not a list of tasks the maintainer has, and it has no end.

## Compatibility and delivery

Existing keys keep their meaning: `s` stages, `u` unstages, `X` discards, everywhere.

Order, after [#1236](https://github.com/stropdev/strop/issues/1236): [#1245](https://github.com/stropdev/strop/issues/1245) and [#1246](https://github.com/stropdev/strop/issues/1246), which rebase, merge, cherry-pick and revert build on; then [#1247](https://github.com/stropdev/strop/issues/1247); then the rest in any order. Each ticket is one pull request and updates [git.md](../git.md). The `strop git` door is [#1238](https://github.com/stropdev/strop/issues/1238).

## Decision log and as-built notes

- **2027-01-01:** Accepted by the maintainer. The inventory was taken from `v0.85.4`: the manual, the module named in each row, and a scripted run of the released binary for row 4. Implementation not started.
- **2027-01-01 (open conflict):** D2 describes a surface over the `git` binary. Today status, the gutter, and staging by file and hunk go through libgit2, which [AGENTS.md](../../AGENTS.md) requires on hot paths. Commit, switch, log and blame already use the binary. Whether the libgit2 paths move is not settled here.
