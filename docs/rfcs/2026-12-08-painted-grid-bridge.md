---
rfc: 2026-12-08-painted-grid-bridge
title: Drive one editor with a painted-grid stdio bridge
authors: [strop maintainers]
created: 2026-12-08
updated: 2026-12-27
status: accepted
implementation: in-progress
issue: https://github.com/stropdev/strop/issues/403
milestone: 'GUI 2: GUI MVP (native Windows)'
supersedes: []
superseded_by: []
blocked_on: []
---

# One editor, painted cells across stdio

Decision: [#403](https://github.com/stropdev/strop/issues/403), under [#371](https://github.com/stropdev/strop/issues/371). The client must not link the Linux editor or reproduce its presentation logic. Unlike the retired semantic protocol, v1 sends the output of the ordinary cell renderer. No daemon, second editor, GUI toolkit or alternate service path.

**Startup.** `strop --ui-stdio` takes zero or one ordinary file operand; `-` is refused because stdin is the transport. Both peers send `Hello` first. Before `initial_editor` (including opening a file, restoring a session or launching services), compare the protocol versions. Either peer can refuse with `Bye` naming both versions. Successful negotiation enters the same startup path as the TUI. A client's in-session `Close` or EOF requests orderly shutdown; the server ends with `Bye`.

**Wire.** `strop-bridge` owns the portable, versioned schema, not editor types. Messages are serde JSON prefixed by a little-endian u32 byte length; a fixed cap is checked before payload allocation. One complete row is a sequence of `[length,symbol,fg,bg,underline,modifiers,skip]` runs using the tape's colour codes. Frame coordinates are zero-based cells. Focus identifies the active pane index, generational document (generation in the high 32 bits), and prepared revision. The cursor and whether a text input is active accompany each frame.

**Flow.** One frame may await acknowledgement. Keep its grid until acknowledged, and replace an unsent frame with the latest painted state. Diff against the acknowledged grid, not the last one painted. Attach, resize and full repaint invalidate the baseline. Keys, text, paste and mouse enter the recorded frontend event path; frames and clipboard writes do not become editor inputs.

**Clipboard.** The clipboard worker asks the client with a request ID. A matching reply completes it; after two seconds a missing reply is a typed failure. A clipboard write that won't fit one message is refused visibly, without truncation, changing the register, or closing the session. [#408](https://github.com/stropdev/strop/issues/408) owns chunking in a later protocol.

**Verification.** Cross-check the portable crate for Windows; exercise framing, input conversion, acknowledged diffs, mismatched startup, clipboard and cell parity with a child-process client. Keep the ordinary TUI goldens, headless and replay gates. The Windows application is not part of this decision.

**Reading while writing.** Both pipes are bounded, so a side that blocks writing while it is not reading can stop the other side from ever reading, and then both wait for ever. Every client reads on a thread that never waits for a write (the test harness included). The server's reader takes acknowledgements without passing through the request channel, and the server holds one batch of output and parks its loop while the client has not read it: with that batch unread the loop applies no request, the client's `Close` included. The model shows the consequence (`models/mutants/Bridge-client-does-not-read.cfg`: full pipes, a parked loop, a blocked reader, a client stuck writing; TLC reports the deadlock), and the rule is stated in [bridge.md](../specs/bridge.md#rules) with D-038. Checked by `models/Bridge.tla` ([#515](https://github.com/stropdev/strop/issues/515)).

## Amendments of 2026-12-26

From the triage of Gemini's critique of 0.83.0 ([record](2026-12-26-independent-critique-0.83.md), [#1094](https://github.com/stropdev/strop/issues/1094)). The contract a component must meet stays in [bridge.md](../specs/bridge.md) and is changed there first, by the pull request that builds each part.

**Status.** The maintainer accepted both amendments on 2026-12-27, as relayed by the coordinating agent (the record's decision log says how). One part is newer than that answer and is **proposed**: the byte budget in *Frames in flight*, which replaced a plain count of frames after Gemini's follow-up.

### Frames in flight

**Problem.** *Flow* allows one frame to await acknowledgement and diffs against the acknowledged grid. Over a pipe that costs nothing. Over SSH with a round trip of `R` it means at most `1/R` frames a second, and a key that reaches the editor just after a frame left waits for that frame's acknowledgement before its own frame can go, so its echo takes between `R` and `2R`. Remote editing is moving onto this path alone ([#421](https://github.com/stropdev/strop/issues/421), [#1101](https://github.com/stropdev/strop/issues/1101), [#423](https://github.com/stropdev/strop/issues/423)).

**Decision.** The server may send a frame when no frame is unacknowledged. It may also send one when fewer than `FRAME_CAP` frames are unacknowledged and their encoded bytes together are less than `BYTE_BUDGET`. It diffs each frame against the grid of the last frame it sent.

- **Why the last frame sent is a sound base.** The transport is a pipe, a Unix socket or an SSH channel: bytes arrive in order or the connection ends. A client applies frame `k` only after `k - 1`. So when it applies `k` it holds the grid of `k - 1`, whether or not its acknowledgement has reached the server. The acknowledged grid is not needed as a base.
- **Why bytes and not only a count.** The server already stops when the client does not read: it holds one batch of output and parks (D-038). But between the server and a remote client sit the pipe, `ssh` and the TCP send buffer, which together hold megabytes. On a link with little bandwidth, eight screen-sized frames would be accepted at once and would then queue there, in front of the frame the user is waiting for. A typing frame carries one or two rows; a scroll carries every row. So the rule counts bytes: small frames follow each other without waiting, and one large frame fills the budget, after which the rule is today's (one in flight, the newest paint replaces a waiting one).
- **The bound.** Before a frame is sent, less than `BYTE_BUDGET` is unacknowledged. So at most `BYTE_BUDGET` more bytes are ahead of any frame than under the single-frame rule: at bandwidth `B`, at most `BYTE_BUDGET / B` more delay.
- **The size** of a frame is the length of its encoded message as written, header included. It is recorded when the frame is sent and released when it is acknowledged, in the same machine that decides. An acknowledgement of `k` covers every frame up to `k`; of a frame never sent, it ends the session, as now.
- An unsent paint is still replaced by the latest one. Attach, resize and a full repaint still send a full frame.
- **The constants** start at `FRAME_CAP = 8` and `BYTE_BUDGET = 32 KiB` and are fixed by measurement: a bench that delays the link and limits its bandwidth ([#1098](https://github.com/stropdev/strop/issues/1098)) gives typing echo, frames per second and the delay of a key typed after a held scroll, before and after ([#1099](https://github.com/stropdev/strop/issues/1099)). One fixed budget cannot be best for a fast link and a slow one. It is chosen for the slow one, because a fast link loses only frame rate while scrolling a large window, and a slow link would lose responsiveness.

**The wire does not change.** No message gains or loses a field, and a client that follows the existing rule (apply in order, check, acknowledge) needs no change. The protocol stays 2 and no capability is added.

**Checks.** `BRIDGE-5` becomes "a frame is sent only when no frame is unacknowledged, or when fewer than `FRAME_CAP` are and their encoded bytes total less than `BYTE_BUDGET`". `BRIDGE-7` becomes "a frame is diffed against the grid of the last frame sent, never against a paint that was not sent". `BRIDGE-6` (after frame `k` the client's grid is the server's grid `k`) is unchanged and is what the model and, later, Lean hold ([#514](https://github.com/stropdev/strop/issues/514), which therefore comes after #1099). In the model a frame has a size from a small set, and the budget and the cap are constants, each with a mutant.

**Alternatives.**
- Doing nothing until remote editing is in daily use: #514 would prove a rule about to change, and #423 would already have removed the other remote path.
- A count of frames alone (`WINDOW = 8`), which this amendment proposed first: it queues stale frames on a slow link, as above.
- A budget that follows the measured round trip or the rate of acknowledgements: it would suit every link, and it would put a clock and an estimator into a machine that is to be proved. Not now; the bench will show whether one constant is enough.
- Keeping the acknowledged grid as the base with several frames in flight: it needs a grid per frame in flight and buys nothing on an ordered stream.
- Predicting keys in the client: declined in #379; it would put editor semantics in the client.

### A terminal client

**Problem.** The terminal runs the editor in its own process (foundation RFC, decision 4). A session that outlives its client ([#405](https://github.com/stropdev/strop/issues/405)) can therefore be used from the window only, and `strop session attach` in a terminal is a byte pipe. The maintainer decided on 2026-12-20 that the TUI's `ssh://` speaks this protocol over `ssh host strop --ui-stdio`, which needs a terminal client in any case.

**Decision.**

- `strop FILE` stays as it is: in process, on the same `Session`. Decision 4 is not reopened.
- `strop session attach` with a terminal on stdin and stdout runs a terminal client of the bridge: the terminal's decoder on the input side, `strop_bridge::frames::Mirror` and the terminal's presenter on the output side, and the capabilities `title`, `mouse_capture` and `detach`. With a pipe on either side it forwards bytes as today. Until the client exists, a terminal is refused with a message ([#1095](https://github.com/stropdev/strop/issues/1095)).
- The receiver's half of the frame machine moves from the window into `strop-bridge` first ([#1097](https://github.com/stropdev/strop/issues/1097); D-037), so the two clients share one.
- `:detach` is a new ex command. In a session server it detaches the attached client, as a client's `Detach` does. Anywhere else it is refused with a message. The reducer decides from a startup value, so a replay decides the same.
- One client at a time stays. Attaching from a terminal takes the session over from the window, and the reverse, by the existing rule. That gives one session that moves between the two. Several clients at once was asked of the maintainer and answered on 2026-12-27: not now ([#1103](https://github.com/stropdev/strop/issues/1103)).
- The same client, over `ssh … strop --ui-stdio`, is the TUI's host-side `ssh://` ([#1101](https://github.com/stropdev/strop/issues/1101)).

**Checks.** The conformance suite runs its scenarios through `strop session attach` in a pseudo-terminal as a fourth driver (`SESS-4`). `models/Detach.tla` is unchanged.

**Alternatives.** Making every terminal a client of a background server: it would put a process and a socket between a keystroke and the screen for the common case, and was decided against on 2026-12-09. A detach chord in the client instead of `:detach`: it would be a key the editor does not know about and could not show in help.

Issues: [#1100](https://github.com/stropdev/strop/issues/1100) (the client and `:detach`), after #1097 and after the second slice of [#1033](https://github.com/stropdev/strop/issues/1033).
