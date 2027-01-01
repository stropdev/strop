---
rfc: 2027-01-01-folder-navigation-complete
title: "Folder navigation, complete: the required coverage, what v0.85.4 covers, and the gaps"
status: accepted
implementation: not-started
authors: [Claude, Tarek Nawara]
created: 2027-01-01
updated: 2027-01-01
issue: https://github.com/stropdev/strop/issues/1233
milestone: '0.87-M3: Folder Navigation Complete'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Folder navigation, complete

## Problem and observable outcome

Tracking issue: [#1233](https://github.com/stropdev/strop/issues/1233). Companion RFC: [First-party loops and the contract with Collet](2027-01-01-first-party-loops-and-collet-contract.md), which keeps the folder buffers and moves their code out of the `Editor` core ([#1235](https://github.com/stropdev/strop/issues/1235)). That extraction comes first.

A folder in strop is a buffer whose lines are names. Editing the names and writing renames, moves, creates, copies and deletes ([filesystem.md](../filesystem.md)). That is the right basis. It is not yet a file manager: nothing can be collected across folders, nothing is previewed, no other program can ask strop for a file, and the shell does not follow when strop exits. With `yazi` out of the set, strop's subsystem has to cover these.

**Observable outcome.** Every row of the table below reads *present*.

### Inventory: required coverage against `v0.85.4`

*Present*: the whole row works. *Partial*: some of it works, with a limit a person meets. *Missing*: nothing does it.

| # | Required | Today | Evidence | Gap |
|---|---|---|---|---|
| 1 | Tree navigation | present | `Enter`, `-` and `Ctrl-O` ([filesystem.md](../filesystem.md#folders)); `editor/directory/mod.rs` | |
| 2 | Sorting | **missing** | always folders, then files, by name: `sort_entries` in `strop-core/src/fs/listing.rs` | [#1256](https://github.com/stropdev/strop/issues/1256) |
| 3 | Hidden-files toggle | present | `g.` ([filesystem.md](../filesystem.md#folders)) | |
| 4 | Ignored-files toggle | **missing** | ignored entries are always listed, and the filter refuses ignore rules: `editor/directory/filter.rs` | [#1257](https://github.com/stropdev/strop/issues/1257) |
| 5 | Symlink display | **partial** | a link has its own colour; its target and the fact that it is a link are not written: `strop-view/src/buffer/directory.rs` | [#1258](https://github.com/stropdev/strop/issues/1258) |
| 6 | Permission display | **missing** | permissions are read (`Observation`, `strop-core/src/workspace/directory.rs`) and never drawn | [#1258](https://github.com/stropdev/strop/issues/1258) |
| 7 | Create | present | `o`, then `:w` ([filesystem.md](../filesystem.md#changing-files)) | |
| 8 | Rename and move | **partial** | files and folders work; links, hard-linked and special files are refused | [#1259](https://github.com/stropdev/strop/issues/1259) |
| 9 | Copy | **partial** | files only; folders and links are refused ([filesystem.md](../filesystem.md#changing-files)) | [#1260](https://github.com/stropdev/strop/issues/1260), [#1259](https://github.com/stropdev/strop/issues/1259) |
| 10 | Delete and trash | **partial** | files and folders go to the Trash; links, hard-linked and special files are refused | [#1259](https://github.com/stropdev/strop/issues/1259) |
| 11 | Bulk rename and bulk move by editing the buffer | present | any edit, macro or `:s`, one review, then `y`; `world/draft/compile.rs` | |
| 12 | Marks and multi-selection across folders | **missing** | each folder has its own draft; a row cut here and pasted there is a copy and a separate delete | [#1261](https://github.com/stropdev/strop/issues/1261) |
| 13 | Text preview | **missing** | the pickers have one (`editor/picker/preview.rs`); the folder view does not | [#1262](https://github.com/stropdev/strop/issues/1262) |
| 14 | Chooser mode for other programs | **missing** | no such command in [cli.md](../cli.md) | [#1263](https://github.com/stropdev/strop/issues/1263) |
| 15 | Change directory on exit, with `stride` | **missing** | strop reports nothing when it exits | [#1264](https://github.com/stropdev/strop/issues/1264) |
| 16 | Large folders without blocking | **partial** | the listing runs on a worker and can be cancelled, but appears only when it is done, stops at 100,000 entries, and is read-only above 512 | [#1265](https://github.com/stropdev/strop/issues/1265) |

Four rows are present, five are partial and seven are missing. Paths without a crate name are under `strop-engine/src`.

**Non-goals.** Image and media preview and archive browsing (see [Open question](#open-question)). Running external previewers or openers. Mounting, ownership and permission changes. Copies between machines.

## Proof and test obligations

- **`E2`** holds for every change, including marked sets and links. Each step is checked against the observation it was prepared from, without following links. Nothing is overwritten. An unconfirmed step is verified on disk and never repeated.
- **Preview equals execute.** The review shows the prepared batch itself, and `y` runs that batch.
- **`E5`:** new keys join the merged prefix-free tries and `Space ?`. There are no new Ex commands.
- **`E6`:** names, link targets and previewed text are badged before they are painted. Listing, sorting and previews never run on the input path.
- **Row identity.** Sorting, hiding and marking never change which entry a row stands for. A yank is still the name and nothing else.
- The **completeness basis** needs a bulk file task. Adding it belongs to the [first-principles model](2026-12-31-first-principles-model-axioms-and-basis.md).

## Decision and alternatives

### D1. The editable folder buffer is the basis

It stays as it is: names are text, editing them is the way to change files, `:w` reviews, `y` applies. New functions add to that buffer. They do not add a second file manager beside it.

### D2. Coverage

**What a row tells and the order it comes in ([#1256](https://github.com/stropdev/strop/issues/1256), [#1257](https://github.com/stropdev/strop/issues/1257), [#1258](https://github.com/stropdev/strop/issues/1258)).** Sorting, an ignored-files toggle, link targets and permissions. Each choice is remembered per folder, as `g.` is. These facts are virtual text, like size and age.

**What can be changed ([#1259](https://github.com/stropdev/strop/issues/1259), [#1260](https://github.com/stropdev/strop/issues/1260)).** Links can be renamed, moved, copied and deleted as links. Folders can be copied with their contents. The refusals that protect the person stay: `/`, the project folder and a folder that contains it.

**Across folders ([#1261](https://github.com/stropdev/strop/issues/1261)).** Marks survive walking to another folder. Move, copy and trash act on the marked set as one batch, through the same review as `:w`. A move of marked entries is a move, not a copy and a delete.

**Preview ([#1262](https://github.com/stropdev/strop/issues/1262)).** Text, drawn by strop.

### D3. Other programs and the shell

**Chooser mode ([#1263](https://github.com/stropdev/strop/issues/1263)).** Another program can call strop where it calls `yazi --chooser-file` today. strop returns the chosen paths and exits. Cancelling is distinguishable.

**Change directory on exit ([#1264](https://github.com/stropdev/strop/issues/1264)).** A program cannot change its parent shell's directory. strop reports the folder it was in; `stride` provides the shell function that goes there. strop writes the contract down and ships no shell code.

Both return paths through a channel the screen does not use, in a form that survives newlines and bytes that are not UTF-8.

### D4. Large folders

A large folder never blocks input, and never pretends to be complete before it is ([#1265](https://github.com/stropdev/strop/issues/1265)). The 512-entry limit on editing stops being a wall that a person meets in ordinary folders. Whatever bound remains on a batch is stated with its reason.

### Open question

Image and media preview and archive browsing are **not decided**. They are out of scope unless the completeness basis adds a task that needs them. [#1266](https://github.com/stropdev/strop/issues/1266) holds the question.

### Alternatives considered

- **Hand `Space e` to `yazi --chooser-file`.** Rejected by the [companion RFC](2027-01-01-first-party-loops-and-collet-contract.md), D1.

## Compatibility and delivery

Existing keys and the write-and-confirm flow do not change. `Space e`, `strop DIR` and `:e DIR` open the same view.

Order, after [#1235](https://github.com/stropdev/strop/issues/1235): [#1261](https://github.com/stropdev/strop/issues/1261) and [#1265](https://github.com/stropdev/strop/issues/1265) first, because they change the row model the others draw on; then [#1263](https://github.com/stropdev/strop/issues/1263) and [#1264](https://github.com/stropdev/strop/issues/1264), which are what other programs wait for; then the rest in any order. Each ticket is one pull request and updates [filesystem.md](../filesystem.md).

Folders on an SSH host follow [#1224](https://github.com/stropdev/strop/issues/1224): strop runs on the host and the same subsystem serves both.

## Decision log and as-built notes

- **2027-01-01:** Accepted by the maintainer. Keeps the contract of [the folder view](2026-11-13-folder-view.md). The inventory was taken from `v0.85.4`: the manual, the module named in each row, and a scripted run of the released binary for links and ignored entries. Implementation not started.
