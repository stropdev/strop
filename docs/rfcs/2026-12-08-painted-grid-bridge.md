---
rfc: 2026-12-08-painted-grid-bridge
title: Drive one editor with a painted-grid stdio bridge
authors: [strop maintainers]
created: 2026-12-08
updated: 2026-12-08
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
