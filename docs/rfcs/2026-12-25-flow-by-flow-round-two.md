---
rfc: 2026-12-25-flow-by-flow-round-two
title: Refine strop flow by flow, round two: open buffers, jumps and the remaining flows
status: accepted
implementation: partial
authors: [tknawara]
created: 2026-12-25
updated: 2026-12-26
issue: https://github.com/stropdev/strop/issues/1051
milestone: 'Next release (0.83.0): the look, the flows and Caps Lock'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Refine strop flow by flow, round two

## Problem and observable outcome

Tracking issue: [#1051](https://github.com/stropdev/strop/issues/1051). [Round one](2026-12-24-flow-by-flow.md) covered the main flows. This one asks whether the buffer list and the jump list are both needed, and drives the flows round one skipped.

It found that `Space f` and `Space b` are nearly the same list with different gaps, that the jump list cuts off the names that tell its rows apart, and two serious bugs: switching buffers loses your place, and conflict markers can be staged and committed without a warning.

The rules of round one hold: neutral everywhere, copper only for where you are, boxes as big as their content, and a bottom row that says what the keys do now.

## Decision and alternatives

| Part | Decision | Issue |
|---|---|---|
| Position | Going back to a buffer returns to where you were in it | [#1052](https://github.com/stropdev/strop/issues/1052) |
| Open list | `Space f` finds everything open; `Space b` is the same list with only what is open; `Ctrl-X` closes a row | [#1054](https://github.com/stropdev/strop/issues/1054) |
| Jump list | Stays separate. Newest first, counted from here; `:jumps` | [#1055](https://github.com/stropdev/strop/issues/1055) |
| Conflicts, safety | `s` refuses markers until pressed again; `cc` refuses while a conflict is open | [#1053](https://github.com/stropdev/strop/issues/1053) |
| Conflicts, flow | Status names the merge; `Space a` offers ours, theirs or both | [#1056](https://github.com/stropdev/strop/issues/1056) |
| Hunk preview | A card under its line; `Esc` closes it | [#1057](https://github.com/stropdev/strop/issues/1057) |
| Remote hosts | What was typed is the first row | [#1060](https://github.com/stropdev/strop/issues/1060) |
| Splits | Copper bar on the active title | [#1061](https://github.com/stropdev/strop/issues/1061) |
| Terminal | The way back is always shown | [#1062](https://github.com/stropdev/strop/issues/1062) |
| Changed on disk | Both ways out are named | [#1063](https://github.com/stropdev/strop/issues/1063) |
| Folder view | Folder, keys and waiting changes on screen | [#1064](https://github.com/stropdev/strop/issues/1064) |
| `:s` with confirm | Five named keys and a count | [#1065](https://github.com/stropdev/strop/issues/1065) |
| `]q` | Works after references and diagnostics | [#1066](https://github.com/stropdev/strop/issues/1066) |
| Undo times | Stored with each change, and shown beside the distance | [#1067](https://github.com/stropdev/strop/issues/1067) |
| Undo tree | Distance, what changed and the line | [#1049](https://github.com/stropdev/strop/issues/1049) |

Two smaller bugs: [#1058](https://github.com/stropdev/strop/issues/1058) and [#1059](https://github.com/stropdev/strop/issues/1059).

Alternatives refused:
- **Removing `Space b`.** It loses "only what is open": two open buffers against nine files named `status.rs`.
- **Two separate lists**, with the numbers of `:ls`. `Space f` would still not reach a terminal, and two lists must be kept alike. The mock is below.
- **Folding jumps into the file list.** A jump is a place, one file has several, and their order in time is the point.
- **Only warning about conflict markers.** The commit follows two keys later.

No change is needed in Git log, commit view, blame, symbols, rename, code actions, collections, search in a file, multiple selections, help, and the tab bar.

## The mocks

"Today" is a capture of 0.83.0's behaviour in the prototype's plate 263 colours. The others are drawn; three of them (`Ctrl-O`, splits, changed on disk) still show the old modeline, and some strings are not green yet.

### Open buffers and files
**Today: Space b**

![Today: Space b](2026-12-25-flow-by-flow-round-two/open-today.svg)

**Today: Space f, same moment**

![Today: Space f, same moment](2026-12-25-flow-by-flow-round-two/open-today-find.svg)

**Space b**

![Space b](2026-12-25-flow-by-flow-round-two/open-1.svg)

**Space f, empty**

![Space f, empty](2026-12-25-flow-by-flow-round-two/open-2.svg)

**Space f, typing sh**

![Space f, typing sh](2026-12-25-flow-by-flow-round-two/open-3.svg)

**Ctrl-X closes**

![Ctrl-X closes](2026-12-25-flow-by-flow-round-two/open-4.svg)

**Ctrl-X on unsaved work**

![Ctrl-X on unsaved work](2026-12-25-flow-by-flow-round-two/open-5.svg)

**Nothing open matches**

![Nothing open matches](2026-12-25-flow-by-flow-round-two/open-6.svg)

**Space b at 80 columns**

![Space b at 80 columns](2026-12-25-flow-by-flow-round-two/open-7.svg)

**Refused. Alternative: keep two separate lists**

![Refused. Alternative: keep two separate lists](2026-12-25-flow-by-flow-round-two/open-alt.svg)

### Jump list
**Today: Space j**

![Today: Space j](2026-12-25-flow-by-flow-round-two/jumps-today.svg)

**Space j**

![Space j](2026-12-25-flow-by-flow-round-two/jumps-1.svg)

**Moving down the trail**

![Moving down the trail](2026-12-25-flow-by-flow-round-two/jumps-2.svg)

**Ctrl-O says where you are**

![Ctrl-O says where you are](2026-12-25-flow-by-flow-round-two/jumps-3.svg)

**80 columns, part way back**

![80 columns, part way back](2026-12-25-flow-by-flow-round-two/jumps-4.svg)

### Merge conflicts
**Today: s on a conflicted file**

![Today: s on a conflicted file](2026-12-25-flow-by-flow-round-two/conflict-today.svg)

**Status during a merge**

![Status during a merge](2026-12-25-flow-by-flow-round-two/conflict-1.svg)

**Space a on a conflict**

![Space a on a conflict](2026-12-25-flow-by-flow-round-two/conflict-2.svg)

### Hunk preview
**Today: Space g p**

![Today: Space g p](2026-12-25-flow-by-flow-round-two/hunk-today.svg)

**Space g p**

![Space g p](2026-12-25-flow-by-flow-round-two/hunk-1.svg)

### Undo tree
**Today: Space u**

![Today: Space u](2026-12-25-flow-by-flow-round-two/undo-today.svg)

**Space u**

![Space u](2026-12-25-flow-by-flow-round-two/undo-1.svg)

### Remote hosts
**Today: Space o**

![Today: Space o](2026-12-25-flow-by-flow-round-two/remote-today.svg)

**Typing a new host**

![Typing a new host](2026-12-25-flow-by-flow-round-two/remote-1.svg)

### Splits
**Today: Three panes**

![Today: Three panes](2026-12-25-flow-by-flow-round-two/split-today.svg)

**The active pane**

![The active pane](2026-12-25-flow-by-flow-round-two/split-1.svg)

### Terminal
**Today: TERMINAL mode**

![Today: TERMINAL mode](2026-12-25-flow-by-flow-round-two/terminal-today.svg)

**TERMINAL mode**

![TERMINAL mode](2026-12-25-flow-by-flow-round-two/terminal-1.svg)

### Changed on disk
**Today: Changed on disk**

![Today: Changed on disk](2026-12-25-flow-by-flow-round-two/disk-today.svg)

**Both ways out**

![Both ways out](2026-12-25-flow-by-flow-round-two/disk-1.svg)

### Folder view
**Today: Space e**

![Today: Space e](2026-12-25-flow-by-flow-round-two/folder-today.svg)

**Editing names**

![Editing names](2026-12-25-flow-by-flow-round-two/folder-1.svg)

### Replace with confirm
**Today: :s///c**

![Today: :s///c](2026-12-25-flow-by-flow-round-two/substitute-today.svg)

**:s///c**

![:s///c](2026-12-25-flow-by-flow-round-two/substitute-1.svg)

## Proof and test obligations

Nothing here changes the kernel or its theorems. Each issue names its own checks. Restoring the position changes what recorded input does, so it needs a review of the tape semantics version.

## Compatibility and delivery

- **Keys:** `Ctrl-X` in the file and buffer lists is new; it did nothing there. No key is removed.
- **Commands:** `:jumps` is new.
- **Changed answers:** `s` and `cc` in Git status refuse where they used to go ahead.

The original schedule put all of it in 0.83.0 with round one. The two serious bugs come first; the rest follows once round one has settled the lists and the modeline.

Not looked at: a real language server or SSH host, the Windows window, light themes, the mouse, switching branches, and a file deleted while open.

## Decision log and as-built notes

- 2026-12-25: the maintainer accepted every mock and recommendation, and asked for a separate issue to store times in the undo history. The same day they put all of it in the next release, at top priority.
- 2026-12-26: the [revised cut](2026-12-25-next-release-design.md) includes remembered places, the staging guard and read-only dispatch. The remaining flows are scheduled for [0.84.0](https://github.com/stropdev/strop/milestone/101).
