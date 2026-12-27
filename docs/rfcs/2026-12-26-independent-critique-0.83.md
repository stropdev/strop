---
rfc: 2026-12-26-independent-critique-0.83
title: Triage an independent critique of 0.83.0 and record a verdict on every point
status: draft
implementation: n/a
authors: [Fable]
created: 2026-12-26
updated: 2026-12-27
issue: https://github.com/stropdev/strop/issues/1094
milestone: null
supersedes: []
superseded_by: []
blocked_on: ['maintainer: #1102, #1103, #1104, #1105, #1106, #1107, #80, and the order question below']
---

# RFC: Triage of an independent critique of 0.83.0

## Problem and observable outcome

Tracking issue: [#1094](https://github.com/stropdev/strop/issues/1094). An outside reader went through the tree at `2a9e08cd` (0.83.0 prepared on `main`) and wrote a critique of the architecture, the product and the verification process. Its author is not known to this record. This document checks each of its claims against the code, gives a verdict on every point, and says where the adopted points went. It is a record like the critiques of 0.52 to 0.56; the designs it adopts are amendments to the RFCs that govern their area, not new decisions here.

**The critique in short.**

- **Architecture.** The terminal is not a client of the bridge, so the session server serves only the window. A session takes one client at a time, and the editor's modal and view state is editor-wide, so two people (or one person in two clients with separate cursors) cannot share a session without a change to the data model. Remote editing is between two designs, and the one it is moving to sends one frame per acknowledgement, which is slow over a link with latency, and needs strop on the host, which is built for one platform. The engine's split is planned well and half done. The window paints a grid and will never be a native interface.
- **Product.** Moving marks off `m` breaks the promise of Vim's keys. The editor has no way out for the long tail: no grammar for common file types and no way to add one, no external formatter, no key remapping. The window is tied to WSL although little in it needs WSL.
- **Process.** The tape's version rises with every visual change. Lean is spent on interface geometry.
- **Its order of work.** Finish the engine boundary; make the terminal a bridge client; decide between mirroring and collaboration and widen the frame window; open the window's launcher and add platforms; restore a few ways out.

Non-goals of this record: accepting anything on the maintainer's behalf, and changing code. Where a point would reverse a decision the maintainer took, it is a question with a recommendation, not a plan.

## Proof and test obligations

Nothing here changes the kernel. Each adopted point names its checks in its issue:

- Frames in flight ([#1099](https://github.com/stropdev/strop/issues/1099)): `BRIDGE-5` and `BRIDGE-7` are restated; `models/Bridge.tla` keeps `ClientGridMatches` and bounds the frames in flight by a constant, with a mutant for each; the wire logs are validated against it. #514 proves the restated sentences, after this.
- The terminal client ([#1100](https://github.com/stropdev/strop/issues/1100)): the conformance suite gains a driver, so `SESS-4` covers a fourth path. `models/Detach.tla` does not change: one client at a time stays.
- The tape's two versions ([#1096](https://github.com/stropdev/strop/issues/1096)): a paint change without a raise still fails the golden replay; a fresh recording still has its cells compared.

## Decision and alternatives

### Verdicts

"Covered" means an open issue already holds the point. "Owner" means the point reverses a recorded decision of the maintainer, so it is a question.

| # | Point | Verdict | Evidence and where it went |
|---|---|---|---|
| 1 | The terminal does not speak the bridge; `strop session attach` in a terminal is a byte pipe | **Adopt, changed** | True: `crates/strop/src/session_command.rs:48-58` forwards stdin and stdout with no terminal check; the terminal drives `Session` in process (decision 4 of the foundation RFC). A terminal client was already implied by the decision of 2026-12-20 that the TUI's `ssh://` speaks the bridge, and nothing tracked it. Now [#1095](https://github.com/stropdev/strop/issues/1095) (refuse a terminal, today), [#1097](https://github.com/stropdev/strop/issues/1097) and [#1100](https://github.com/stropdev/strop/issues/1100). `strop FILE` stays in process |
| 2 | One client at a time rules out the terminal and the window on one session at once | **Owner** | True and decided: #371 Q5, `DETACH-1`, "more than one client" out of scope in `bridge.md` and `session.md`. [#1103](https://github.com/stropdev/strop/issues/1103). Moving a session between the window and a terminal needs only #1100 |
| 3 | Sharing a session between people needs per-client modal and view state | **Reject as a plan** | The analysis is right (`docs/specs/state.md`, D-021). #374 was closed as not planned on 2026-12-09. Listed as the third option in #1103 with its cost, and not recommended |
| 4 | The loop parks for one client that does not read (D-038) | **No change** | It matters only with several clients; it is one of the costs listed in #1103 |
| 5 | Remote editing is between two designs | **Covered** | #421 and #423. The TUI's half had no issue of its own: [#1101](https://github.com/stropdev/strop/issues/1101) |
| 6 | One frame per acknowledgement is slow over a link with latency | **Adopt, changed** | True of `frames.rs` and `BRIDGE-5`. Measure first ([#1098](https://github.com/stropdev/strop/issues/1098)), then a window on the server side with no change to the wire ([#1099](https://github.com/stropdev/strop/issues/1099)). Design: [the bridge RFC's amendment](2026-12-08-painted-grid-bridge.md#amendments-proposed-on-2026-12-26) |
| 7 | A host must run strop, which is built for x86_64 Linux only; the install must be easy | **Owner** for the platform; **covered** for the install | Installing on request is in #421 and #1101. A second target reverses "every other platform is out of scope": [#1104](https://github.com/stropdev/strop/issues/1104) |
| 8 | The engine's split is half done | **Covered** | Every number checks out: 127,445 lines, a cycle of 39 modules, 67 fields, 150 `impl Editor` blocks, 548 of 970 baseline entries. #499, #500, #501, #532, #481. One thing to settle: see *The order question* |
| 9 | A painted grid limits the window (no smooth scrolling, no proportional text, no accessibility tree) | **No action** | True, and chosen: grid first (#371 Q3), cells as the output contract (decision 5), #402 dropped by the maintainer, native widgets after "GUI 3" (2026-12-20) |
| 10 | `m` for surround and `gm` for marks break Vim's keys | **Owner** | Decided on 2026-11-29 against the RFC's first recommendation. 0.82.0 has since removed `mm`, `mi` and `ma`. [#1102](https://github.com/stropdev/strop/issues/1102) |
| 11 | Keys changed in 0.80 and 0.82; settle them before wider distribution | **Defer** | strop has one user and breaking changes are allowed (2026-12-20). Part of #1102 and of the 1.0 decision (F18) |
| 12 | Twenty compiled-in grammars and no way to add one | **Owner**; the remedy is **rejected** | The gap is real. Loading a grammar library at run time is not possible in a static musl executable. Restoring grammars reverses #465: [#1105](https://github.com/stropdev/strop/issues/1105) |
| 13 | No external formatter | **Owner** | True: formatting is the language server's only. The critique missed that `languages.toml` already names commands per language, with `:trust` for a project's. [#1106](https://github.com/stropdev/strop/issues/1106) |
| 14 | No key remapping | **Covered** | #80, which waits for the owner; a recommendation was added there |
| 15 | The window is tied to WSL; add SSH, a local child, containers, ARM64 and macOS | **Covered** in part, **owner** for the rest | SSH is #421; a local child on Linux is #396. A launch by any command and a macOS build: [#1107](https://github.com/stropdev/strop/issues/1107). ARM64: #1104 |
| 16 | The tape's version rises with every visual change | **Adopt, changed** | The rule is as described, the cause mostly is not: of 35 raises since 2026-12-09, five were paint only. Those five still cost a full re-record each, and twenty redraws are queued. [#1096](https://github.com/stropdev/strop/issues/1096) |
| 17 | Lean should not prove interface geometry such as the tab line | **Reject** | `crates/strop-kernel/src/tabline.rs` has not changed since 2026-11-29, through two redesigns of the look, so there is no maintenance cost to point at. Its proof replaced a 31 second test sweep (#324). What is planned next is already the edit spine and the bridge machines (#510 to #514) |
| 18 | Finish the engine boundary before widening the server | **Covered** | It is the recorded order: 0.84.0, then "Foundation 4", then the window |

### What the critique got wrong, or what is out of date

- **There is no 0.83.0 release yet.** The tree says 0.83.0, but at the time of this triage there is no `v0.83.0` tag and the latest published release is v0.82.0. The Windows window has no public download (#382, deferred).
- **"10 frames a second" is the bound, not the experience.** A waiting paint is replaced by a newer one, so the user sees the newest state up to ten times a second at 100 ms. What is lost is the frames between, and time: a key waits between one and two round trips. That every key pays one round trip is true of any design that paints on the host; predicting keys in the client was declined on purpose (#379).
- **Run-time grammar loading "like Helix"** cannot work in the released binary, which is statically linked against musl.
- **`gs` as a home for surround** is taken: it switches between a source file and its header.
- **The tape.** The numbers are right (16 to 51). Attributing them to cosmetic changes is not: most raises were scheduler tickets and other reducer changes.
- **Proof friction on the tab line** is not visible in the history.
- **"Five to ten times the audience"** from more platforms is given without a basis.
- **Configuration.** Six settings is right. The critique did not see `languages.toml`.
- **Stale text it relied on, in this repository:** doctrine 1 in `AGENTS.md` still describes `mm`, `mi` and `ma`, which 0.82.0 removed. Noted in #1102.

Not checked here: the count of Neovim comparison cases, the total line count, that the 0.1 design contract rejected the `m` prefix, and which bugs the models caught.

### The designs that were adopted

- **Frames in flight** and **a terminal client**: [amendments to the bridge RFC](2026-12-08-painted-grid-bridge.md#amendments-proposed-on-2026-12-26).
- **The tape's two versions**: [an amendment to decision 7 of the foundation RFC](2026-12-09-foundation-engine-server-presentation.md#decision-log-and-as-built-notes).

Alternatives considered for the frame window: leaving it until remote editing is in use (the proof in #514 would then be written for a rule about to change, and #423 would remove the only other remote path first); a new capability (not needed, since no message changes); keeping the acknowledged grid as the base with several frames in flight (it would need a grid per frame in flight, and the ordered stream makes it unnecessary).

### The order question

The recorded order is 0.84.0, then the rest of "Foundation 4", then the window. "Foundation 4" ends with the engine on the clean list (#500, pull request 6). The engine still holds the remote job family and depends on `strop-remote`, and both #499 and #500 say that #423 deletes that code so that it is never converted. #423 waits for #421 and now for #1101, which are in "GUI 4".

So the last step of "Foundation 4" cannot be taken before "GUI 4" without converting code that is about to be deleted. **Recommendation:** "Foundation 4" runs to the end of #501 and to pull request 5 of #500; then the bridge and remote work of "GUI 4" through #423; then pull request 6 of #500 closes "Foundation 4". Until the maintainer answers, the queue follows the recorded order and stops "Foundation 4" before that step.

## Compatibility and delivery

Nothing in this record changes a key, a file or a session. Each adopted issue says what it changes: #1099 changes no message, so protocol 2 stays; #1100 adds `:detach`; #1096 raises the tape's semantic version once; #1095 makes a command that could not have worked refuse.

The ordered queue across milestones is the summary comment on [#458](https://github.com/stropdev/strop/issues/458), linked from #1094. Unfinished outcomes are tracked in the issues, not here.

## Decision log and as-built notes

- 2026-12-26: drafted from the critique and the tree at `2a9e08cd`. Seven issues adopted (#1095 to #1101), six questions opened for the maintainer (#1102 to #1107), #80 extended. Nothing is accepted until the maintainer says so.
