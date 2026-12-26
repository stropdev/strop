---
rfc: 2026-12-25-next-release-design
title: 'Design for the next release: shared structure, architecture slices, issue cards, merge order and mock matching'
status: accepted
implementation: partial
authors: [tknawara]
created: 2026-12-25
updated: 2026-12-26
issue: https://github.com/stropdev/strop/issues/1034
milestone: 'Next release (0.83.0): the look, the flows and Caps Lock'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Design for the next release

**Status: accepted.** The maintainer answered the open questions on 2026-12-25 and handed the work to a builder. Nothing here overrides an accepted RFC, an issue's accepted text or a spec. Where this document and one of those differ, they hold, and this document is wrong.

**Scope amendment, 2026-12-26.** The maintainer chose to cut 0.83.0 after [#1088](https://github.com/stropdev/strop/pull/1088) and [#1091](https://github.com/stropdev/strop/pull/1091). This supersedes the cutoff in D and F1, not the design or release gates. Unfinished work continues in [0.84.0](https://github.com/stropdev/strop/milestone/101); [the 0.83 milestone](https://github.com/stropdev/strop/milestone/99) records the cut. The maintainer chose to ship the Linux and WSL terminal visuals first. The optional Windows zip and its clean-machine check move together to the next release ([#382](https://github.com/stropdev/strop/issues/382), D-066).

## What this is

The two flow RFCs say **what** the next release looks like: [round one](2026-12-24-flow-by-flow.md) (#1034) and [round two](2026-12-25-flow-by-flow-round-two.md) (#1051). The issues in the milestone say what each change is. This document says **how to build it**: which pieces are shared, in which order the pull requests merge, and how each built frame is checked against its mock.

It is written for a builder who has none of the conversation that led here. It designs; it adds no product code.

| Part | File | What it answers |
|---|---|---|
| A | [shared.md](2026-12-25-next-release-design/shared.md) | Which structures are built once and used by many issues |
| B | [architecture.md](2026-12-25-next-release-design/architecture.md) | The architecture issues, in slices, with proofs and risks |
| C | [cards-round-one.md](2026-12-25-next-release-design/cards-round-one.md), [cards-round-two.md](2026-12-25-next-release-design/cards-round-two.md) | One card per issue: what to build, where, edge cases, tests, docs, tape |
| D | [below](#d-order-of-pull-requests) | The order of pull requests and what can run in parallel |
| E | [mocks.md](2026-12-25-next-release-design/mocks.md) | How a built frame is compared with its mock |
| F | [below](#f-decisions-for-the-maintainer-and-risks) | The maintainer's decisions, what is settled, and the risks |
| — | [mock-compare.py](../../.github/scripts/mock-compare.py) | The SVG reader and comparison |

**Unverified** marks a claim that was read or inferred but not run or proved. They are collected [at the end](#what-was-not-verified).

## Ground rules for the builder

1. **The accepted text wins** over a mock, and a spec wins over this document.
2. **Every visible change is compared with its mock** ([E](2026-12-25-next-release-design/mocks.md)). Never edit a mock. Never bless a golden or a tape to make a check pass without reading the grid diff.
3. **A change to painted cells or to what the reducer records raises the tape's semantic version** by one from what `main` has at merge time, and the golden tapes are recorded again ([tape.md](../specs/tape.md), D-040). `main` is at 42; pull request #1028 takes 43.
4. **The engine decides, the paint model carries, the view draws.** The GPUI window (GUI 3) paints the same cell grid, so no decision may live in terminal-only code.
5. **One thing per pull request.** A redraw and a refactor are never in the same one.
6. **Specs and the decision log move with the code.** Each card names its lines. The next free decision number is D-052; take numbers in merge order.
7. Do not run `cargo-mutants` locally. Build in the worktree's own `target/`.

## A. Shared structure

Ten pieces. Each is built once, by the pull request named in the last column. Details, type sketches, invariants and what each replaces: [shared.md](2026-12-25-next-release-design/shared.md).

| | Piece | Owner | In one line | Built by |
|---|---|---|---|---|
| A1 | Bottom row | types in `strop-paint`, table in `strop-engine` | `BottomRow` is the modeline or a `KeyRow` of `KeyHint`s chosen from the input owner; one fitting function drops by rank | #1038 |
| A2 | List layout | `strop_paint::geometry` | `list_layout(spec, area)` replaces the floating card: preview below under 130 columns, height from the rows, lists without a preview dock to the bottom | #1039 |
| A3 | Place rows | `strop-picker` and `strop-paint` | `PlaceRow` (name, folder, line, text, marks) for files, buffers, terminals and jumps; one column function; jump rows from one walk | #1039, #1054, #1055 |
| A4 | Remembered place | `strop-engine` | a `JumpRecord` per pane and document, and one per document; restored by `switch_to` unless the caller names a place | #1052 |
| A5 | Card under a line | `strop-paint` | `UnderCard` placed by `under_line`; an overlay with one footer line; used by hover and the hunk preview | #1043, then #1057 |
| A6 | Accent roles | `strop-view` | `Tokens.accent` is private; `Tokens::here(AccentRole)` with a closed, pinned list and a grid test | #1036 |
| A7 | Syntax ties and definitions | `strop-syntax` | the query's pattern index joins the tie-break; `FunctionDefinition` and `TypeDefinition` are bold in text ink | #1037 |
| A8 | Conflicts | `strop-git`, `strop-git-io`, engine | pure `conflict::scan`; `marker_line` on unmerged status rows; "refuse once, then stage" as a step of `decide`; `InProgress` for the head line | #1053, then #1056 |
| A9 | Revision time | `strop-core` | `Revision.at: Option<i64>` from the action's tick, which already carries wall-clock seconds; order never comes from it | #1067 |
| A10 | Typed status | `strop-engine` | `Notice { kind, text, hints, right, second }` through `say`; first slice of #501 group 3 | after #1038 |

Not built, on purpose: a general layout engine, inserted virtual rows for cards, a second place type, new bridge fields, signature help (`completion-4`), `:earlier`/`:later`, a conflict view of its own.

## B. Architecture work

Details: [architecture.md](2026-12-25-next-release-design/architecture.md).

| Issue | Slices | In the release | Risk |
|---|---|---|---|
| #1030 | one | yes, right after #433 | low |
| #1032 | bridge types; window uses them | yes | low |
| #1033 | host-output loop; `strop-editor` under `presentation` | yes; slice 2 after #500 pull request 1 | low; medium |
| #532 | Git (written, #1024); LSP; picker; files | Git yes, first; the others after 0.83.0 | Git low; the others endanger the release if run beside visible work |
| #499 | resolution queue; watcher start | yes, second lane | medium, contained |
| #500 | six pull requests | 1 and 2 yes; 3 to 6 after 0.83.0 | 3 and 6 endanger the release |
| #501 | group 3 slice a; the rest of group 3; groups 4 to 15; group 1 | slice a yes, early; the rest after 0.83.0, before the GPUI window (F1) | the rest is large; it no longer holds the release |
| #481 | three small crates; the engine | small crates yes; the engine after 0.83.0, last | engine: conflicts with everything |
| #1029 | — | no: blocked on tauten | attach points are listed |

Three rules keep this from blocking the look: visible work waits only for small architecture pieces; a module-moving pull request never runs beside a visible one in the same family; architecture pull requests change no behaviour and redraw nothing.

## C. Cards

Every issue in scope has a card.

| Issue | Card | Issue | Card |
|---|---|---|---|
| #1034 (epic) | [one](2026-12-25-next-release-design/cards-round-one.md#epic-1034) | #1051 (epic) | [two](2026-12-25-next-release-design/cards-round-two.md#epic-1051) |
| #433 | [one](2026-12-25-next-release-design/cards-round-one.md#433-caps-lock-pull-request-1028) | #1049 | [two](2026-12-25-next-release-design/cards-round-two.md#1049-undo-tree-rows-a-person-can-read) |
| #1050 | [one](2026-12-25-next-release-design/cards-round-one.md#1050-session-stop---force-reply-races-the-exit) | #1052 | [two](2026-12-25-next-release-design/cards-round-two.md#1052-switching-buffers-keeps-your-place) |
| #1035 | [one](2026-12-25-next-release-design/cards-round-one.md#1035-four-themes-from-wada-plates) | #1053 | [two](2026-12-25-next-release-design/cards-round-two.md#1053-staging-a-file-that-still-has-conflict-markers) |
| #1036 | [one](2026-12-25-next-release-design/cards-round-one.md#1036-copper-only-for-you-are-here) | #1054 | [two](2026-12-25-next-release-design/cards-round-two.md#1054-one-list-for-what-is-open) |
| #1037 | [one](2026-12-25-next-release-design/cards-round-one.md#1037-function-names-precedence-then-bold-definitions) | #1055 | [two](2026-12-25-next-release-design/cards-round-two.md#1055-jump-list) |
| #1038 | [one](2026-12-25-next-release-design/cards-round-one.md#1038-modeline-and-the-bottom-row) | #1056 | [two](2026-12-25-next-release-design/cards-round-two.md#1056-merge-conflicts-what-is-being-merged-and-ours-theirs-or-both) |
| #1039 | [one](2026-12-25-next-release-design/cards-round-one.md#1039-lists-whole-paths-boxes-that-fit-splits-one-way-out) | #1057 | [two](2026-12-25-next-release-design/cards-round-two.md#1057-hunk-preview-under-its-line) |
| #1040 | [one](2026-12-25-next-release-design/cards-round-one.md#1040-project-search-carries-on-in-the-file) | #1058 | [two](2026-12-25-next-release-design/cards-round-two.md#1058-no-hunk-here-on-a-line-with-a-change-mark) |
| #1041 | [one](2026-12-25-next-release-design/cards-round-one.md#1041-find-and-replace) | #1059 | [two](2026-12-25-next-release-design/cards-round-two.md#1059-space-t-space-s-and-space-m-x-from-a-read-only-buffer) |
| #1042 | [one](2026-12-25-next-release-design/cards-round-one.md#1042-completion) | #1060 | [two](2026-12-25-next-release-design/cards-round-two.md#1060-remote-hosts-connect-to-what-was-typed) |
| #1043 | [one](2026-12-25-next-release-design/cards-round-one.md#1043-hover-and-diagnostics) | #1061 | [two](2026-12-25-next-release-design/cards-round-two.md#1061-splits-a-copper-bar-on-the-active-panes-title) |
| #1044 | [one](2026-12-25-next-release-design/cards-round-one.md#1044-key-cards) | #1062 | [two](2026-12-25-next-release-design/cards-round-two.md#1062-terminal-the-way-back-is-always-shown) |
| #1045 | [one](2026-12-25-next-release-design/cards-round-one.md#1045-leaving-with-unsaved-work) | #1063 | [two](2026-12-25-next-release-design/cards-round-two.md#1063-changed-on-disk-both-ways-out) |
| #1046 | [one](2026-12-25-next-release-design/cards-round-one.md#1046-small-fixes) | #1064 | [two](2026-12-25-next-release-design/cards-round-two.md#1064-folder-view) |
| #451 | [one](2026-12-25-next-release-design/cards-round-one.md#451-newcomer-exits) | #1065 | [two](2026-12-25-next-release-design/cards-round-two.md#1065-s-with-confirm) |
| #453 | [one](2026-12-25-next-release-design/cards-round-one.md#453-theme-contrast-on-every-plane) | #1066 | [two](2026-12-25-next-release-design/cards-round-two.md#1066-q-and-q-after-references-and-diagnostics) |
| #967 | [one](2026-12-25-next-release-design/cards-round-one.md#967-replace-shows-two-edits-for-a-boolean-search) | #1067 | [two](2026-12-25-next-release-design/cards-round-two.md#1067-undo-history-stores-when-each-change-was-made) |
| #994 | [one](2026-12-25-next-release-design/cards-round-one.md#994-the-windows-theme-table-checked-against-strop-core) | #1030, #1032, #1033, #481, #499, #500, #501, #532, #1029 | [two](2026-12-25-next-release-design/cards-round-two.md#architecture-issues) and [architecture.md](2026-12-25-next-release-design/architecture.md) |
| #1031 | [one](2026-12-25-next-release-design/cards-round-one.md#1031-the-window-starts-in-the-default-theme-use-or-drop-accent-and-cursor) | #972 | closed; nothing to build |

## D. Order of pull requests

### Dependencies

```text
#1068 (round-two RFC) ── the issues' mock links

#433 (PR #1028) ──> #1030
#532 Git (PR #1024) ──> #1053 ──> #1056
                    ──> #1058 ──> #1057
                    ──> #1046 (commit buffer, log)
mock tool ──> every visible pull request

#1035 ──> #1037 ──> #1036 ──> #1038 ──> A10a ──> #1045, #1063, #1064, #1065, #451
  │                   │          ├──> #1039 ──> #1054 (also needs #1052) ──> #1055
  │                   │          │         └──> #1041 (closes #967)
  │                   │          ├──> #1042
  │                   │          ├──> #1043 ──> #1057
  │                   │          ├──> #1049 ──> #1067 (display)
  │                   │          └──> #1062, #1060 (drawing)
  │                   ├──> #1044
  │                   └──> #1061
  ├──> #453 (closed by #1035)
  └──> #994 ──> #1031

#1052 ──> #1054, #451 ("Last here"), better before #1045
#1040 ──> #1066
#1067 (storage) needs nothing

#500 PR 1 ──> #1033 slice 2
visible work of a family ──> that family's #532 port, #501 sub-state, #500 move
#501 sub-states ──> #481 (engine)
#499 closed, #500 done ──> #501 group 1
```

### Three lanes

At most three build agents. Each lane is one agent.

**Lane 1: the redraw queue.** These pull requests redraw cell-grid goldens. They **merge one at a time**. The first four redraw nearly every golden, so each **starts** only after the one before it has merged. From the fifth on, each touches its own surface: two may be **built** at once (lanes 1 and 2), but they still merge one at a time, and the second rebases, records the tapes again and re-runs its own goldens.

| # | Pull request | Closes | Redraws |
|---|---|---|---|
| 1 | Themes | #1035, #453 | all goldens (about 397 files move from Hone and Vellum to Copper and Copper Light) |
| 2 | Function names | #1037 | every golden with a definition |
| 3 | Accent roles | #1036 | chips, position, matches, borders, scrollbar: nearly all |
| 4 | Modeline and bottom row | #1038 | every golden with a bottom row |
| 5 | Typed status, slice a | part of #501; first item of #1046 | message rows |
| 6 | Lists | #1039 | pickers |
| 7 | Open buffers | #1054 | file and buffer lists |
| 8 | Jump list | #1055 | jump list |
| 9 | Find and replace | #1041, #967 | search and review |
| 10 | Completion | #1042 | completion menu |
| 11 | Hover and diagnostics | #1043 | hover, diagnostics |
| 12 | Hunk preview | #1057 | hunk card |
| 13 | Key cards | #1044 | pending-key cards |
| 14 | Split bar | #1061 | pane titles |
| 15 | Terminal row | #1062 | terminal bottom row |
| 16 | Leaving | #1045 | message rows, recovery card |
| 17 | Changed on disk | #1063 | message rows |
| 18 | Folder view | #1064 | folder view |
| 19 | Confirm | #1065 | confirm rows |
| 20 | Undo tree | #1049 | undo browser |
| 21 | Conflicts | #1056 | status head, conflict grounds, actions |
| 22 | Welcome | #451 | welcome screen |
| 23 | Remote hosts | #1060 | remote list |
| 24 | Small fixes | #1046 | commit buffer, log |

Items 13 to 24 depend only on the first five (and the lane 2 items named in the graph). Their order among themselves is free: take whichever is unblocked.

**Lane 2: engine and services, little or no drawing.** In this order; each bumps the tape, so each rebases on whatever merged last.

1. #1052 remembered place. **Start on day one.**
2. #1030 modifiers (after #433).
3. #1059 read-only gate.
4. #1053 conflict staging (after #1024).
5. #1058 hunk lookup.
6. #1040 search carries on; then #1066.
7. #1067 revision time (storage).
8. #1060 remote hosts (engine part).
9. When free: build one of items 6 to 24 of lane 1 beside it.

**Lane 3: architecture, the window and tools.** No goldens, no tape, except where noted.

1. The mock comparison tool, fixtures and manifest. **Before lane 1's first pull request.**
2. #1050 session stop race.
3. #1024 rebase and merge (#532 Git).
4. #1032 slice 1, then slice 2.
5. #1033 slice 1.
6. #994, then #1031 (both after #1035 merges).
7. #481 for `strop-core-io`, `strop-picker-io`, the `strop` binary crate.
8. #499 slice 1, slice 2 (tape bump).
9. #500 pull request 1, then #1033 slice 2, then #500 pull request 2.
10. After the visible work of each family has merged: #532 LSP, picker, files; #501 group 3 slices b to d and groups 4 to 14; #500 pull requests 3 to 5.
11. Last: #501 group 15, #500 pull request 6, #501 group 1, #481 for the engine.

**0.83.0 does not wait for steps 10 and 11** (F1). They may start before the tag, one family at a time, once that family's visible work has merged. Otherwise they are the first work after it, and they finish before the GPUI window (GUI 3) starts.

### The first five pull requests

A builder can start these today without asking anything.

1. **Finish #1028** (#433). Its one failing test is the #1050 race (`stop_refuses_with_unsaved_buffers_and_force_works`); `gate` is red only because that job is. Land #1050 first or beside it, rebase, record the manual terminal check. [Card](2026-12-25-next-release-design/cards-round-one.md#433-caps-lock-pull-request-1028).
2. **#1050.** The reply is written before the exit, with a 250 ms bound. [Card](2026-12-25-next-release-design/cards-round-one.md#1050-session-stop---force-reply-races-the-exit).
3. **Rebase and merge #1024** (#532 Git). No new design. [Slice](2026-12-25-next-release-design/architecture.md#532-service-model-and-io-crates).
4. **The mock comparison tool.** Move the two prototypes to `.github/scripts/mock-compare.py`, add the fixture `tally`, the manifest, and scripts for the frames of #1035 to #1038. [Spec](2026-12-25-next-release-design/mocks.md#the-tool-to-build).
5. **#1035 themes**, in lane 1, and **#1052 remembered place**, in lane 2, at the same time. Cards: [#1035](2026-12-25-next-release-design/cards-round-one.md#1035-four-themes-from-wada-plates), [#1052](2026-12-25-next-release-design/cards-round-two.md#1052-switching-buffers-keeps-your-place).

## E. Matching the mocks

Details: [mocks.md](2026-12-25-next-release-design/mocks.md).

- **It works.** A prototype reads all 72 mock SVGs back into cell grids with no reading problem. A real frame comes from `strop headless --log --log-content`, with exact colours and no terminal. A mock of today's welcome screen and a real capture differ in 15 text cells (a missing branch name) and in **no** colour or weight.
- **Every new frame is in a table** with its issue, fixture, size and keys: 45 frames to match, and two that are not built (`completion-4`, `open-alt`).
- **Two kinds of frame.** Frames drawn from the small `tally` project are compared cell for cell. Frames drawn with the strop repository as sample content are compared by layout: chrome rows exactly, and for content rows where each column starts, and each cell's role and weight.
- **Colour is compared by role**, so the same check runs on the light and green themes, where it also measures 4.5:1 on the real frame.
- **Fourteen differences** between a mock and the accepted text are listed, each with which side wins.
- **When a frame does not match:** fix the code, or write the difference down with both pictures. Never change a mock, never bless to pass.

## F. Decisions for the maintainer and risks

### Answered by the maintainer, 2026-12-25

| | Question | Answer |
|---|---|---|
| F1 | Must 0.83.0 wait for all of #501, #500 and #532? | No. The tag waits for the visible work and the small architecture pieces: #1030, #1032, #1033, #499, the Git part of #532 (pull request #1024), #500 pull requests 1 and 2, #501 group 3 slice a, and #481 for `strop-core-io`, `strop-picker-io` and the `strop` binary crate. The rest is finished after 0.83.0 and before the GPUI window starts, in the same order (milestone "Foundation 4: one path"). |
| F2 | The name of the green theme | Alder; `alder` in configs. |
| F5 | The hunk card: push the lines below it down, as `hunk-1` draws, or cover them? | Cover them, as the hover does. `hunk-1` stays the mock for everything else about the card. |

### Settled

Either the accepted text or the code answers these. The builder follows them; the maintainer can still change any of them.

| | Question | Answer | Why |
|---|---|---|---|
| F3 | How chords are spelled in key rows | `ctrl-x`; `^x` only as the short form in a narrow row | round two, accepted later, and the code both write `ctrl-x` |
| F4 | The scrollbar against the 3:1 rule | keep 3:1; the half-cell shape in the quietest ink that passes | #1036 asks for the check, and the rule need not change |
| F6 | Is the remembered place saved for every buffer? | yes | the fields are already in the session file |
| F7 | What a filtered or Boolean search writes to the search register (#1040) | its one positive term when there is exactly one; otherwise nothing, with a message | the same function fixes #967 |
| F8 | Words during a rebase, where Git swaps "ours" and "theirs" | keep Git's words and name the branch or commit beside them, from the marker lines | people look the words up in Git's documentation |
| F9 | The session format number when revisions gain a time | stays 1 | the file is JSON read by serde without `deny_unknown_fields`, so an older strop ignores the field; `#[serde(default)]` covers older files |
| F10 | #1031: the bridge's `accent` | remove it if that costs no protocol version, else document it; send the theme's real cursor colour | nothing draws with it |
| F11 | "Last here" on the welcome screen | build it, shown only when a last place exists | it is in the accepted mock `welcome-new` |
| F12 | A config that names a removed theme | the default of the same lightness, said once; replaces that sentence of D-044 | accepted in round one and in #1035 |
| F13 | #1037 beside or inside the redraw queue | inside, second | bold changes every golden with a definition |
| F14 | Does a matched mock frame block CI? | yes, as a list that only grows | the maintainer asked for built frames to match the mocks |
| F15 | `completion-4` and `open-alt` | not built | the first is marked "later", the second is the refused alternative |

### Risks

| Risk | Why it matters | What limits it |
|---|---|---|
| The theme pull request moves about 397 goldens | a wrong cell can hide in a mass re-record | two commits (rename and re-record only, then nothing else); the role comparison across themes; sampling each surface by eye |
| About thirty tape bumps | every parallel pair conflicts on 21 tape files | re-record after rebase, never merge a tape by hand; merge one at a time |
| A serial queue of 24 redraws | throughput: one slow review holds the rest | only the first four are strictly serial to build; the rest are built two at a time |
| #501, #500, #532 are large | they touch every module the look touches | the "never beside, in one family" rule; the release does not wait for them (F1) |
| Pull request #1028 is red | everything that bumps the tape stands on it | its only failure is the #1050 race; both are the first tasks |
| #1058 blocks the hunk card (#1057) | the card would open empty on the first press after a save | the cause is found (see the card); start it early in lane 2 |
| #1042 was reviewed with a stand-in server | a design around wrong behaviour | the card's first step is a check with rust-analyzer |
| Typed status, slice a, ties hints to a text by equality | a later plain write drops the hints (safe) but two notices with the same text share hints | it is the pattern `message_failed()` uses; it ends when group 3 finishes |
| Layout frames are a weaker check than exact frames | a wrong ink inside sample content can pass | role checks still run on every cell; the contact sheets get one human look per theme |
| A builder blesses goldens to get green | the look drifts from the mocks without anyone seeing | rule 2; every visible pull request carries the report, the pictures and the list of changed goldens with reasons |
| Key rows are tight at 100 columns | a row with splits, close and filters needs about 113 cells | short labels and ranks in A1; goldens at 100, 80 and 48 columns |

## What was not verified

No cargo build or test was run for this document. Code facts come from reading the source on this branch.

- The cause of #1037 (the tie-break) was read, not reproduced.
- The cause of #1058 fits three runs and the code, but was not traced in a debugger. Why the hunk key is still out of date seconds after a save is not known.
- Whether a reload from disk passes through the edit mapping (A4).
- Whether `strop_picker::Item.facts` can carry the place row (A3).
- How far completion documentation is rendered as Markdown today (A5).
- Which pull requests of #501's table are already merged.
- Whether the bridge's theme fact is recorded in frames, and what removing a field costs (#1031).
- The rule for strop-owned query patterns beside vendored queries (A7).
- The key sequences in the mock table were read from captions and frames, not run.
- The mock comparison was run on one pair of frames (welcome) and one sensitivity check (line-number ink). The layout-frame comparison (segment starts) is specified, not prototyped.
- The capture's underline field and its codes were not checked against the bridge.

## As built

The 0.83.0 cut includes the four themes, syntax precedence, accent roles, remembered places and conflict staging. It also includes the modifier fixes, bridge cell types, shared host-output dispatcher, Git service and the three small-crate visibility checks. The bottom row and list redesigns are not in this cut.
