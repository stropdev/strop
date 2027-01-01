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

| # | Required | Today | Engine today | Evidence | Gap |
|---|---|---|---|---|---|
| 1 | Status | present | libgit2 (`git/status.rs`) | [git.md, Status](../git.md#status--space-g-g); `strop-git/src/status.rs` |  |
| 2 | Stage, unstage and discard by file | **partial** | libgit2 (`git/status.rs`) | [git.md, Status](../git.md#status--space-g-g); `editor/git_work/keys.rs`; a path that git converts is staged and discarded unconverted (D2) | [#1275](https://github.com/stropdev/strop/issues/1275) |
| 3 | Stage, unstage and discard by hunk | **partial** | libgit2 (`git/repo.rs`) | [git.md, Hunks in a file](../git.md#hunks-in-a-file); `editor/git/verbs.rs`; a path that git converts is staged and discarded unconverted (D2) | [#1275](https://github.com/stropdev/strop/issues/1275) |
| 4 | Stage, unstage and discard by line | **missing** |  | a Visual selection on diff rows answers `no file or hunk here`; `stage_rows` in `git_work/keys.rs` takes file rows only | [#1242](https://github.com/stropdev/strop/issues/1242) |
| 5 | Commit and amend | present | `git` binary; the message template is written from libgit2 reads | [git.md, Commit](../git.md#commit--space-g-c-or-cc-in-the-status-buffer); `git_work/porcelain.rs` |  |
| 6 | Fixup | **missing** |  | `Porcelain` in `reducers/git/types.rs` has commit, switch and create only | [#1243](https://github.com/stropdev/strop/issues/1243) |
| 7 | Log graph | present | `git` binary (`git/log.rs`, `git/memory.rs`); one file's diff in a commit: libgit2 (`git/repo.rs`) | [git.md, Log, history, blame](../git.md#log-history-blame); `strop-git/src/log.rs` |  |
| 8 | File and line history | present | `git` binary (`git/log.rs`) | `Space g h`; `strop-host/src/git/log.rs` (`-L` for a range) |  |
| 9 | Blame | present | `git` binary (`git/memory.rs`) | `Space g B`; `strop-host/src/git/memory.rs` |  |
| 10 | Branches: create, switch | present | list: libgit2 (`git/status.rs`); create and switch: `git` binary | [git.md, Branches](../git.md#branches--space-g-b); `git_work/porcelain.rs` |  |
| 11 | Branches: rename, delete, set upstream | **missing** |  | no such `Porcelain` command | [#1244](https://github.com/stropdev/strop/issues/1244) |
| 12 | Rebase, with the todo buffer, and continue, skip and abort | **partial** | libgit2 names it (`git/status/operation.rs`) | status names a rebase in progress (`git/status/operation.rs`) and its conflicts can be resolved; nothing starts, continues or aborts one | [#1247](https://github.com/stropdev/strop/issues/1247), [#1246](https://github.com/stropdev/strop/issues/1246) |
| 13 | Merge | **partial** | libgit2 names it; the commit that concludes it: `git` binary | status names it and a commit can conclude it; nothing starts or aborts one | [#1248](https://github.com/stropdev/strop/issues/1248), [#1246](https://github.com/stropdev/strop/issues/1246) |
| 14 | Conflict resolution | present | none: a scan of the text (`strop-git/src/conflict.rs`) and a buffer edit; staging as row 2 | [git-hunks.md, Conflict blocks](../specs/git-hunks.md#conflict-blocks); `strop-git/src/conflict.rs` |  |
| 15 | Stash: list, show, apply, pop, drop | **missing** |  | no stash code in the workspace | [#1250](https://github.com/stropdev/strop/issues/1250) |
| 16 | Cherry-pick and revert | **partial** | libgit2 names it (`git/status/operation.rs`) | status names either in progress; nothing starts, continues or aborts one | [#1249](https://github.com/stropdev/strop/issues/1249), [#1246](https://github.com/stropdev/strop/issues/1246) |
| 17 | Remotes: fetch, pull, push, push with `--force-with-lease` | **missing** |  | status shows the upstream and ahead/behind only | [#1251](https://github.com/stropdev/strop/issues/1251), [#1252](https://github.com/stropdev/strop/issues/1252) |
| 18 | Tags | **missing** |  | the log shows tag names; no tag action | [#1253](https://github.com/stropdev/strop/issues/1253) |
| 19 | Worktrees: list, add, switch, remove | **missing** |  | a linked worktree is read correctly (`git/status/operation.rs`); no worktree action | [#1254](https://github.com/stropdev/strop/issues/1254) |
| 20 | Reflog, for recovery | **missing** |  | no reflog code in the workspace | [#1255](https://github.com/stropdev/strop/issues/1255) |

Seven rows are present, five are partial and eight are missing. *Engine today* is filled for the rows that are present or partial. Paths without a crate name are under `strop-engine/src`, except those that start with `git/`, which are under `strop-host/src`.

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

This is a **Drive** surface: an owned, interactive surface over a borrowed engine. The engine may be the `git` binary or a library that has no opinion about presentation. strop uses both, by this rule.

| Operation | Engine | Why |
|---|---|---|
| Hot paths: status, the gutter, index staging | libgit2 | no process per keystroke ([AGENTS.md](../../AGENTS.md)) |
| Any operation whose result depends on hooks, signing, credential helpers or the user's git configuration | the `git` binary, always | it must behave exactly as the same command typed in the shell |
| Other reads: log, blame, history | either; strop decides | what strop does today stands |

The second row covers at least commit, switch, rebase, merge, cherry-pick, revert, stash, fetch, pull, push, signed tags and adding a worktree.

Three constraints follow.

1. Either engine runs as a reified effect that owns a ticket. The reducer asks for it and never runs it.
2. The binary is used only through its documented, stable interfaces: porcelain v2, `-z`, `--format`. strop does not read output that is meant for people.
3. Where a command ran, the surface can show it. Where the library did the work, the surface names the operation ([#1245](https://github.com/stropdev/strop/issues/1245)).

Everything git decides stays git's: whether a switch is allowed, whether a branch is merged, what a hook says. strop shows the answer.

**What exists today, checked against the rule.**

- **Commit and amend comply.** `run_porcelain` in `strop-engine/src/editor/git_work/porcelain.rs` builds `git commit`, with `--amend` for an amend, and `strop-host/src/git/exec.rs` runs it with the repository's hooks on. In `v0.85.4`, both ran `pre-commit`, `prepare-commit-msg`, `commit-msg` and `post-commit`, amend also ran `post-rewrite`, and both commits were signed.
- **Creating and switching a branch comply.** Both run `git switch`. A switch ran `post-checkout`.
- **Staging and discarding do not, for a path that git converts.** Their result then depends on the user's git configuration. A file with a `filter` attribute, which is how Git LFS works, is staged as its raw content and discarded to its stored content. Staging a hunk also skips line-ending conversion. The staged blob differs from what `git add` writes ([#1275](https://github.com/stropdev/strop/issues/1275)). Staging through libgit2 also does not run a `post-index-change` hook.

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

Order, after [#1236](https://github.com/stropdev/strop/issues/1236): [#1275](https://github.com/stropdev/strop/issues/1275), because staging writes wrong content for those paths today; [#1245](https://github.com/stropdev/strop/issues/1245) and [#1246](https://github.com/stropdev/strop/issues/1246), which rebase, merge, cherry-pick and revert build on; then [#1247](https://github.com/stropdev/strop/issues/1247); then the rest in any order. Each ticket is one pull request and updates [git.md](../git.md). The `strop git` door is [#1238](https://github.com/stropdev/strop/issues/1238).

## Decision log and as-built notes

- **2027-01-01:** Accepted by the maintainer. The inventory was taken from `v0.85.4`: the manual, the module named in each row, and scripted runs of the released binary for rows 2, 3, 4, 5, 13 and the switch in row 10. Implementation not started.
- **2027-01-01 (corrected):** The brief first described a surface over the `git` binary alone, against [AGENTS.md](../../AGENTS.md). It was corrected the same day to the rule in D2. Checking today's code against that rule found [#1275](https://github.com/stropdev/strop/issues/1275) and moved rows 2 and 3 from present to partial.
