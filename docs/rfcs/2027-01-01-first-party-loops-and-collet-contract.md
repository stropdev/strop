---
rfc: 2027-01-01-first-party-loops-and-collet-contract
title: "First-party loops: keep git and folder surfaces, bound strop's growth, open them from the shell, and the contract with Collet"
status: accepted
implementation: not-started
authors: [Claude, Tarek Nawara]
created: 2027-01-01
updated: 2027-01-01
issue: https://github.com/stropdev/strop/issues/1231
milestone: '0.87-M1: First-Party Loops, Shell Doors & Collet Contract'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: First-party loops and the contract with Collet

## Problem and observable outcome

Tracking issue: [#1231](https://github.com/stropdev/strop/issues/1231). Delivery tickets:

- **`0.86-M3`:** [#1235](https://github.com/stropdev/strop/issues/1235) (extract the folder buffers), [#1236](https://github.com/stropdev/strop/issues/1236) (extract the log graph and branch manager).
- **`0.87-M1`:** [#1237](https://github.com/stropdev/strop/issues/1237) (render parity with `seam`), [#1238](https://github.com/stropdev/strop/issues/1238) (`strop git`), [#1239](https://github.com/stropdev/strop/issues/1239) (cold start), [#1240](https://github.com/stropdev/strop/issues/1240) (`collet.loc.v1` lists), [#1241](https://github.com/stropdev/strop/issues/1241) (trial log intake).

Companion RFCs: [Git management, complete](2027-01-01-git-management-complete.md), [Folder navigation, complete](2027-01-01-folder-navigation-complete.md), [Design source adoption](2027-01-01-design-source-adoption.md).

The maintainer's terminal is fragmented: tools look different, behave differently and differ in quality. Colour and some keys of a borrowed tool can be changed from outside. Its layout, its interaction grammar, its on-screen hints and the way it degrades cannot. All of those belong to a program that **holds the input loop**: it owns the terminal and interprets keys. So the line between what is first-party and what is borrowed is drawn there. A loop in the set is first-party, or it is not in the set. Collet records that decision in `collet-dev/collet`, `docs/rfcs/0015-loop-cut-ownership-charter.md`.

strop is a first-party member of that set. It owns three loops: editing, git management and file navigation.

The [decommissioning RFC](2026-12-31-collet-bridges-security-decommissioning-and-ratchet.md) decided the opposite for two of them one day earlier. It replaces the editable folder buffers with `yazi --chooser-file` ([#1225](https://github.com/stropdev/strop/issues/1225)), and the log graph and branch manager with `seam` and `lazygit` ([#1226](https://github.com/stropdev/strop/issues/1226)). That hands two loops to tools whose layout and grammar strop cannot make its own. Neither ticket has been implemented.

**Observable outcome.**

- `Space e`, `Space g l` and `Space g b` keep working, drawn and driven by strop. strop never starts `yazi` or `lazygit`.
- The code behind them is outside the `Editor` type, and `Editor`'s method count is lower because of it.
- `strop DIR` and `strop git` open the two surfaces from the shell and return to the shell.
- A location list from Collet opens in strop, and a diff hunk, a file list and a location look the same in strop and in `seam`.

**Non-goals.** New crates or a change to where reducers live. strop's internal structure beyond D1, which the [first-principles model](2026-12-31-first-principles-model-axioms-and-basis.md) decides. Themes or key bridges for other editors, file managers or git clients. A process monitor, prompt, benchmark runner or multiplexer in strop.

## Proof and test obligations

- **Extraction changes no behaviour (D1).** The engine tests, goldens and conformance scenarios pass without a change to what they expect. `tauten-structure-ratchet.toml` only goes down.
- **Folder writes keep `E2`.** Every change is checked against the observation it was prepared from, on one descriptor, without following links. An unconfirmed step is verified and never repeated.
- **Git and folder results keep `E3`.** A reply that was asked for at an older revision or repository view changes nothing.
- **New keys keep `E5`.** They join the merged prefix-free tries and appear in `Space ?`. There are no new Ex commands: the Ex surface is frozen by the [editing grammar RFC](2026-12-31-editing-grammar-completion-and-pruning.md) (D7).
- **New rows keep `E6`.** File names, branch names, commit subjects and stash messages are untrusted text. Control and bidi characters are badged before width and paint.
- **Locations keep `E7`.** `path:line:col` survives in both directions, including inside a list.
- **Doors** are checked by PTY tests on the real binary. Their cold start is measured by `bench cold_start`.

## Decision and alternatives

### D1. Extract and keep, instead of delete and delegate

The direction of #1225 and #1226 is reversed.

| Surface | Decommissioning RFC | Now | Ticket |
|---|---|---|---|
| Editable folder buffers (`Space e`, `strop DIR`, `:e DIR`) | delete; `yazi --chooser-file` | **extract and keep** | [#1235](https://github.com/stropdev/strop/issues/1235) |
| Log graph (`Space g l`) and branch manager (`Space g b`) | delete; `seam` and `lazygit` | **extract and keep** | [#1236](https://github.com/stropdev/strop/issues/1236) |

Two things are required. The surfaces stay in strop the product. Their code leaves the `Editor` type, so that the burn-down of `Editor`'s 1,122 inherent methods ([#1195](https://github.com/stropdev/strop/issues/1195)) is met by extraction instead of deletion.

Today that code is in `strop-engine`: `editor/filesystem`, `editor/directory`, `world/draft` and `world/document/directory.rs` for folders; `editor/git_memory`, `editor/git_work` and `editor/git` for git. A `strop-git` crate already holds the git model, parsers and port. No new crate and no separate reducer is required. The boundary is the one that [state.md](../specs/state.md) and the [workspace RFC](2026-12-28-workspace-consolidation-and-reducer-architecture.md) already allow: the reducer stays in `strop-engine`, and a feature's code stops being `impl Editor` methods.

No `LendTty` delegation to `yazi` or `lazygit` is built.

The decommissioning RFC's other cuts stand: Track-A SFTP ([#1224](https://github.com/stropdev/strop/issues/1224)), the Boolean query compiler ([#1227](https://github.com/stropdev/strop/issues/1227)), and `strop update` and `strop export` ([#1228](https://github.com/stropdev/strop/issues/1228)).

### D2. What may enter strop

Keeping these surfaces must not become a reason to add every other one. A surface goes into strop only if **both** hold:

1. its objects are text or locations;
2. its verbs are the editor's verbs: motions, selection, search, yank, open in a buffer.

| Surface | Objects | Verbs | In strop |
|---|---|---|---|
| Git management | hunks, commits, refs, paths | move, select, search, yank, open | yes |
| File navigation | paths | move, select, edit the name, open | yes |
| Process monitor | processes | sort, signal, watch | no |
| Prompt | shell state | none | no |
| Benchmark runner | commands, samples | run, wait | no |
| Multiplexer | panes, sessions | split, attach | no |

What fails the rule stays in Collet or outside both.

Size in the product is acceptable. Size in the `Editor` core is not. The rule decides what may enter; strop's first-principles model decides where it lives.

### D3. Two doors from the shell

If the way in feels like opening an editor, a person will reach for another tool.

- **Folders:** `strop DIR` opens the folder view. This works today ([cli.md](../cli.md)).
- **Git:** `strop git` opens git status for the repository that contains the current folder ([#1238](https://github.com/stropdev/strop/issues/1238)). The spelling follows strop's command grammar, where commands are bare words (`config`, `session`, `compat`) and `--` opens a file whose name would be a command. So `strop -- git` still edits a file named `git`.

Both doors exit back to the shell: leaving the surface that the door opened ends strop when nothing else is open.

Cold start is measured for both doors, and each gets a budget set from that measurement ([#1239](https://github.com/stropdev/strop/issues/1239)). `bench cold_start` measures a one-line file today, not a door. This RFC states no number on purpose.

### D4. The contract with Collet

**Split by mutation.** strop owns anything that changes the repository or the tree, and anything that takes several steps. `seam` and `stride pick` stay for read-only, pipeable use from the shell. `git log | seam` and `Space g l` can therefore both exist: one reads a stream, the other is where a person acts on commits.

**One location grammar, both ways.** A location is `path:line:col`, 1-based. [#1215](https://github.com/stropdev/strop/issues/1215) covers the cold-start parse and the export. strop can also open a list of `collet.loc.v1` records ([#1240](https://github.com/stropdev/strop/issues/1240)).

**The same thing looks the same.** A diff hunk, a file list and a location are drawn with the same roles in strop and in `seam`. One of each is a shared fixture, rendered by both and audited ([#1237](https://github.com/stropdev/strop/issues/1237)). The [design source RFC](2027-01-01-design-source-adoption.md) says where the roles come from.

### D5. The trial fills the backlog

For two weeks `lazygit`, `gitui`, `tuicr`, `gh-dash`, `hx`, `nvim`, `hexyl` and `yazi` are off `PATH`. Every reach for one is logged, with whether an owned path within three steps existed. The trial does not decide whether to drop them. Its log is the completion backlog for strop's git and folder subsystems, and [#1241](https://github.com/stropdev/strop/issues/1241) turns each entry into a ticket.

### Alternatives considered

- **Delegate to `yazi` and `lazygit`, as decided on 2026-12-31.** Rejected: a theme file and a keymap reach colour and some keys. Layout, marking, cancelling, hints and degradation stay foreign, and those are the problem.
- **Leave the code as `impl Editor` methods.** Rejected: it leaves the 1,122-method ratchet where it is and couples every new git or folder feature to the editor's state.

## Compatibility and delivery

No key, file format or saved session changes in D1. `strop git` is new; a file named `git` needs `--`, as `compat` and `config` do.

Order:

1. [#1235](https://github.com/stropdev/strop/issues/1235) and [#1236](https://github.com/stropdev/strop/issues/1236), in `0.86-M3`, so that [#1195](https://github.com/stropdev/strop/issues/1195) in `0.86-M4` starts from the smaller core.
2. [#1237](https://github.com/stropdev/strop/issues/1237), because it is cheap and sets the priority of the design source work.
3. [#1238](https://github.com/stropdev/strop/issues/1238), then [#1239](https://github.com/stropdev/strop/issues/1239). [#1240](https://github.com/stropdev/strop/issues/1240) after #1215.
4. The gaps in the two inventories: [#1232](https://github.com/stropdev/strop/issues/1232) and [#1233](https://github.com/stropdev/strop/issues/1233).

**What this asks of the first-principles model.** The model and its completeness basis are owned by that work, and nothing here edits them. [#1276](https://github.com/stropdev/strop/issues/1276) hands over the first two points.

- `docs/basis/tools.toml` records the delegation as shipped borrowed tools: `collet.seam_git_log`, `lazygit.tui` and `yazi.chooser`. The title of `T19` in `docs/basis/tasks.toml` names `yazi`.
- Completeness for git and folders is defined by tasks. The catalogue (`T01`–`T28`) has no rebase, stash or push task and no bulk file task. They must be added there.
- [#1229](https://github.com/stropdev/strop/issues/1229) lists the folder drafts and `Space g l`/`Space g b` among the remnants its audit must not find. They are no longer remnants; a comment there says so.

## Decision log and as-built notes

- **2027-01-01:** Accepted by the maintainer. Reverses the #1225 and #1226 rows of the [decommissioning RFC](2026-12-31-collet-bridges-security-decommissioning-and-ratchet.md), which is amended with a pointer here and otherwise stands. Implementation not started.
- **2027-01-01 (corrected):** The brief first asked for subsystem crates with their own reducers, against [state.md](../specs/state.md) and the workspace RFC. It was corrected the same day: strop's existing rules stand, and D1 requires only that the code leaves the `Editor` type.
