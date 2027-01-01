# World inventory: strop

Read at:        stropdev/strop `main` at `523fa8ff3` (v0.85.4, 2026-12-31), from the main checkout; sampled again from a clean worktree at `bf3d7a530`, which adds only documents (the four RFCs of 2027-01-01). Collet documents at collet-dev/collet `main`, `29c2738`.
Binary used:    none
Same as code?   not applicable
Ran:            nothing. No row is marked `[run]`. Runs reported by an issue or an RFC are `[doc]`.
Not looked at:  `CHANGELOG.md`. `models/relational/` and `docs/basis/` are listed in J only.
Written by:     a survey agent. Sampled and corrected by the charter writer on 2027-01-01 (see "Corrections" at the end).
Evidence only. Chooses nothing and suggests nothing. Not signed.

Strop has a Lean kernel crate (`strop-kernel`), translated from the shipped Rust. It covers positions, history, excerpts, geometry and the bridge codec, not the file, git or folder decisions.

**Marks.** `[read]` the code or the cited text was read. `[doc]` a document says so and the code was not checked. `[inferred]` a conclusion from the other two. "Test" means that the test exists, not that it was seen to pass.

**Paths.** `eng/` = `crates/strop-engine/src/`; `ed/` = `eng/editor/`; `tbl/` = `ed/ex/table/`; `bind/` = `eng/keymap/bindings/`; `core/`, `host/`, `gram/`, `srv/` = `crates/strop-{core,host,grammar,server}/src/`; `cli/` = `crates/strop/src/`; `T/` = `crates/strop-engine/tests/`; a bare `name.md` = `docs/specs/name.md`.

**RFCs.** R-vision `2026-08-31-vision-and-design`; R-model `2026-12-31-first-principles-model-axioms-and-basis`; R-grammar `2026-12-31-editing-grammar-completion-and-pruning`; R-cut `2026-12-31-collet-bridges-security-decommissioning-and-ratchet`; R-loops `2027-01-01-first-party-loops-and-collet-contract`; R-git `2027-01-01-git-management-complete`; R-folder `2027-01-01-folder-navigation-complete`; R-design `2027-01-01-design-source-adoption`; R-workspace `2026-12-28-workspace-consolidation-and-reducer-architecture`; R-tui `2026-12-28-tui-first-presentation-and-binary-span-bridge`; C-15, C-16 Collet RFC-0015, RFC-0016. The four of 2027 are `accepted`, `not-started`.

Row ids are stable and never reused: `N` entities, `A` actors, `V` verbs, `X` disagreements, `P` pairings, `R` refusing states, `C` converging verbs, `S` strong statements, `H` concerns, `GT` and `FT` the rows of the git and folder task lists, `L` seam rows.

## A. Entities

| id | Entity | Definition | Code type | Prose | In | Mark |
|---|---|---|---|---|---|---|
| N1 | Document | A buffer plus its source, indentation and observed external change | `eng/world/document/mod.rs:29` | `state.md` | both | `[read]` |
| N2 | Buffer | Text, revision, dirty flag, read-only flag, history | `core/buffer.rs:74` | `edit.md` | both | `[read]` |
| N3 | Document source | File, remote file, directory, scratch or a generated surface | `eng/world/document/surfaces.rs:13` | `state.md` | both | `[read]` |
| N4 | File on disk | Bytes, identity, times, attributes, permissions | `core/workspace/resource.rs:14` (its location) | `fs.md` | both | `[read]` |
| N5 | Baseline | What the editor last saw on disk; a plain save is checked against it | `core/workspace/operation.rs:43` | `fs.md` | both | `[read]` |
| N6 | Store receipt | Written, conflict, unconfirmed, failed or cancelled | `ed/io/save.rs`, `host/fs/local/store.rs` | `fs.md` `FS-9`, `FS-10` | both | `[read]` |
| N7 | External change mark | Changed or deleted under the buffer | `eng/world/document/mod.rs:21` | `docs/filesystem.md` "Files changed on disk" | both | `[read]` |
| N8 | Selection set | Cursors or ranges, sorted, disjoint, one primary | `core/selection.rs:9`, `:64` | `positions.md` `POS-10` | both | `[read]` |
| N9 | Mode | Normal, Insert, Visual, V-Line, V-Block | `eng/world/mod.rs:74` | `docs/editor.md` | both | `[read]` |
| N10 | Input owner | Which field, card, picker or document takes the next key | `eng/world/mod.rs` `InputOwner` | `bottom-row.md` | both | `[read]` |
| N11 | Register store | Unnamed, named, numbered and clipboard registers | `eng/world/registers.rs:69`, `:212` | `docs/editor.md` | both | `[read]` |
| N12 | System clipboard | Outside register, by terminal, platform command or bridge | `srv/startup/system_clipboard.rs` | `docs/your-terminal.md` | both | `[read]` |
| N13 | Undo history and step | A tree of closed edit groups, a position and a saved node | `core/history.rs:76`, `:206` | `history.md` | both | `[read]` |
| N14 | Repeat state | Last change, find, search; macros | `ed/repeat.rs:12`, `ed/dot.rs` | `state.md` `E-repeat` | both | `[read]` |
| N15 | Marks, jump list, changelist | Places to go back to, moved with edits | `ed/holders.rs`, `eng/world/jumps.rs:11` | `positions.md`, `jump-trail.md` | both | `[read]` |
| N16 | Key table | Rows of built-in bindings | `eng/keymap/mod.rs`, `bind/` | `docs/vim-compat.md` | both | `[read]` |
| N17 | User key maps | `[keys.normal/visual/insert]` entries | `gram/user_keys.rs`, `ed/user_keys.rs` | `user-keys.md` | both | `[read]` |
| N18 | Operator preview | The range a pending operator would take | `gram/resolve/` | R-vision §2.1 | both | `[read]` |
| N19 | Pane and tab page | Views of documents | `eng/world/panes.rs:65`, `tabs.rs:10` | `state.md` | both | `[read]` |
| N20 | Working folder | Root for relative names and pickers | `eng/world/mod.rs` `cwd` | `state.md` | both | `[read]` |
| N21 | Job and ticket | Background work bound to a key and a revision | `eng/effect/scheduler.rs:30`, `core/worker.rs:112` | `scheduler.md` | both | `[read]` |
| N22 | Language server, diagnostic | A process per language and root; its messages | `host/lsp/client/mod.rs:48` | `docs/editor.md` | both | `[read]` |
| N23 | Formatter | An outside command per language | `ed/format.rs` | `external-formatter.md` | both | `[read]` |
| N24 | Trust list | Projects whose own config may name commands | `eng/session/trust.rs:19` | `docs/editor.md` | both | `[read]` |
| N25 | Picker and filter query | A field, results, preview; AND/OR/NOT filters | `strop-picker/src/lib.rs:268`, `gram/query/` | `docs/search.md` | both | `[read]` |
| N26 | Collection | A buffer of hits from several files, editable | `ed/collections/mod.rs:80` | `docs/search.md` | both | `[read]` |
| N27 | Excerpt set and cohort receipt | A newer review buffer with pinned baselines; bytes before and after its commit | `eng/reducers/collect/excerpt_set.rs:117` | `excerpt-set.md` | both | `[read]` |
| N28 | Change review | Edits waiting to be accepted, applied and undone | `ed/changes/` | `replace-result.md` | both | `[read]` |
| N29 | Shell output buffer | Text of a command with followable places | `eng/reducers/shell/mod.rs` | README | both | `[read]` |
| N30 | Location | `path:line:col`, 1-based; `collet.loc.v1` for lists | Two parsers: `cli/ctl_command.rs:77`, `srv/startup/location.rs:74`. No list type | R-loops D4, C-15 §5.2 | both; the list is prose only | `[read]` |
| N31 | Remote destination | Host and path, over SFTP or a remote strop | `strop-remote/src`, `cli/on_host.rs`, `eng/session/remotes.rs:25` | `docs/remote.md` | both | `[read]` |
| N32 | Saved session | Open files, cursors, undo history per project | `eng/session.rs:70`, `:163` | `docs/editor.md:601` | both | `[read]` |
| N33 | Draft checkpoint | Unsaved text kept for after a crash | `ed/recovery/mod.rs:1-11`, `store.rs:68` | `unsaved.md` | both | `[read]` |
| N34 | Session server | An editor that outlives its window; one client | `srv/session.rs:107` | `bridge.md` `DETACH-*` | both | `[read]` |
| N35 | Control socket | Lets a process open, collect, reload, query | `srv/ctl.rs`, `cli/ctl_command.rs` | README | both | `[read]` |
| N36 | Tape (log) | Recorded events that replay to the same state | `core/trace/replay.rs:91` | `tape.md` | both | `[read]` |
| N37 | Configuration, theme | `config.toml`, `languages.toml`, colour roles | `eng/config.rs:45`, `core/theme.rs:124` | `docs/editor.md:190` | both | `[read]` |
| N38 | Protocol files | `.strop-lock-*`, `.strop-save-*`, `.strop-fs-*` beside user files | `core/fs/protocol.rs:18` | `docs/filesystem.md:135` | both | `[read]` |
| N39 | Install receipt | `.strop-install.json` | `cli/update.rs:26` | `docs/cli.md` | both | `[read]` |
| N40 | Embedded terminal | A shell in a pane | removed | `docs/remote.md:112`, `docs/git.md:122` | prose only | `[doc]` |
| N41 | Repository, HEAD, operation in progress | The repository strop works in, its current commit, and a merge or rebase under way | `host/git/repo.rs`, `host/git/status/operation.rs` | `docs/git.md`, R-git | both | `[read]` |
| N42 | Index, work tree, and the buffer: three states of one file | The three states git verbs move a file between | `host/git/status.rs`, `repo.rs:189-240` | `docs/git.md`, R-git | both | `[read]` |
| N43 | Status entry: staged, unstaged, untracked or conflicted | One row of git status | `strop-git/src/status.rs` | `docs/git.md`, R-git | both | `[read]` |
| N44 | Hunk | One block of a diff | `strop-git/src/diff.rs:55` | `docs/git.md`, R-git | both | `[read]` |
| N45 | Conflict block | Ours, theirs and base between markers | `strop-git/src/conflict.rs` | `docs/git.md`, R-git | both | `[read]` |
| N46 | Commit, log graph, blame line | What the log, history and blame show | `strop-git/src/log.rs`, `host/git/log.rs`, `memory.rs` | `docs/git.md`, R-git | both | `[read]` |
| N47 | Commit message draft | `.git/COMMIT_EDITMSG` as a buffer | `ed/git_work/porcelain.rs` | `docs/git.md`, R-git | both | `[read]` |
| N48 | Branch and upstream | A local branch and what it tracks | `host/git/status.rs:253`, `:424` | `docs/git.md`, R-git | both | `[read]` |
| N49 | Diff line as a thing to stage | A single added or removed line | none (`ed/git_work/keys.rs` stages file rows or hunks) | `docs/git.md`, R-git | prose only (R-git row 4) | `[doc]` |
| N50 | Rebase todo list | The list a rebase runs from | none | `docs/git.md`, R-git | prose only (row 12) | `[doc]` |
| N51 | Stash | Work set aside by git | none | `docs/git.md`, R-git | prose only (row 15) | `[doc]` |
| N52 | Remote repository as a target of fetch and push | Another copy of the repository | name and URL only, `host/git/repo.rs:40` | `docs/git.md`, R-git | prose only as a verb target (row 17) | `[doc]` |
| N53 | Tag | A named commit | shown in the log only | `docs/git.md`, R-git | prose only as a verb target (row 18) | `[doc]` |
| N54 | Worktree | A second work tree of one repository | read only, `host/git/status/operation.rs` | `docs/git.md`, R-git | prose only as a verb target (row 19) | `[doc]` |
| N55 | Reflog | Git's record of where refs were | none | `docs/git.md`, R-git | prose only (row 20) | `[doc]` |
| N56 | Folder listing and entry: file, folder, link, special | What a folder holds | `core/fs/listing.rs`, `core/workspace/directory.rs` | `docs/filesystem.md`, R-folder | both | `[read]` |
| N57 | Folder draft: an edited listing | Renames, creates, copies and deletes not yet applied | `eng/world/draft/mod.rs:136`, `compile.rs` | `docs/filesystem.md`, R-folder | both | `[read]` |
| N58 | Prepared batch and per-step receipt | The checked steps and what happened to each | `core/fs/batch.rs:37-361`, `ed/filesystem/mod.rs` | `docs/filesystem.md`, R-folder | both | `[read]` |
| N59 | Trash | The system Trash in the freedesktop layout | `host/fs/trash.rs` | `docs/filesystem.md`, R-folder | both | `[read]` |
| N60 | Marked set across folders | Entries marked in several folders | none | `docs/filesystem.md`, R-folder | prose only (R-folder row 12) | `[doc]` |
| N61 | Chosen paths returned to a caller | What chooser mode would return | none | `docs/filesystem.md`, R-folder | prose only (row 14) | `[doc]` |

61 rows: 51 in code and prose, 10 in prose only. N1 to N40 editor and files, N41 to N55 git, N56 to N61 folders.

## B. Outside actors

| id | Actor | What it can change, and when | What the code does about it | Mark |
|---|---|---|---|---|
| A1 | Another program or second editor | File bytes, existence, identity | Watcher `ed/notify/reconcile.rs:270-461`; baseline `host/fs/local/baseline.rs:44-63` | `[read]` |
| A2 | A program changing the tree under a folder buffer | Names, kinds | Draft sources carry observations (`eng/world/draft/compile.rs` `condition`); "the folder changed since :w; q, then :w again" (`ed/filesystem/mod.rs:210`); each step checks again, no-replace rename (`host/fs/local/execute.rs:356`, `:455`) | `[read]` |
| A3 | `git` binary | Commits, HEAD, work tree, refs | `ed/git_work/porcelain.rs`, `host/git/exec.rs` | `[read]` |
| A4 | Hooks | Stop or change a commit or switch | On for commit and switch; off for every other run (`host/git/exec.rs:178-190`, `core.hooksPath=/dev/null`) | `[read]` |
| A5 | Signing | Signs or fails a commit | Git's own; cannot ask for a passphrase (`docs/git.md:119-122`) | `[doc]` |
| A6 | Credential helpers | Fetch and push | No verb uses them today | `[doc]` |
| A7 | User and repository git configuration | Filters, line endings, identity, diff drivers | Applied by the binary; not applied by libgit2 staging and discard (#1275); diff drivers, fsmonitor and pager turned off for reads (`exec.rs:192-217`) | `[read]` |
| A8 | Another git process | Index, refs, operation state while a view is open | Index read again before each write (`status.rs:310`, `repo.rs:200`); refresh on a `.git` change (`ed/notify/reconcile.rs:178-194`); reads ask git to take no lock it can do without | `[read]` |
| A9 | Formatter | The text handed to it | `ed/format.rs:146-240` | `[read]` |
| A10 | Language server | Diagnostics, edits it asks for, answers to renames | `ed/lsp/routing.rs:90`, `ed/filesystem/mod.rs:29-32` | `[read]` |
| A11 | Remote host and network | Remote bytes, connection | `ed/remote/`, `strop-remote/src/transport` | `[read]` |
| A12 | Collet tools and shell | `stride` starts strop at a line; scripts call `strop ctl` | `collet/bins/stride/src/cli_init.rs:273` passes `+LINE` and drops the column; `ed/api.rs:459-547` | `[read]` |
| A13 | The person's config; a project's config | Keys, theme; formatter and server commands | `ed/user_keys.rs:57-92`; trust gate `ed/lsp/attach.rs:355` | `[read]` |
| A14 | Crash, kill, power loss | Stops between two steps | `ed/recovery/`; private stage and rename `host/fs/local/store.rs:227-295` | `[read]` |
| A15 | Terminal, window, other clipboard holder; release server | Size, focus, clipboard, disconnect; catalog and binary | `docs/your-terminal.md`, `bridge.md`; `cli/update.rs:397-500` | `[read]` |
| A16 | Clock | 150 ms chord, 3 s format, 10 s control, 600 s git | `ed/user_keys.rs:18`, `FMT-3`, `srv/ctl.rs`, `porcelain.rs:36` | `[read]` |

## C. Verbs

### C1. As shipped

**Families** (row counts by script, approximate) `[read]`

| Family | Table of origin | Rows |
|---|---|---|
| Motions, scrolling, jumps, server goto | `bind/moving.rs` | 44 |
| Normal editing: operators, puts, undo, macros, cursors | `bind/editing.rs` | 40 |
| Insert | `bind/insert.rs` (completion rows added elsewhere) | 4 |
| Visual | `bind/visual.rs` | 41 |
| Search in buffer | `bind/search.rs` | 6 |
| Leader | `bind/leader.rs` | 19 |
| Panes, suspend | `bind/panes.rs` | 12 |
| Git | `bind/git.rs` | 20 |
| Folder | `bind/folder.rs` | 5 |
| Pickers | `bind/pickers.rs` | 15 |
| Command line editing | `bind/cmdline.rs` (mostly by helper) | 27 |
| Ex: text, buffers, files, tabs, own | `tbl/{text,buffers,files,tabs,own}.rs` | 26, 5, 24, 9, 16 |
| Program forms | `cli/cli/mod.rs:15-120` | 18 |
| Control requests | `cli/ctl_command.rs` | 4 |

18 families, about 233 key rows, 80 Ex commands, 18 program forms, 4 control requests. Every Ex command refuses a range it does not take and an edit on a read-only buffer, from attributes in `tbl/mod.rs`. Exit statuses exist for program forms only: `0` on success, otherwise nonzero with one line (`docs/cli.md:71`) `[doc]`.

**Verbs that write files.** C = changes, O = observes, B = both. "Lose" = can discard or overwrite data. All `[read]`.

| id | Verb | Reads | Writes | Emits | Refuses when | C/O/B | Lose |
|---|---|---|---|---|---|---|---|
| V1 | `:w` `:up` `ZZ` `:wq` `:x` (`tbl/files.rs:19`, `:34`, `:49`, `:57`) | Buffer, baseline, disk | The file | "written" or notice | Write in progress or unconfirmed; no name; read-only; baseline moved; hard link; missing parent (`ed/io/save.rs:21-241`, `baseline.rs:6-63`) | B | no |
| V2 | `:w!` | Buffer, disk | The file, whatever it holds; a difference from disk is not looked for | "written" | Unconfirmed earlier write; hard link; missing parent | C | **yes** (reading 3) |
| V3 | `:w PATH`, `:w! PATH` | Buffer | A new name | "written" | Name exists, without `!`; remote from local | C | `!` only |
| V4 | `:wa` `:wqa` (`tbl/files.rs:27`, `:42`) | Dirty buffers | One store each, independent | "N buffers written", counted when the writes are **started**, before any has landed (`ed/ex/files.rs:60-68`); a write that fails later replaces the message. Buffers without a name are counted; collections, folder drafts and excerpt sets are skipped without a word | Stops at the first refused admission (`ed/ex/files.rs:43-80`) | C | `!` only |
| V5 | Collection `:w` (`ed/collections/write.rs:509-525`) | Edited sources | One store per source | "wrote N file(s); could not write X (reason)" | Per document, as V1 | C | no |
| V6 | Replace review `Enter` (`ed/changes/review.rs:170-259`) | Review, sources | One store per file | As V5 | File edited since, by name (`:201-203`) | C | no |
| V7 | Review `u`; undo last replacement (`:305-397`; `review/result.rs:391-450`) | Revisions, disk | Earlier text | "Cannot undo replacement: X …" | Still writing; any file moved on | C | no |
| V8 | Excerpt set `:w` `u` `Ctrl-R` (`ed/excerpt/commit.rs:22-164`) | Pinned baselines | Each target in turn | "applied N hunk(s) across M file(s)" | Open target at another revision; closed target with other bytes; remote | C | **yes** (G, Safety; reading 1) |
| V9 | Server rename `grn`, code action `gra` (`bind/moving.rs:276`, `:288`) | Server reply | Buffers, by review | Review | Stale reply; read-only | B | no |
| V10 | Folder draft `:w` then `y` (`bind/folder.rs:44`, `ed/filesystem/mod.rs:259-384`) | Listing, disk | Create, rename, move, copy, trash; on SSH, delete | One result per step | See the folder batch rules below | C | SSH delete is final |
| V11 | `:recover restore N`, `discard N` (`tbl/own.rs:194`, `ed/recovery/surface.rs:36-74`) | Draft store | Buffer; or removes the draft | Message | Bad number | C | discard |
| V12 | Draft checkpoint (automatic) | Dirty buffers | State folder (`ed/recovery/store.rs:83`) | nothing | Memory-only; remote without consent | C | no |
| V13 | Session save on quit (`ed/document/close.rs:147`) | Open files, history | State folder (`eng/session.rs:163`) | nothing | Policy off | C | replaces the last one |
| V14 | `:trust` (`tbl/own.rs:72`, `ed/io/native.rs:38`) | Project root | Trust file | Message | Already running; remote | C | no |
| V15 | Recent files, remote destinations (automatic) | Opens | `eng/session/recent.rs:29`, `remotes.rs:25` | nothing | No state folder | C | no |
| V16 | `--log[=PATH]` (`cli/cli/mod.rs:201`) | Events | A new log | Path | File exists | C | no |

**Git verbs that write.** All change the world `[read]`.

| id | Verb | Writes | Engine | Refuses when | Lose |
|---|---|---|---|---|---|
| V17 | Stage or unstage hunk `Space g s`, `Space g u` (`bind/git.rs:90`, `:102`) | Index | libgit2 | "unsaved changes — :w first, then stage" (`ed/git/verbs.rs`); stale card; remote | no |
| V18 | Status `s` `u` `-` `S` on file, hunk, section (`:138`, `:150`) | Index | libgit2 | Conflict markers: one file needs a second `s`, a batch skips them (`ed/git_work/keys.rs:186-225`) | no |
| V19 | Status `X` then `y` (`:174`, `keys.rs:302-350`) | Work tree: checkout from the index, rewrite of a hunk, or **permanent deletion** of untracked paths, folders included (`status.rs:343-377`). Several paths: stops at the first failure, earlier ones stay discarded (reading 1) | libgit2, file calls | Staged or conflicted row; the status view or its buffer moved on between `y` and launch (`ed/git_memory/jobs.rs:446`). The **content** of a whole file is not compared with what was shown | **yes** |
| V20 | `Space g X` in a file (`:114`, `ed/git/verbs.rs:52-141`) | **The buffer only**, as one edit | none | "hunk is staged — unstage first"; stale; non-UTF-8 | undoable |
| V21 | Commit `Space g c` `cc`, amend `ca` (`:30`, `:186`) | Commit, HEAD | `git commit` (`porcelain.rs:235-251`) | Nothing staged; conflicts left (`cc`); message already open; one running; closed unwritten = aborted | amend replaces the last commit |
| V22 | Switch or create a branch `Space g b` (`:42`) | HEAD, refs, work tree | `git switch` (`porcelain.rs:252-253`) | Git refuses | git's rules |

**Verbs that run processes, use the network or reach outside** `[read]`

| id | Verb | Writes | Refuses when |
|---|---|---|---|
| V23 | `:!cmd`, `Space !` (`tbl/text.rs:164`, `bind/leader.rs:18`) | Whatever the command does; output to `[Shell Output]` | Remote buffer: "no local fallback" |
| V24 | `:[range]!`, `!`, `\|`, `Space \|` (`bind/editing.rs:114`, `visual.rs:176`, `:440`) | Replaces lines with output, undoable | Read-only; remote |
| V25 | `:r FILE`, `:r !cmd` (`tbl/text.rs:179`) | Buffer | Remote |
| V26 | `Ctrl-Z`, `:suspend` (`bind/panes.rs:138`, `tbl/files.rs:197`) | Stops the process | – |
| V27 | `:format`, and on save with `auto_format` (`tbl/own.rs:90`, `ed/format.rs:250`) | Buffer | Untrusted project command; unnamed buffer with `{file}`; 3 s limit |
| V28 | `Space =` (`bind/leader.rs:6`) | Buffer, by the language server only | No server |
| V29 | Language server start (automatic) | A process | Untrusted; ambiguous root |
| V30 | `strop ssh://`, `:e ssh://`, `Space o`, `:remote` (`bind/leader.rs:66`, `tbl/own.rs:62`) | SSH connection; remote saves | Password prompts; connection pending |
| V31 | `--on-host` (`cli/on_host.rs:125`) | Installs strop on the host after `[y/N]` | Platform or version mismatch |
| V32 | `strop update` (`cli/update.rs:397-500`) | Replaces its own binary | No receipt; unknown channel; checksum mismatch |
| V33 | Yank, `"+` (`bind/editing.rs:462`) | System clipboard | Too large for the bridge (`BRIDGE-13`) |

**Verbs that can drop unsaved work** `[read]`

| id | Verb | Guard |
|---|---|---|
| V34 | `:q!` `ZQ` `:qa!` (`tbl/files.rs:65`, `:75`) | The `!`; plain forms name the files (`ed/feedback/notice/unsaved.rs:18-73`) |
| V35 | `:bd!` (`tbl/buffers.rs:37`) | The `!` |
| V36 | `:e!` (`tbl/files.rs:99`): dirty text or a folder draft | The `!`; plain says "unsaved changes — :e! to force" |
| V37 | `strop session stop --force` | Plain form refuses with the reason |
| V38 | `Ctrl-X` in Buffers (`bind/pickers.rs:66`) | "won't discard unsaved changes" (`docs/editor.md:256`) |
| V39 | Reload of a clean buffer (automatic, `ed/notify/reconcile.rs:296-364`) | Only when not dirty |

V1 to V39 change something. Others act on the editor or only observe (O): `:cd`, `:set`, `:theme`, `:tab-size`, `:indent-style`, `:detach`; `:explain`, `:ls`, `:marks`, `:jumps`, `:registers`, `:messages`, `:pwd`, pickers, blame, log, history, hover, hunk preview, undo tree.

**Folder batch rules (V10)** `[read]`. Refused before the review: two rows with one name; an entry with an empty name; a changed type; folder copy; links and special files; more than 512 steps (`eng/world/draft/compile.rs`, `core/fs/batch.rs:37`). A cycle such as swapping two names: "cyclic rename graph requires a private recovery strategy; no steps applied" (`batch.rs:259-275`). During apply, a step that needs a failed one is refused, independent steps still run, and an unconfirmed step stops the rest (`batch.rs:310-358`). There is no rollback.

No shipped verb restores from the Trash: `OperationKind::Restore` exists (`core/workspace/operation.rs:243`, `host/fs/trash/restore.rs:35`), and no code outside tests builds one. The person restores with the desktop's own tool.

**Entry points** `[read]`. `strop [FILE|DIR|ssh://|-]` with `-R`, `+LINE`, `--theme`, `--log`, `--log-content`; `--on-host`; `--ui-stdio`; `headless`; `replay`; `export`; `session serve|attach|list|stop`; `ctl open|collect|reload|status`; `compat`; `config`; `update [--check]`; `help`; `version`. `docs/cli.md` has no row for `ctl`, `--on-host`, `--ui-stdio`, `--frames=` or `--bridge-log=`.

### C2. In prose, not shipped; shipped, not in prose

**Git task list** (R-git, "required coverage"). State is the RFC's `[doc]`; the last column was spot-checked against the code `[read]`.

| id | Row | State | Command or gap |
|---|---|---|---|
| GT1 | Status | shipped | `Space g g` |
| GT2 | Stage, unstage, discard by file | partly | `s` `u` `-` `X`; converted paths wrong, #1275 |
| GT3 | The same by hunk | partly | `Space g s/u/X`, status keys; #1275 |
| GT4 | The same by line | not shipped | `no file or hunk here`; #1242 |
| GT5 | Commit and amend | shipped | `Space g c`, `cc`, `ca` |
| GT6 | Fixup | not shipped | #1243 |
| GT7 | Log graph | shipped | `Space g l` |
| GT8 | File and line history | shipped | `Space g h`, also in Visual |
| GT9 | Blame | shipped | `Space g B` |
| GT10 | Branches: create, switch | shipped | `Space g b` |
| GT11 | Branches: rename, delete, upstream | not shipped | #1244 |
| GT12 | Rebase with todo; continue, skip, abort | partly | named in the status head; conflicts resolvable; #1247, #1246 |
| GT13 | Merge | partly | named; a commit concludes it; #1248, #1246 |
| GT14 | Conflict resolution | shipped | `Space a` Keep ours, theirs, both; then `s` |
| GT15 | Stash | not shipped | #1250 |
| GT16 | Cherry-pick and revert | partly | named only; #1249, #1246 |
| GT17 | Fetch, pull, push, push with lease | not shipped | ahead and behind shown; #1251, #1252 |
| GT18 | Tags | not shipped | shown in the log; #1253 |
| GT19 | Worktrees | not shipped | #1254 |
| GT20 | Reflog | not shipped | #1255 |

7 shipped, 5 partly, 8 not shipped, of 20. GT14 is counted as shipped although its last step, staging, is GT2.

**Folder task list** (R-folder, "required coverage"). Marks as above.

| id | Row | State | Command or gap |
|---|---|---|---|
| FT1 | Tree navigation | shipped | `Enter`, `-`, `Ctrl-O` |
| FT2 | Sorting | not shipped | always by name; #1256 |
| FT3 | Hidden-files toggle | shipped | `g.` |
| FT4 | Ignored-files toggle | not shipped | #1257 |
| FT5 | Symlink display | partly | colour only; #1258 |
| FT6 | Permission display | not shipped | #1258 |
| FT7 | Create | shipped | `o`, `:w`, `y` |
| FT8 | Rename and move | partly | not links, hard-linked or special files; #1259 |
| FT9 | Copy | partly | files only; #1260 |
| FT10 | Delete and trash | partly | not links, hard-linked or special files; #1259 |
| FT11 | Bulk rename and move by editing | shipped | any edit, one review |
| FT12 | Marks across folders | not shipped | cut and paste across folders is a copy and a separate delete; #1261 |
| FT13 | Text preview | not shipped | #1262 |
| FT14 | Chooser mode | not shipped | #1263 |
| FT15 | Change directory on exit | not shipped | #1264 |
| FT16 | Large folders without blocking | partly | shown when done; stops at 100,000; read-only above 512; #1265 |

4 shipped, 5 partly, 7 not shipped, of 16.

R-git says what shows a git row: "a test that drives the keys against a real repository and compares the result with what the `git` binary reports", for each missing or partial row. R-folder has no such sentence, and neither says it for the rows already called present. R-git took rows 2, 3, 4, 5, 13 and the switch in row 10 from scripted runs, R-folder links and ignored entries; the other rows from the manual and the named module `[doc]`.

**Other prose without a verb** `[read]`: `ys` `cs` `ds` and marks on `m` (R-grammar; the gap is stated in `AGENTS.md` doctrine 1); `strop git` (#1238); chooser mode (#1263); folder on exit (#1264); `:loc` and `Space y l` (#1215).

**Shipped without prose** `[read]`: `docs/cli.md` has no row for `ctl`, `--on-host`, `--ui-stdio`, `--frames=` or `--bridge-log=`; `STROP_SOCKET` in child processes (`core/process.rs:18`) is in the decision log only.

**Scheduled for removal, still shipped** `[read]` (sizes are `wc -l`, tests included)

| Feature | Ticket | Where and size | Reached by | State |
|---|---|---|---|---|
| SFTP mode | #1224 | `strop-remote` 5,444; `ed/remote` 1,468; `host/git/remote` 797 | the default for `strop ssh://`; `Space o`; `:remote` | stands |
| Query compiler | #1227 | `gram/query` 2,131; user `strop-picker/src/query` 5,319 | picker fields, `:filter` | stands |
| `strop update`, `strop export` | #1228 | `cli/update.rs`; the `export` form | the program forms | stands |
| Folder buffer | #1225 | `ed/filesystem` 3,161; `ed/directory` 1,145; `eng/world/draft` 1,036 | `Space e`, `strop DIR`, `:e DIR` | reversed by R-loops D1 |
| Log graph, branch manager | #1226 | `ed/git_memory` 3,039; `ed/git_work` 1,937 | `Space g l`, `Space g b` | reversed by R-loops D1 |

R-loops D1: "The decommissioning RFC's other cuts stand: Track-A SFTP (#1224), the Boolean query compiler (#1227), and `strop update` and `strop export` (#1228)." Evidence on the other side for SFTP: #423 asked for the same removal and was closed as not planned on 2026-12-28, citing two accepted RFCs. R-workspace: deleting it "would remove agentless SSH/SFTP editing on non-`x86_64` or unmanaged remote hosts"; "Rejected by maintainer directive". R-tui `REMOTE-1` keeps it as the fallback when the host has no strop. R-cut does not list either as superseded `[doc]`.

### C3. Where prose and code disagree

| id | Prose says | Code does | Reproduced? | Filed as |
|---|---|---|---|---|
| X1 | "`:w` writes every target atomically" (`README.md:113-114`); "the entire cohort aborts with zero partial edits or disk writes" (`excerpt-set.md:25`) | the loop stops at the first failed file and earlier files stay written (`ed/excerpt/commit.rs:43-57`) | `[read]` | #1230 |
| X2 | a store never overwrites a moved baseline unless forced (`FS-6`); excerpt `:w` checks every baseline (`EXCERPT-1`) | the excerpt store runs with `force: true` and no baseline after its own check (`ed/excerpt/commit.rs:273-286`) | `[read]` | #1230 |
| X3 | new keys "join the merged prefix-free tries" (R-loops, R-git, R-folder) | no check for prefixes exists; a user chord can shadow or be unreachable (reading 2) | `[read]` | #1230 |
| X4 | operations that depend on git configuration run "the `git` binary, always" (R-git D2); libgit2 "for git hot paths" (`AGENTS.md:214`) | staging and discarding go through libgit2 or raw bytes, without filters (`host/git/status.rs:308-420`, `repo.rs:189-240`) | `[doc]` run on v0.85.4 in the issue | #1275 |
| X5 | `:terminal`, `Space t` (`docs/remote.md:112-114`, `docs/git.md:122`), a terminal under `Space a` (`docs/filesystem.md`) | the terminal was removed | `[read]` | #1218 |
| X6 | `gq` is "Not yet" (`docs/editor.md:381`) | `gq` ships (`bind/editing.rs:102`) | `[read]` | #1218 |
| X7 | "the keys are fixed" (`docs/vim-compat.md:496`); "six settings" (`docs/editor.md:190`) | `[keys]` ships (`ed/user_keys.rs`) | `[read]` | #1218 |
| X8 | `gf` is missing (`docs/vim-compat.md:483`) | works in shell output and excerpt sets | `[read]` | #1218 |
| X9 | search supports back-references (`docs/search.md:215`); `AGENTS.md` doctrine 1 says that they are refused | refused (`gram/query/parse/atoms.rs:452-456`) | `[read]` | #1218 |
| X10 | a save passes only the modification time (`fs.md:92`, `:158`) | it passes identity and content too (`ed/io/save.rs:553-584`) | `[read]` | not filed |
| X11 | search, replace and `ctl collect` open an excerpt set (`excerpt-set.md:9-14`) | only a server `applyEdit` does; the other two constructors have test callers only (`ed/lsp/routing.rs:90`) | `[read]` | not filed |
| X12 | the relational model is "wired into CI in `#1217`" (`AGENTS.md:161`) | #1217 is open | `[read]` | #1217 |
| X13 | atomic multi-file `:w` (X1) | `replace-result.md` ("no claim of atomic multi-file disk writes") and `edit.md` ("Atomic change across several documents is not provided") say the opposite | `[read]` | not filed |
| X14 | `:wa` reports "N buffers written" (V4) | the count is of writes started | `[read]` | not filed |
| X15 | `strop ssh://` uses strop on the host and falls back to SFTP (R-tui `REMOTE-1`); SFTP is deleted (R-cut D3) | `strop ssh://` uses SFTP; `--on-host` is separate | `[read]` | #1224 (the removal; the two RFCs against it are not mentioned there) |
| X16 | `docs/remote.md:3`: "Nothing is installed on the host" | `--on-host` installs strop after `[y/N]` (`cli/on_host.rs:125`) and is not in that page's opening | `[read]` | #1218 |

16 rows: 12 with an issue, 4 without (X10, X11, X13, X14). This change files none.

**Engine by operation** (for X4) `[read]`

| Operation | Engine in code | Against R-git D2 |
|---|---|---|
| Status, gutter, branch list, remotes, one commit's file diff | libgit2 (`host/git/status.rs`, `gutter.rs`, `repo.rs`) | follows |
| Commit, amend, switch, create branch | binary, hooks on (`host/git/exec.rs:182-184`) | follows |
| Log, history, blame | binary, hooks and drivers off | allowed, "either" |
| Stage file | libgit2 `add_path`, `add_all` (`status.rs:308-324`) | does not follow for filter drivers (#1275: "Staging a whole CRLF file is correct") |
| Stage or unstage hunk | raw bytes into the index blob (`repo.rs:189-240`) | does not follow for filters or line endings |
| Discard file | libgit2 checkout (`status.rs:355-364`) | does not follow for filter drivers |
| Discard hunk | raw bytes into the work file (`status.rs:371-420`) | does not follow for filters |

Staging through libgit2 also runs no `post-index-change` hook (R-git D2) `[doc]`.

## D. Composition

| id | Producer or first | Consumer or second | What happens | Documented, tested | Tried? | Mark |
|---|---|---|---|---|---|---|
| P1 | Operator | motion or object × count × register | One resolver for preview and action | Documented; tested against Neovim | not run | `[read]` |
| P2 | Cursors | editing rows | Each row declares `Each`, `One(reason)` or `NoEdit`; a missing one fails a table test (`eng/keymap/cursors.rs`) | Documented; tested | not run | `[read]` |
| P3 | Cursors | filter, `&`, `gi`, `R`, block, clipboard yank | Primary only, and says "1 of N cursors" (`cursors.rs`, `ed/normal.rs:177-183`) | Special-cased | not run | `[read]` |
| P4 | `.` | count, Visual extent, numbered put | One typed last change (`ed/dot.rs:1-13`) | Tested; block and Visual `A` open (#276, #277) | not run | `[read]` |
| P5 | `:g`, `:v` | command | One undo step (`HIST-9`); nested refused "cannot do :global recursive" (`ed/ex/global.rs`) | Tested | not run | `[read]` |
| P6 | `:s///c` inside `:g`, `:norm`, `:cdo`; two Ex commands joined by a bar |  | Refused; unsupported | Documented | not run | `[doc]` |
| P7 | Count | leader row | Repeats it: `3 Space g l` opens three logs (#300) | Possible; open | not run | `[doc]` |
| P8 | Count | status key | Becomes a refused edit (#301) | Possible; open | not run | `[doc]` |
| P9 | User key | other key | Reading 2 | Undocumented, untested | not run | `[read]` |
| P10 | User key right side | user key | Never expands (`ed/user_keys.rs:98-100`) | Documented; tested (`T/user_keys.rs:29`) | not run | `[read]` |
| P11 | Undo | several files | Only from the owning review or excerpt set | Tested (`T/multifile_excerpt.rs:222`) | not run | `[read]` |
| P12 | Collection edit | direct edit of a source | Both kept | Tested with seeds (`ed/collections/tests/convergence.rs:216`) | not run | `[read]` |
| P13 | SSH | replace, staging, commit, branches, shell | Refused by name | Documented; `ed/changes/review/prepare.rs:98`, `ed/git/verbs.rs` | not run | `[read]` |
| P14 | `--on-host` | all of the above | The remote strop does it locally | Documented; `crates/strop/tests/remote_ssh/on_host.rs` | not run | `[read]` |
| P15 | Git buffers | motions, search, yank | Ordinary read-only text; a yanked hunk is a patch | Documented | not run | `[doc]` |
| P16 | Folder rename | open buffer | Buffer follows, keeps text and undo | Documented; refused when another draft or an open document holds the target (`ed/filesystem/reconcile.rs:98-111`) | not run | `[read]` |
| P17 | Folder rename | language server | Server asked first; its edits join | Code `ed/filesystem/lsp_rename.rs` | not run | `[read]` |
| P18 | Folder copy | unsaved source | Refused "write it first" (`draft/editing.rs:99-102`) | Documented | not run | `[read]` |
| P19 | Cut in one folder | paste in another | A copy and a separate delete | Documented | not run | `[doc]` |
| P20 | Stage | unsaved buffer | Refused | Documented | not run | `[doc]` |
| P21 | Discard from status | open dirty buffer | File changes, buffer kept and marked (`files_rewritten`, `ed/notify/reconcile.rs:204`) | Clean case tested (`git_flows/work/status.rs:263`); dirty case not found | not run | `[read]` |
| P22 | Branch switch | dirty buffer | Kept and "marked as changed on disk" | Documented | not run | `[doc]` |
| P23 | Git in a shell | status view | Refreshes on `.git` change and focus | Documented | not run | `[doc]` |
| P24 | Compiler or `rg` text | `ctl collect`, `ctl open`; `strop -` | Becomes a collection, a place, a read-only buffer | Tested (`crates/strop/tests/ctl.rs`) | not run | `[read]` |
| P25 | strop's log | replay | Same state | Tested (`crates/strop/tests/tapes.rs:205`) | not run | `[read]` |
| P26 | Shell inside strop | strop | `STROP_SOCKET` in child environment (`core/process.rs:18`) | Code and decision D-133; no user manual | not run | `[read]` |

**Seam with Collet** (R-loops D4; R-design; C-15 section 5; collet-dev/collet#65) `[read]` for both repositories' code, `[doc]` for intent

| id | What | strop today | Collet today |
|---|---|---|---|
| L1 | Split: strop owns what changes the repository or the tree; `seam` and `stride pick` only read | git and folder writes ship in part (GT, FT) | both documents say the same |
| L2 | `path:line:col` into a new strop | `a.rs:42:7` is read as file `a.rs:42`, line 7, also when a file of that whole name exists (`srv/startup/location.rs:136-156`); #1215 | `__collet_edit_loc` passes `+LINE` and drops the column (`bins/stride/src/cli_init.rs:273`) |
| L3 | The same into a running strop | ships: `strop ctl open`, `collect` (`cli/ctl_command.rs:77-115`) | nothing calls it |
| L4 | Unit of the column | bytes (`docs/scripting.md:69`; `ByteColumn` in `ed/api.rs`) | `collet.loc.v1` says 1-based and names no unit (`crates/collet-schema/src/loc.rs`) |
| L5 | Location lists, `collet.loc.v1` | not read or written anywhere in `crates/`; #1240 | written by `reel locs`, read by `seam` |
| L6 | Location out of strop | no verb; `"%` gives the name only; #1215 | wanted by C-15 section 5.2 |
| L7 | Git status from the shell, and back | `strop DIR` ships; no `strop git`; no cold-start budget for either; #1238, #1239 | wanted by C-15 section 5.4 |
| L8 | Chooser mode, paths back to a caller | none; #1263 | wanted by collet-dev/collet#65 |
| L9 | Folder on exit | none; #1264 says `stride` provides the shell function | no Collet document or issue mentions it |
| L10 | Same roles, palettes, glyphs, design version | own constants; #1237, #1267 to #1272 | the shared crate is accepted, not extracted (C-16 D2) |
| L11 | Git engine rule | R-git D2; staging differs (X4) | C-15 section 5.7 states the same rule |

## E. Refusing states

| id | State | How it is reached | Way out the tool offers | Issue, with state | Mark |
|---|---|---|---|---|---|
| R1 | Dirty, file changed on disk | Another program | `:e!` or `:w!` (`ed/feedback/notice/disk.rs:8-50`) | – | `[read]` |
| R2 | Dirty, file deleted | Another program | `:w!` or `:bd!` | – | `[read]` |
| R3 | Write in progress | A save not yet answered | Wait | – | `[read]` |
| R4 | Write unconfirmed | Answer lost after the rename may have happened | Next `:w` verifies first, also with `!` (`ed/io/save.rs:174-179`) | – | `[read]` |
| R5 | Folder step unconfirmed | Same | Checked on disk, never repeated; `:qa!` quits with an error status | – | `[read]` |
| R6 | Folder draft pending | Edited names | `:w` and `y`, or `:e!` | – | `[read]` |
| R7 | Folder changed since the review | Another program | `q`, then `:w` again | – | `[read]` |
| R8 | Folder swap or cycle | Two names exchanged | By way of a third name, in two writes; message does not say so | – | `[read]` |
| R9 | Link, hard-linked or special entry | File layout | None in strop (#1259) | #1259, open | `[read]` |
| R10 | Folder over 512 entries | Size | `:filter` it down | – | `[read]` |
| R11 | Hard-linked save target | File layout | None in strop; policy open (#53) | #53, open | `[read]` |
| R12 | Read-only buffer | `-R`, `:view`, mode, generated | `:set noro` for the command case; else `:explain` | – | `[read]` |
| R13 | No name; or save-as name exists | Scratch; disk | `:w NAME`; `:w! NAME` | – | `[read]` |
| R14 | Dirty at quit | Edits | `:wqa`, or `:qa!` | – | `[read]` |
| R15 | Untrusted project command | Project `languages.toml` | `:trust` | – | `[read]` |
| R16 | Formatter failed or timed out | Outside tool | Saved unformatted, with a warning (`FMT-1`) | – | `[read]` |
| R17 | Nothing staged; message already open; git running | Git work order | Stage; finish the message; wait | – | `[read]` |
| R18 | File with conflict markers | Merge | `Space a`, or a second `s` | – | `[read]` |
| R19 | Merge, rebase, cherry-pick or revert in progress | Started in a shell | Merge: resolve and commit. Others: **a shell** (#1246) | #1246, open | `[read]` |
| R20 | Hunk staged, or buffer unsaved | Work order | Unstage; `:w` | – | `[read]` |
| R21 | Diff moved on | File or index changed | "the file changed since this diff was taken"; view refreshes | – | `[read]` |
| R22 | Hook or signing failed | Repository or key | Git's words; fix outside. Passphrase prompts impossible | – | `[read]` |
| R23 | Replace review stale, or cannot be undone | A file moved on | Files named; search again or undo by hand | – | `[read]` |
| R24 | Excerpt target diverged | Edit or outside write | Whole commit refused; `q` discards | – | `[read]` |
| R25 | Recovered draft offered | Earlier crash | `r`, `o`, `d`, `e` | – | `[read]` |
| R26 | Remote not connected or needs a password | Network, SSH | Reconnect; prompts unsupported (`docs/remote.md:49`) | #1224, open | `[read]` |
| R27 | Session has unsaved work | `session stop` | `--force`, or attach | – | `[read]` |
| R28 | Log from another version | `strop replay` | Record again (`TAPE-4`) | – | `[read]` |
| R29 | No install receipt | Package manager | Message names the way | – | `[read]` |
| R30 | User chord that cannot be reached | Prefix overlap | **None, and nothing is said** | #1230, open | `[read]` |

30 rows. By hand, outside strop: R9, R11, R19 (except a merge) and R22.

**Reading 2: user key prefixes** `[read]`
- `gram/user_keys.rs:403-449` and `ed/user_keys.rs:57-92` check each entry alone. **A binding that is a prefix of another, user or built-in, is accepted with no warning.** Lookup lets the longer chord win (`match_chord`, `gram/user_keys.rs:464-486`).
- User against user, Normal: the short one waits without a timeout, runs when the next key does not extend it, and is dropped by Esc (`ed/user_keys.rs:242-245`, `:295-306`).
- User key `g` alone: runs at once and shadows every built-in `g…` (`:264-271`).
- Short user key on `Space`, `g`, `[`, `]` or `Ctrl-W` with a longer user chord under it: the short one never runs (`:178-187`, `:273-278`).
- User chord below a complete built-in (`g g x`): unreachable, `gg` runs (`:274-277`).
- Insert: the first key of a two-key chord is held 150 ms, then typed as is, so a one-key binding on it never runs (`:167-176`, `:337-360`).
- `KEYS-1` promises refusal per entry and no recursion and is silent on prefixes. No test covers an overlap. #1230 is open.

## F. Converging verbs

| id | Verb | Claim and where | Test that exercises it | Mark |
|---|---|---|---|---|
| C1 | Format twice | `FMT-2`: equal output changes nothing | `T/external_formatter.rs:168`; that a real tool gives equal output the second time is the tool's property | `[read]` |
| C2 | Undo then redo, redo then undo | `HIST-2` | Lean `undo_redo_inverse`, `redo_undo_inverse`; `T/state_machine.rs:398` | `[read]` |
| C3 | k undos then k redos after a jump | `HIST-5` | Lean `undo_k_redo_k_inverse` | `[read]` |
| C4 | Undo to the saved text clears "modified" | `HIST-11` | `ed/tests/undo_tests.rs` | `[read]` |
| C5 | Reload without a change | not stated | not found (`ed/notify/tests.rs:164` covers a changed file) | `[read]` |
| C6 | Replay or record twice | `TAPE-1` | `crates/strop/tests/tapes.rs:144`, `:205` | `[read]` |
| C7 | Reflow `gq` twice | not stated | not found (`T/reflow.rs` runs it once) | `[read]` |
| C8 | Collection edits against source edits | `docs/search.md` | `ed/collections/tests/convergence.rs:216` | `[read]` |
| C9 | Replace, then undo it | `replace-result.md` | `crates/strop/tests/change.rs`, conformance `replace-undo` | `[read]` |
| C10 | Stage then unstage | not stated | no round-trip test found | `[read]` |
| C11 | Discard hunk in a file, then `u` | `docs/git.md` "`u` brings it back" | `git_flows/memory.rs:354` `hunk_discard_undoes_byte_exact` | `[read]` |
| C12 | Folder rename there and back | not stated | not found | `[read]` |

## G. Evidence for each menu entry

#### Safety
Ingredient present: yes (N1, N5, N42, N57; A1, A8; V1 to V39). Each plain save checks a baseline (`FS-6`, `FS-10`); folder changes are reviewed first.
Failures it would have caught:
- Forced write, V2 (reading 3): a difference from disk is not looked for and the message is "written". Not filed. `[read]`
- Partial group write, V8 (reading 1). #1230, open. `[read]`
- Excerpt store without a baseline (X2): a write that lands between the check and the store is overwritten. #1230, open. `[read]`
- Status discard of a whole file, V19: the file is not compared with what was shown, while a hunk discard is (`host/git/status.rs:343-369` against `:374-398`). Not filed. `[read]`
- Status deletes untracked paths, folders included, for good (`remove_dir_all`, `status.rs:348`); the prompt is "delete untracked NAME? y confirms" and does not say so. The folder view sends the same paths to the Trash. Not filed. `[read]`
- A status discard of several files that fails midway names the failure and not the files already discarded (`eng/reducers/git/types.rs:121-141`, `ed/git_memory/jobs.rs:559-571`). Not filed. `[read]`
- #886 a same-second replacement was overwritten; closed as completed, fault still in code: not checked. #456 discard wrote in place; closed as completed, fixed: discard goes through the store. `[doc]`

Evidence that exists:
- example tests for a refused save and for force: `editor/io/store_tests.rs` (named by `FS-6`) `[read, not run]`
- example test for a conflict found before the first write: `T/multifile_excerpt.rs:135` `[read, not run]`
- none for a failure midway, for a forced write over an unseen change, or for a stale whole-file discard

**Reading 3: forced write** `[read]`. A local `:w!` carries its baseline, and the checks that use it return at once under force (`host/fs/local/baseline.rs:26-58`; `ed/io/save.rs:553-584`). The message is "written" (`save.rs:347-352`) and the external-change mark is cleared (`:333`). The person is told earlier only if the watcher or a refused plain `:w` noticed: "... changed on disk; your edits are kept", with `:e!` and `:w!`. Still checked under force: a change between preparing and opening the destination (`host/fs/local/store.rs:103-113`), link count, parent, an unconfirmed earlier write. **Not** checked under force: a change while the new file is staged (`store.rs:165-168`). Remote `:w!` expects any state (`ed/remote/save.rs:110-119`). The documents say force overwrites: `FS-6`; `docs/filesystem.md`, "`:w!` writes your buffer over the disk version".

**Reading 1: group writes** `[read]`. Nothing rolls back.

| | Excerpt set (`ed/excerpt/commit.rs`) | Batch write (`ed/changes/write.rs`) | Status batch (`eng/reducers/git/types.rs:121-141`) |
|---|---|---|---|
| Used by | edits a language server asks for | collection `:w`, project replace, review undo | stage, unstage, discard of several files |
| Check before | all targets; any divergence refuses all (`:314-340`). An open target is checked by revision, not disk | each document, by the ordinary save | none per file |
| One fails after others succeeded | the loop stops (`:51-55`); earlier files stay written, later ones untouched | others continue; failed ones stay modified in their buffers | stops; earlier files stay done |
| Message | "excerpt write failed", with the failing file and not the ones written; the server is told `applied: false` | "wrote N file(s); could not write X (reason)" (`:98-113`): failed files by name, written ones by count | "discard failed: ...", with the failing file |
| Undo of the partial result | no cohort receipt (`:58-72` comes after the loop). A target open in a buffer has its own undo; a closed one has none | review undo, per document | none for a discard |
| Undo itself | the cohort's undo and redo use the same loop and can stop midway (`:95-112`, `:135-152`) | per document | – |
| Test for a failure midway | none found | none found | none found |

`:wa` (V4) and folder batches (V10) are further group paths: `:wa` starts independent saves; a folder batch gives one result per step.

#### Controllability
Ingredient present: yes (R1 to R30).
Failures it would have caught: #1109 a silent server held `:w` for ever, closed as completed, fault still in code: not checked `[doc]`; R9, R11, R19, R22, R30 have no way out in strop `[read]`.
Evidence that exists: TLA+ model with a mutant for session exit (`DETACH-9`) `[read, not run]`; none over the whole set.

#### Faithfulness
Ingredient present: yes (N5, N7, N42, N43, N56; A1, A2, A8).
Failures it would have caught:
- #1275 staging a path with a filter, or a hunk of a CRLF file, writes an index entry that differs from `git add`. The status diff compares unconverted content, so the view does not show this. Open, confirmed by a run on v0.85.4. `[doc]`
- Excerpt `:w` on an open file compares the buffer's revision and not the disk, then clears the external-change mark (`ed/excerpt/commit.rs:324-329`, `:398`). Not filed. `[read]`
- "N buffers written" before any write landed (X14). Not filed. `[read]`
- Status shows an untracked file by name only, so a change of its content does not change the row. Not filed. `[inferred]` from `docs/git.md` and V19
- #1085 and #571 own write taken for someone else's; #1211 a cut-short log shown as whole; #238 blame on the wrong line. Closed as completed; fault still in code: not checked. `[doc]`
- Files open from outside the project folder: notices unclear, #258, open. `[doc]`

Evidence that exists: example tests for reload, marks and the git refresh (`ed/notify/tests.rs`, `git_flows/work/status.rs:263`) `[read, not run]`; none that compares two states an observer has to tell apart.

#### Closure
Ingredient present: yes (P24, P25, P26; L1 to L11).
Failures it would have caught: #1215 a column is lost at start, open; #1240 no list form, open `[read]`; the unit of a column is not agreed (L4), not filed `[read]`.
Evidence that exists: example tests for `strop ctl` (`crates/strop/tests/ctl.rs`) `[read, not run]`; none across the two tools.

#### Idempotence and determinism
Ingredient present: yes (C1 to C12; N36).
Failures it would have caught: #300 a count opens three logs, #277 Visual `A` repeats as `i`, #284 cursor one place off after undoing a put; all open `[doc]`. One binding acts differently because of another (reading 2) `[read]`.
Evidence that exists: undo and redo inverse, proved for kernel functions (`undo_redo_inverse`, `redo_undo_inverse`); property-tested convergence of collections with seeds (`ed/collections/tests/convergence.rs:216`); example tests for replay (`crates/strop/tests/tapes.rs`) `[read, not run]`.

#### Coverage
Ingredient present: yes. Two classes written by the owner: 20 git rows (GT) and 16 folder rows (FT). R-git: "Complete means the task list, not parity with lazygit."
Failures it would have caught: 13 of 20 git rows and 12 of 16 folder rows are not wholly shipped `[doc]`; #298 `Space g X` on an untracked file does nothing and says nothing, open `[doc]`.
Evidence that exists: scripted runs recorded by the RFCs for some rows (C2) `[doc]`; example tests per feature; none organised by row.

#### Minimality
Ingredient present: yes, as overlapping families.

- Excerpt set, collection, change review. `:format`, `Space =`, format on save.
- `Space g X`, status `X`. Status delete, folder `dd`.
- `ctl collect`, `:copen`, `Ctrl-O`. `Space f`, `Space b`, `:ls`, `:b`.
- SFTP mode, `--on-host`. `strop session`, `:detach`, `Ctrl-Z`. `:!`, `!`, `|`, `Space !`.
- `Space g l` and `git log | seam`; folder view, `Space f` and `stride pick` (R-loops D4 "can therefore both exist").
- Two git engines; two location parsers; two fuzzy scorers and two syntax engines across strop and collet (C-16 §1).

#### Recurring, outside the menu: exact undo; preview agrees with action
Exact undo: `HIST-2` to `HIST-5`, `EXCERPT-2`, replacement undo, hunk discard. Folder batches, commits and status discards have no undo verb. #284, open `[doc]`.
Preview agrees with action: operator preview, replace pairs, the folder review ("The review shows the prepared batch itself, and `y` runs that batch", R-folder), the `X` prompt. #967, closed `[doc]`.

## H. Recurring concerns that fit no entry

| id | Concern and where it shows | Mark |
|---|---|---|
| H1 | Hostile text on screen: invisible direction marks pass the filter (`core/layout.rs:32`; #1216, open). Branch names, file names and subjects are untrusted (R-git, R-folder). | `[doc]` |
| H2 | Running commands a project names needs trust (`FMT-1`); reads run nothing from a repository's config (`docs/git.md:125`). | `[doc]` |
| H3 | Privacy of logs and drafts: `TAPE-10`; consent for remote drafts. | `[doc]` |
| H4 | One client at a time, and message order with the window (`DETACH-*`, `BRIDGE-*`; TLA+ with mutants). | `[doc]` |
| H5 | Fidelity to Neovim: comparison with an outside program. | `[doc]` |
| H6 | Same roles, colours and keys as collet's tools: "Conformance is an audit" (R-design D3; C-16 §5). | `[doc]` |

**Speed and drawing claims**

| Claim | Where | Check in the repository |
|---|---|---|
| "Typing never waits" | README:109, `docs/editor.md:43` | `bench input_frame`, `line_1mb`, `frame` (`srv/bench.rs:391`, `:438`, `:720`); `crates/strop/tests/bench_smoke.rs`; budgets not read |
| "input→render never crosses an `await`" | `AGENTS.md` doctrine 3 | Not checked. Excerpt commit writes files on the editor's own turn (`ed/excerpt/commit.rs:45-57`) |
| Doors have a cold-start budget | R-loops D3: "states no number on purpose" | `bench cold_start` exists, not for doors |
| 150 ms chord; 3 s formatter | `user-keys.md:35`, `FMT-3` | `T/user_keys.rs:70`, `T/external_formatter.rs:217` |
| Same frames in terminal, pipe and headless | `SESS-4` | `crates/strop/tests/conformance/` |
| Hunk, file list and location look the same as in `seam` | R-loops D4, C-16 §5 | none yet (#1237) |

Checks were found by name `[read]`; none was run.

## I. Strong statements in the project's documents

| id | Statement | Where | What backs it | Mark |
|---|---|---|---|---|
| S1 | "`:w` writes every target atomically and `u` undoes the whole cohort" | README:113-114 | Tests for refusal before writing and for the round trip; nothing for failure midway; code differs (reading 1) | `[read]` |
| S2 | "the entire cohort aborts with zero partial edits or disk writes" | `excerpt-set.md:25` | The same; holds for a divergence found before writing | `[read]` |
| S3 | "no claim of atomic multi-file disk writes" | `replace-result.md` Rules | The opposite statement, for the other path | `[read]` |
| S4 | "any other difference is a bug" | README:121 | Neovim comparison tests | `[read]` |
| S5 | "translated to Lean 4 and proved correct there" | README:146 | Lean proofs in `proofs/Kernel`; scope is `strop-kernel` | `[read]` |
| S6 | "The preview cannot lie" | `AGENTS.md` doctrine 2 | One resolver; `T/state_machine.rs:398`; #967 was a counterexample in replace | `[read]` |
| S7 | "Nothing is overwritten" | `docs/filesystem.md` (local and SSH) | No-replace rename; folder tests; its own caveat on other programs | `[read]` |
| S8 | "it never makes the change twice" | `docs/filesystem.md:128` | `FS-10` tests | `[read]` |
| S9 | "one key never throws away two layers of work" | `docs/git.md:74` | Code refuses staged rows; tests in `git_flows/work/status.rs` | `[read]` |
| S10 | "cannot make it run a program" | `docs/git.md:125` | `host/git/exec.rs:186-217`; its tests not matched | `[read]` |
| S11 | "remap loops are impossible by construction" | `user-keys.md` | Code; `T/user_keys.rs:29` | `[read]` |
| S12 | "never end a session with unsaved changes" | `DETACH-9` | TLA+ with a mutant | `[read]` |
| S13 | "strop sends no telemetry" | `SECURITY.md:27` | nothing found | `[read]` |
| S14 | "must behave exactly as the same command typed in the shell" | R-git D2 | For commit and switch, the RFC reports runs on v0.85.4; stage and discard differ (#1275) | `[doc]` |
| S15 | "Its core editing spine is deeply verified" | R-model:22 | Lean and TLA+ for kernel parts | `[doc]` |
| S16 | "zero tautological asserts" | R-model:30 | disputed, see J | `[doc]` |
| S17 | "wired into CI in `#1217`" | `AGENTS.md:161` | #1217 is open | `[read]` |

`docs/specs/README.md:92`: "Nothing checks this directory mechanically yet." S1, S2 and S14 are contradicted by C3 (X1, X4).

## J. Earlier verdicts, recorded as claims only

Not used above.

- **Relational model** (`models/relational/`). R-model and decision D-168 claim four axioms covered and "13/13 verified". Later audits found that most of its checks repeat their premises. Not re-checked here.
- **Task table** (`docs/basis/`). R-model: 28 tasks, "17 PASS / 4 PARTIAL / 7 FAIL". R-loops says that it records delegation to `yazi` and `lazygit` as shipped and "has no rebase, stash or push task and no bulk file task"; #1276 is open. R-cut used the table as a reason for its removals.
- **R-model on project replace** says that it fails through `commit.rs`; the code sends it through `ed/changes/review.rs`.
- **Issues closed in one batch on 2026-12-31**: 20. The reason given on #304, "history graph views are decommissioned by RFC 3 (#1226)", is contradicted by R-loops.

## K. Not confirmed

- Every "refuses" cell and the three readings come from code, not from a run. The two that matter most and are cheap to run: a forced write over an unseen change, and a status discard after an unseen change.
- The states in GT and FT are the RFCs' own, spot-checked.
- Key-row counts are approximate. `CHANGELOG.md` was not read. Most tests were matched by name.
- That only a server `applyEdit` reaches the excerpt set comes from searching for callers.
- S13 (telemetry) and the coverage claimed in `AGENTS.md` were not checked in code.
- L4 and L9 rest on a text search of Collet's documents, code and open issues finding nothing.

## Corrections

2027-01-01, by the charter writer, from sampling the survey against the code:

1. V2, reading 3: under force, a change while the new file is staged is **not** checked. The survey said that everything between preparing and renaming still was.
2. V4, X14: `:wa` counts writes started, not written.
3. V8, reading 1: a partly applied excerpt write can be undone in files open in a buffer; only closed files have no way back. The cohort's own undo and redo have the same gap. Both were missing.
4. Reading 1: the status view's batches are a further group path. They were missing.
5. V19: the status view and its buffer are checked again before a discard launches; the file's content is not. The survey said "no freshness check".
6. L2: `strop a.rs:42:7` has no exception for a file that exists. The survey gave one; it belongs to `strop ctl open`.
7. V10: no shipped verb restores from the Trash. Added.
8. C2, X15: the SFTP removal contradicts two accepted RFCs of 2026-12-28 and the closing of #423. Added.
9. L4, L9: the unit of a column and the folder on exit are not in Collet's documents. Added.
10. X9: the survey left open which side is right; the code refuses back-references.
11. Choices drafted under each menu entry were removed.

Sampled and found right: key prefixes (reading 2); the excerpt write; the batch write's message; the hunk discard's check; the `force: true` store; X5 to X8 and X10; L2's Collet side; the GT and FT counts; the callers of the excerpt constructors; the state of every open issue cited.

