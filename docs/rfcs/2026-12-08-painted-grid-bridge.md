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

## Amendments proposed on 2026-12-26

From the triage of an independent critique ([record](2026-12-26-independent-critique-0.83.md), [#1094](https://github.com/stropdev/strop/issues/1094)). **Proposed, not accepted:** they change *Flow* above and add a second client, so they need the maintainer. The contract a component must meet stays in [bridge.md](../specs/bridge.md) and is changed there first, by the pull request that builds each part.

### Frames in flight

**Problem.** *Flow* allows one frame to await acknowledgement and diffs against the acknowledged grid. Over a pipe that costs nothing. Over SSH with a round trip of `R` it means at most `1/R` frames a second, and a key that reaches the editor just after a frame left waits for that frame's acknowledgement before its own frame can go, so its echo takes between `R` and `2R`. Remote editing is moving onto this path alone ([#421](https://github.com/stropdev/strop/issues/421), [#1101](https://github.com/stropdev/strop/issues/1101), [#423](https://github.com/stropdev/strop/issues/423)).

**Decision.** The server may have up to `WINDOW` frames unacknowledged, and diffs each frame against the grid of the last frame it sent.

- The transport is a pipe, a Unix socket or an SSH channel: bytes arrive in order or the connection ends. A client applies frame `k` only after `k - 1`. So when it applies `k` it holds the grid of `k - 1`, whether or not its acknowledgement has reached the server. The acknowledged grid is not needed as a base.
- The acknowledgement keeps one job: it bounds how many frames can be on their way to a client that has fallen behind. An acknowledgement of `k` covers every frame up to `k`; of a frame never sent, it ends the session, as now.
- An unsent paint is still replaced by the latest one. Attach, resize and a full repaint still send a full frame. The server still holds one batch of output and parks while the client has not read it.
- `WINDOW` starts at 8 and is fixed by measurement: a bench that delays the link by 0, 50 and 100 ms ([#1098](https://github.com/stropdev/strop/issues/1098)) gives typing echo and frames per second before and after ([#1099](https://github.com/stropdev/strop/issues/1099)).

**The wire does not change.** No message gains or loses a field, and a client that follows the existing rule (apply in order, check, acknowledge) needs no change. The protocol stays 2 and no capability is added.

**Checks.** `BRIDGE-5` becomes "at most `WINDOW` frames are unacknowledged" and `BRIDGE-7` "a frame is diffed against the grid of the last frame sent, never against a paint that was not sent". `BRIDGE-6` (after frame `k` the client's grid is the server's grid `k`) is unchanged and is what the model and, later, Lean hold ([#514](https://github.com/stropdev/strop/issues/514), which therefore comes after #1099).

**Alternatives.** Doing nothing until remote editing is in daily use: #514 would prove a rule about to change, and #423 would already have removed the other remote path. Keeping the acknowledged grid as the base with several frames in flight: it needs a grid per frame in flight and buys nothing on an ordered stream. Predicting keys in the client: declined in #379; it would put editor semantics in the client.

### A terminal client

**Problem.** The terminal runs the editor in its own process (foundation RFC, decision 4). A session that outlives its client ([#405](https://github.com/stropdev/strop/issues/405)) can therefore be used from the window only, and `strop session attach` in a terminal is a byte pipe. The maintainer decided on 2026-12-20 that the TUI's `ssh://` speaks this protocol over `ssh host strop --ui-stdio`, which needs a terminal client in any case.

**Decision.**

- `strop FILE` stays as it is: in process, on the same `Session`. Decision 4 is not reopened.
- `strop session attach` with a terminal on stdin and stdout runs a terminal client of the bridge: the terminal's decoder on the input side, `strop_bridge::frames::Mirror` and the terminal's presenter on the output side, and the capabilities `title`, `mouse_capture` and `detach`. With a pipe on either side it forwards bytes as today. Until the client exists, a terminal is refused with a message ([#1095](https://github.com/stropdev/strop/issues/1095)).
- The receiver's half of the frame machine moves from the window into `strop-bridge` first ([#1097](https://github.com/stropdev/strop/issues/1097); D-037), so the two clients share one.
- `:detach` is a new ex command. In a session server it detaches the attached client, as a client's `Detach` does. Anywhere else it is refused with a message. The reducer decides from a startup value, so a replay decides the same.
- One client at a time stays. Attaching from a terminal takes the session over from the window, and the reverse, by the existing rule. That gives one session that moves between the two. Several clients at once is a separate question for the maintainer ([#1103](https://github.com/stropdev/strop/issues/1103)).
- The same client, over `ssh … strop --ui-stdio`, is the TUI's host-side `ssh://` ([#1101](https://github.com/stropdev/strop/issues/1101)).

**Checks.** The conformance suite runs its scenarios through `strop session attach` in a pseudo-terminal as a fourth driver (`SESS-4`). `models/Detach.tla` is unchanged.

**Alternatives.** Making every terminal a client of a background server: it would put a process and a socket between a keystroke and the screen for the common case, and was decided against on 2026-12-09. A detach chord in the client instead of `:detach`: it would be a key the editor does not know about and could not show in help.

Issues: [#1100](https://github.com/stropdev/strop/issues/1100) (the client and `:detach`), after #1097 and after the second slice of [#1033](https://github.com/stropdev/strop/issues/1033).
