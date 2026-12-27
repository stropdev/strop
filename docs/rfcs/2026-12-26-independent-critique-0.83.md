---
rfc: 2026-12-26-independent-critique-0.83
title: Triage an independent critique of 0.83.0 and record a verdict on every point
status: accepted
implementation: n/a
authors: [Fable]
created: 2026-12-26
updated: 2026-12-27
issue: https://github.com/stropdev/strop/issues/1094
milestone: null
supersedes: []
superseded_by: []
blocked_on: ['maintainer: the byte budget of #1099']
---

# RFC: Triage of an independent critique of 0.83.0

## Problem and observable outcome

Tracking issue: [#1094](https://github.com/stropdev/strop/issues/1094). Gemini, asked for an outside review, went through the tree at `2a9e08cd` (0.83.0 prepared on `main`) and wrote a critique of the architecture, the product and the verification process. It later answered follow-up questions; those are in *Second pass* below. This document checks each of its claims against the code, gives a verdict on every point, and says where the adopted points went. It is a record like the critiques of 0.52 to 0.56; the designs it adopts are amendments to the RFCs that govern their area, not new decisions here.

**The critique in short.**

- **Architecture.** The terminal is not a client of the bridge, so the session server serves only the window. A session takes one client at a time, and the editor's modal and view state is editor-wide, so two people (or one person in two clients with separate cursors) cannot share a session without a change to the data model. Remote editing is between two designs, and the one it is moving to sends one frame per acknowledgement, which is slow over a link with latency, and needs strop on the host, which is built for one platform. The engine's split is planned well and half done. The window paints a grid and will never be a native interface.
- **Product.** Moving marks off `m` breaks the promise of Vim's keys. The editor has no way out for the long tail: no grammar for common file types and no way to add one, no external formatter, no key remapping. The window is tied to WSL although little in it needs WSL.
- **Process.** The tape's version rises with every visual change. Lean is spent on interface geometry.
- **Its order of work.** Finish the engine boundary; make the terminal a bridge client; decide between mirroring and collaboration and widen the frame window; open the window's launcher and add platforms; restore a few ways out.

Non-goals of this record: accepting anything on the maintainer's behalf, and changing code. Where a point would reverse a decision the maintainer took, it is a question with a recommendation, not a plan.

## Proof and test obligations

Nothing here changes the kernel. Each adopted point names its checks in its issue:

- Frames in flight ([#1099](https://github.com/stropdev/strop/issues/1099)): `BRIDGE-5` and `BRIDGE-7` are restated; `models/Bridge.tla` keeps `ClientGridMatches` and bounds the frames in flight by a count and by their bytes, with a mutant for each; the wire logs are validated against it. #514 proves the restated sentences, after this.
- The terminal client ([#1100](https://github.com/stropdev/strop/issues/1100)): the conformance suite gains a driver, so `SESS-4` covers a fourth path. `models/Detach.tla` does not change: one client at a time stays.
- The tape is not changed: the proposal to give painted cells their own version was withdrawn (verdict 16).

## Decision and alternatives

### Verdicts

"Covered" means an open issue already holds the point. "Decided" means the point touched a recorded decision of the maintainer, was put as a question in the first pass, and was answered on 2026-12-27.

| # | Point | Verdict | Evidence and where it went |
|---|---|---|---|
| 1 | The terminal does not speak the bridge; `strop session attach` in a terminal is a byte pipe | **Adopt, changed** | True: `crates/strop/src/session_command.rs:48-58` forwards stdin and stdout with no terminal check; the terminal drives `Session` in process (decision 4 of the foundation RFC). A terminal client was already implied by the decision of 2026-12-20 that the TUI's `ssh://` speaks the bridge, and nothing tracked it. Now [#1095](https://github.com/stropdev/strop/issues/1095) (refuse a terminal, today), [#1097](https://github.com/stropdev/strop/issues/1097) and [#1100](https://github.com/stropdev/strop/issues/1100). `strop FILE` stays in process |
| 2 | One client at a time rules out the terminal and the window on one session at once | **Decided: not now** | True and decided: #371 Q5, `DETACH-1`, "more than one client" out of scope in `bridge.md` and `session.md`. The maintainer confirmed it on 2026-12-27 ([#1103](https://github.com/stropdev/strop/issues/1103), closed). Moving a session between the window and a terminal needs only #1100 |
| 3 | Sharing a session between people needs per-client modal and view state | **Reject as a plan** | The analysis is right (`docs/specs/state.md`, D-021). #374 was closed as not planned on 2026-12-09. Listed as the third option in #1103 with its cost, and not recommended |
| 4 | The loop parks for one client that does not read (D-038) | **No change** | It matters only with several clients; it is one of the costs listed in #1103 |
| 5 | Remote editing is between two designs | **Covered** | #421 and #423. The TUI's half had no issue of its own: [#1101](https://github.com/stropdev/strop/issues/1101) |
| 6 | One frame per acknowledgement is slow over a link with latency | **Adopt, changed** | True of `frames.rs` and `BRIDGE-5`. Measure first, with delay and a bandwidth limit ([#1098](https://github.com/stropdev/strop/issues/1098)), then several frames in flight within a byte budget, on the server side, with no change to the wire ([#1099](https://github.com/stropdev/strop/issues/1099)). Design: [the bridge RFC's amendment](2026-12-08-painted-grid-bridge.md#amendments-of-2026-12-26). The critique asked for 8 to 16 frames; its follow-up showed that a count alone queues stale frames on a slow link |
| 7 | A host must run strop, which is built for x86_64 Linux only; the install must be easy | **Decided: no** second target; **covered** for the install | Installing on request is in #421 and #1101. The maintainer declined an ARM64 build on 2026-12-27: there is no ARM64 machine, releases are built locally, and the release should not depend on hosted runners ([#1104](https://github.com/stropdev/strop/issues/1104), closed). A host of another architecture is refused with a message, and #423 ends editing on such hosts |
| 8 | The engine's split is half done | **Covered** | Every number checks out: 127,445 lines, a cycle of 39 modules, 67 fields, 150 `impl Editor` blocks, 548 of 970 baseline entries. #499, #500, #501, #532, #481. One thing to settle: see *The order question* |
| 9 | A painted grid limits the window (no smooth scrolling, no proportional text, no accessibility tree) | **No action** | True, and chosen: grid first (#371 Q3), cells as the output contract (decision 5), #402 dropped by the maintainer, native widgets after "GUI 3" (2026-12-20) |
| 10 | `m` for surround and `gm` for marks break Vim's keys | **Decided: reversed** | The choice of 2026-11-29 went against the RFC's first recommendation, and 0.82.0 has since removed `mm`, `mi` and `ma`. On 2026-12-27 the maintainer decided: marks back on `m`, surround on `ys` `yss` `cs` `ds` and Visual `S`, `gm` removed. [Amendment](2026-11-29-pending-key-cards-and-surround.md#5-amendment-of-2026-12-27-marks-return-to-m-surround-is-ys-cs-ds); [#1102](https://github.com/stropdev/strop/issues/1102), then #347 |
| 11 | Keys changed in 0.80 and 0.82; settle them before wider distribution | **Defer** | strop has one user and breaking changes are allowed (2026-12-20). #1102 and #347 move these keys once more, back to back; the rest is the 1.0 decision (F18) |
| 12 | Twenty compiled-in grammars and no way to add one | **Decided: yes** to a small set under a size budget; the remedy is **rejected** | The gap is real. Loading a grammar library at run time is not possible in a static musl executable. On 2026-12-27 the maintainer approved Dockerfile and Makefile. SQL, C#, HCL and Nix are not added: the maintainer does not use them. [#1105](https://github.com/stropdev/strop/issues/1105) |
| 13 | No external formatter | **Decided: yes**, after "Foundation 4", by an RFC | True: formatting is the language server's only. The critique missed that `languages.toml` already names commands per language, with `:trust` for a project's. Accepted: [format with an external command](2026-12-27-external-formatter.md); [#1106](https://github.com/stropdev/strop/issues/1106). Found on the way: a formatting request has no deadline ([#1109](https://github.com/stropdev/strop/issues/1109)) |
| 14 | No key remapping | **Decided: later** | #80 stays in "Later" (2026-12-27); a recommendation is recorded there for when it is taken up |
| 15 | The window is tied to WSL; add SSH, a local child, containers, ARM64 and macOS | **Covered** in part; **decided** for the rest | SSH is #421; a local child on Linux is #396. On 2026-12-27 the maintainer said yes to a launch by any command ([#1107](https://github.com/stropdev/strop/issues/1107)) and no to macOS and to ARM64 (no machine for either) |
| 16 | The tape's version rises with every visual change | **Reject** (adopted in the first pass, then withdrawn) | The rule is as described, the cause mostly is not: of the 50 raises, four changed painted cells only (versions 42, 45, 48 and 51) and a fifth (41) palettes and the theme picker's rows. The first pass proposed a second version number for painted cells ([#1096](https://github.com/stropdev/strop/issues/1096)). Withdrawn: see *Second pass* |
| 17 | Lean should not prove interface geometry such as the tab line | **Reject** | The proved function, `tabline::fit` in `crates/strop-kernel/src/tabline.rs`, has not changed since it was written on 2026-11-29 (#324), through two redesigns of the look. The file's one later commit, `95beb728` (#527, 2026-12-09), added 136 lines of tests for the mutation lane and nothing else. So there is no proof maintenance to point at. The proof replaced a 31 second test sweep. What is planned next is already the edit spine and the bridge machines (#510 to #514) |
| 18 | Finish the engine boundary before widening the server | **Covered** | It is the recorded order: 0.84.0, then "Foundation 4", then the window |

### What the critique got wrong, or what is out of date

- **There is no 0.83.0 release yet.** The tree says 0.83.0, but at the time of this triage there is no `v0.83.0` tag and the latest published release is v0.82.0. The Windows window has no public download (#382, deferred).
- **"10 frames a second" is the bound, not the experience.** A waiting paint is replaced by a newer one, so the user sees the newest state up to ten times a second at 100 ms. What is lost is the frames between, and time: a key waits between one and two round trips. That every key pays one round trip is true of any design that paints on the host; predicting keys in the client was declined on purpose (#379).
- **Run-time grammar loading "like Helix"** cannot work in the released binary, which is statically linked against musl.
- **`gs` as a home for surround** is taken: it switches between a source file and its header.
- **The tape.** The numbers are right (16 to 51). Attributing them to cosmetic changes is not: 18 raises were ticket ids shifting during the scheduler conversion (#499) and most of the rest were reducer changes. Gemini's follow-up audit agrees and withdrew the point.
- **Proof friction on the tab line** is not visible in the history.
- **"Five to ten times the audience"** from more platforms is given without a basis.
- **Configuration.** Six settings is right. The critique did not see `languages.toml`.
- **Stale text it relied on, in this repository:** doctrine 1 in `AGENTS.md` still describes `mm`, `mi` and `ma`, which 0.82.0 removed. Noted in #1102.

Not checked here: the count of Neovim comparison cases, the total line count, that the 0.1 design contract rejected the `m` prefix, and which bugs the models caught.

### The designs that were adopted

- **Frames in flight** and **a terminal client**: [amendments to the bridge RFC](2026-12-08-painted-grid-bridge.md#amendments-of-2026-12-26).
- **An external formatter**: [its own RFC](2026-12-27-external-formatter.md), because no RFC governs formatting.
- **The `m` key**: [section 5 of the pending-key cards and surround RFC](2026-11-29-pending-key-cards-and-surround.md#5-amendment-of-2026-12-27-marks-return-to-m-surround-is-ys-cs-ds).
- **Grammars** and **the window's launch command** need no RFC: each is one issue (#1105, #1107).

Alternatives considered for the frames in flight: leaving it until remote editing is in use (the proof in #514 would then be written for a rule about to change, and #423 would remove the only other remote path first); a new capability (not needed, since no message changes); keeping the acknowledged grid as the base with several frames in flight (it would need a grid per frame in flight, and the ordered stream makes it unnecessary); a count of frames with no byte budget (the first pass's design; see *Second pass*).

### The order of "Foundation 4" and #423

The recorded order is 0.84.0, then the rest of "Foundation 4", then the window. "Foundation 4" ends with the engine on the clean list (#500, pull request 6). The engine still holds the remote job family and depends on `strop-remote`, and both #499 and #500 say that #423 deletes that code so that it is never converted. #423 waits for #421 and now for #1101, which are in "GUI 4".

So the last step of "Foundation 4" cannot be taken before "GUI 4" without converting code that is about to be deleted. **Recommendation:** "Foundation 4" runs to the end of #501 and to pull request 5 of #500; then the bridge and remote work of "GUI 4" through #423; then pull request 6 of #500 closes "Foundation 4".

**Accepted on 2026-12-27**, with the caveat in the decision log: the queue now runs that way.

### Second pass: Gemini's follow-up answers

Gemini answered eight follow-up questions and marked each claim as measured, read from code, or inferred. The claims used here were read again in the tree.

| Its answer | Verdict | Reason |
|---|---|---|
| A count of frames alone queues stale frames on a slow link; bound the unacknowledged bytes as well, and always admit one frame when none is in flight | **Taken** | Right. The server stops only when the writer's one batch is full (D-038); below that sit the pipe, `ssh` and the TCP send buffer, which hold megabytes. Eight screen-sized frames can sit there, in front of the frame the user is waiting for. Its frame sizes (50 to 150 KiB) are inferred; from the encoding a full screen is tens of KiB. #1098 measures both. The starting budget is 32 KiB, the low end of its range |
| Accept one round trip per key; do not predict in the client | **Taken** | It is the standing decision (#379) |
| Keep painted cells on the tape; drop the idea of taking them off | **Taken**, and #1096 withdrawn | The first pass did not take cells off the tape; it gave them a second version number. Read again, that design has a hole: after the first paint-only raise the golden tapes are one paint version behind, their cells are skipped from then on, and a later change to the picture no longer fails them. Closing the hole means recording the tapes again at each raise, which is today's cost. Four or five raises of fifty do not pay for a second mechanism and an amendment to decision 7 |
| Formatter: a key in `languages.toml`, run without a shell, stdin to stdout, before the language server, behind the trust gate, a failure never blocks the save, unchanged output is no edit | **Taken, changed** | The shape is Helix's `formatter = { command, args }`, not a flat list: the file is Helix's shape by design (`crates/strop-lsp/src/languages.rs:14-16`). `formatter = []` as an off switch is left out. The deadline starts at 3 s, not 2 s: neither figure is measured, and a formatter that starts a runtime needs about a second before it reads anything |
| A formatting request to a language server has no deadline | **Taken** | Read in `crates/strop-lsp-io/src/client/api.rs:504-528`: the request is awaited with no timeout, and with `auto_format` a `:w` waits for it. Not reproduced. [#1109](https://github.com/stropdev/strop/issues/1109) |
| `m`: marks back on `m{a-z}`; `ys` `yss` `ds` `cs`; Visual `gS`; `gm` removed and listed as missing; no key collides | **Taken**, except Visual `gS` | The audit holds where it was checked: no motion or object starts with `s`; `gS` is unbound; Visual `S` is "change the selected lines" (`visual.rs:168`); `gs` is taken. The maintainer chose Visual `S`, vim-surround's key, over `gS`, which collides with nothing and which nobody types; `R` still changes the selected lines |
| Grammars: compile them in; no run-time loading, no WebAssembly; SQL, Dockerfile, C#, HCL, Nix in that order | **Taken** for the mechanism; the list is **candidates only** | The maintainer chose Dockerfile and Makefile. SQL and C# were cut by #465, so adding them back is the maintainer's call, made with their measured size |
| Keep the SFTP mode until an ARM64 build exists, then delete it | **Refused** in part | Deleting it is #423. The condition is not met by design: the maintainer declined an ARM64 build. The cost is stated in #423 |
| Rules for several clients at once (smallest grid wins, last active client gets one-shot requests, evict a client that does not read) | **Not used** | The maintainer said not now, and Gemini itself recommends dropping it. The rules are kept in #1103's closing comment |
| A small `[keys.normal]` table | **Not used** | Later (#80). Gemini drops it too |

## Compatibility and delivery

Nothing in this record changes a key, a file or a session. Each adopted issue says what it changes: #1099 changes no message, so protocol 2 stays; #1100 adds `:detach`; #1095 makes a command that could not have worked refuse; #1102 moves marks and surround to other keys; #1105 adds two languages; #1106 adds one key to `languages.toml`; #1107 adds one key to `gui.toml`; #423, without an ARM64 build, ends remote editing on hosts that are not x86_64 Linux.

The ordered queue across milestones is the summary comment on [#458](https://github.com/stropdev/strop/issues/458), linked from #1094. Unfinished outcomes are tracked in the issues, not here.

## Decision log and as-built notes

- 2026-12-26: drafted from the critique and the tree at `2a9e08cd`. Seven issues adopted (#1095 to #1101), six questions opened for the maintainer (#1102 to #1107), #80 extended.
- 2026-12-27: **the maintainer's answers**, relayed by the coordinating agent, not given in this repository:
  - #1103, several clients at once: not now. Closed.
  - #1104, an ARM64 Linux build: no. Closed. It no longer holds #423.
  - #1105, grammars: yes, a small set under a size budget, starting with Dockerfile and Makefile.
  - #1106, an external formatter: yes, after "Foundation 4", by an RFC.
  - #80, key remapping: later.
  - #1107: a launch by any command, yes; macOS, no.
  - #1102, `m`: decided in a second message the same day. Marks return to `m`; surround is `ys` `yss` `cs` `ds` and Visual `S`; `gm` is removed with no alias; no `Space` entry; the cards after `y`, `c` and `d` gain a surround row. Recorded as section 5 of the RFC that governs those keys.
  - "The rest" of the first pass's proposals was confirmed with that message.
  - The order of "Foundation 4" and #423, and the acceptance of this record and its amendments: the maintainer answered "sure" to one message that asked about both and named neither in the reply. The coordinating agent reads that as yes, and this record follows it.
- 2026-12-27, changed after those answers, so **not yet seen by the maintainer**: the byte budget in *Frames in flight* (#1099, #1098); the withdrawal of the tape amendment (#1096, closed); the draft RFC for the formatter; #1109.
- 2026-12-27, later the same day: the maintainer accepted the formatter RFC (#1106) and the size budget of #1105 (300 KiB a grammar, 1 MiB for the tier), and does not use the other candidate grammars, so #1105 is Dockerfile and Makefile only and measures no others. The byte budget of #1099 is still to be confirmed.
