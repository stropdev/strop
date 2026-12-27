# The bridge

## Purpose

The **bridge** is the wire between a session and a presentation in another process: `strop --ui-stdio` on one side, the window (`strop-gui`) on the other, a pipe between them. It carries input one way and painted cells the other, with a few typed facts that cells can't show. This spec states protocol 2. Protocol 1 is what `main` speaks; each difference is marked **today:**. Background: [painted cells across stdio](../rfcs/2026-12-08-painted-grid-bridge.md), [the native painted window](../rfcs/2026-12-08-native-painted-window.md).

## Code

| Layer | Target | Today |
|---|---|---|
| foundation | `strop-bridge`: the messages, the codec, both halves of the frame machine (`frames::Frames` for the sender, `frames::Mirror` for the receiver), `negotiate`, the wire log. No dependency on the editor, builds for Windows | messages, codec and `Frames`; the receiver's half is `strop-gui/src/grid.rs:34-70`; `negotiate` and the typed `Hello` and `Bye` are in `strop-bridge` (#523) |
| server | `strop_server::serve(session, transport)`: a reader thread, a writer thread, the session's loop ([session.md](session.md)) | `crates/strop/src/ui_stdio/` |
| presentation | `strop-gui`: a reader thread, a writer thread, the window | `strop-gui/src/session.rs` |

## Interface

```rust
// strop-bridge, protocol 2
pub const PROTOCOL: u32 = 2;         // the highest this build speaks
pub const LOWEST: u32 = 2;           // the lowest

pub struct Hello {                   // both directions. Fields are only ever added, each with a default
    pub protocol: u32,               // highest spoken; the one field protocol 1 reads
    pub lowest: u32,                 // default: `protocol`
    pub capabilities: Vec<String>,   // default: empty; an unknown name is ignored
    pub strop_version: String,       // of the program that sent it
}
pub struct Bye { pub kind: ByeKind, pub detail: String }   // detail is shown, never compared
pub enum ByeKind { Quit, Detached, Mismatch, Failed }

pub enum Client {
    Hello(Hello), Bye(Bye),
    Input(Input),                    // key, text, paste, mouse
    Resize { cols: u16, rows: u16 },
    Focus(bool),
    FrameAck { seq: u64 },
    ClipboardReply { id: u64, result: Result<String, ClipboardError> },
    ClipboardReplyBegin { id: u64, total: u64 },     // capability `clipboard_chunks`: see *Clipboard*
    ClipboardReplyChunk { id: u64, text: String },   // ditto
    SetClipboardCancel { transfer: u64 },            // ditto: the window refuses a copy
    Close,                           // the window was closed: a request, not an end
    Detach,                          // close the window, keep the session; capability `detach`
    Open { path: String },           // open a dropped file as `:e` would; capability `open`
}
pub enum Server {
    Hello(Hello), Bye(Bye),
    Frame(Frame),
    SetClipboard { text: String },
    ClipboardRead { id: u64 },
    SetClipboardBegin { transfer: u64, total: u64 },   // capability `clipboard_chunks`: see *Clipboard*
    SetClipboardChunk { transfer: u64, text: String }, // ditto
    SetClipboardCancel { transfer: u64 },              // ditto: the editor abandons a copy
    ClipboardReadCancel { id: u64 },                   // ditto: the editor stops waiting for a read
}

pub struct Frame {
    pub seq: u64,                    // 1, 2, 3, ..
    pub size: (u16, u16),            // columns, rows
    pub rows: Vec<(u16, Vec<Run>)>,  // the rows that differ from the acknowledged grid, ascending
    pub cursor: Option<(u16, u16)>,
    pub cursor_style: CursorStyle,
    pub focus: Focus,                // { pane, document, revision }: pane is the view's stable identifier
    pub text_input: bool,            // from the view
    pub facts: Option<Facts>,        // present when they differ from the acknowledged frame's, or the frame is full
}
pub struct Run(pub u16, pub String, pub u32, pub u32, pub u32, pub u16, pub bool);
//             cells    symbol      fg       bg       underline modifiers skip

pub struct Facts {                   // a field is `None` exactly when its capability was not agreed
    pub title: Option<Title>,                // capability "title"
    pub theme: Option<Theme>,                // capability "theme"
    pub mouse_capture: Option<bool>,         // capability "mouse_capture"
}
pub struct Title { pub name: String, pub dirty: bool }             // name: at most 256 bytes, no control characters
pub struct Theme { pub base: u32, pub text: u32, pub accent: u32, pub cursor: u32 }   // 0xRRGGBB

pub fn negotiate(local: &Hello, peer: &Hello) -> Result<Agreed, Bye>;   // the same function on both sides
pub struct Agreed { pub protocol: u32, pub capabilities: BTreeSet<Capability> }
```

## Rules

**Framing.** A message is a 4-byte little-endian length and that many bytes of JSON. A length over 8 MiB (`codec::MAX_PAYLOAD`) is refused before anything is allocated. End of input between messages is a clean end; inside one it is an error.

**Handshake.** Each side sends `Hello` as its first message without waiting, and reads the peer's `Hello` as its first message. The server does this before it opens a file or starts a service. With `p = min(protocols)`: the session speaks `p` if `p` is at least both `lowest` values, and uses the capabilities both sides named. Otherwise each side sends one `Bye(Mismatch)` and stops. Its detail names both ranges and both program versions, says which side is older (the one with the lower `protocol`), and how to update that side: `strop update` for the editor, the download page for the window. A side that refuses does not wait for the peer's `Bye` or parse it.

**Compatibility.** `Hello` is the one message every protocol can read: `{"Hello":{"protocol":1}}` from a protocol 1 peer is a `Hello` with `lowest = 1` and no capabilities, and is refused by the rule above. A release that raises `PROTOCOL` to N keeps `LOWEST` at N-1 or lower for at least one release cycle (F10). Protocol 2 is the floor: protocol 1 had no range and no public window. The number is raised only when an existing message changes shape or meaning. Anything a peer can do without (a new message, a new optional field) is a capability, and a side never sends a message or a field whose capability was not agreed, so no side ever receives a message it can't decode.

**Capabilities.** The list is closed: `title`, `theme`, `mouse_capture` (#533), `detach` (#405, see *Detach and reattach*; only a session server names it, `--ui-stdio` does not), `open` (#409, see *Opening a file*; both kinds of server name it). `clipboard_chunks` (#408, see *Clipboard*; both sides name it). The overview ruler (#449) is the one candidate for a further fact and waits on its own decision. Adding a name is a change to this spec. Cells remain the output: a fact is added only for something a client can't read off the cells.

**Frames.** The server keeps the grid the client has acknowledged, at most one frame in flight, and at most one painted grid waiting behind it; a newer paint replaces the waiting one.

1. A frame is sent only when none is in flight. Its `seq` is the previous one plus 1.
2. It carries the rows that differ from the acknowledged grid. It carries every row (a **full** frame) when there is no acknowledged grid, the size differs from it, or the session asked for a repaint.
3. The client applies frame `k` only if it applied `k - 1` (or `k = 1`), checks it (rows ascending, each row's runs cover exactly `cols` cells, no empty run, a frame of another size has every row, at most 131,072 cells), and then sends `FrameAck { seq: k }`. A frame that fails a check ends the session.
4. A frame is not sent when it would show the client nothing new: no row differs from the acknowledged grid, and its cursor, cursor style, focus tuple (pane, document, revision) and `text_input` equal the acknowledged frame's, and it carries no facts. A change of facts alone is still sent. A full frame is always sent. The skipped paint takes no sequence number (#442). The acknowledgement rule is unchanged, so `Bridge.tla` is too.
5. An acknowledgement of the frame in flight makes its grid the acknowledged one. Of an older frame: ignored. Of `0` or a frame never sent: the session ends.

The client paints the grid at the size the frame says, which after a resize can for a moment differ from the window's.

**Cells.** A `Run` is the tape's cell observation ([tape.md](tape.md)); colours are its codes. A cell covered by the wide glyph on its left is a **continuation**: its symbol is the empty string and its colours are the glyph's cell's. A client paints the glyph's background and the cursor across the glyph's cells. **today (protocol 1):** a continuation arrives as a space with the glyph's colours and attributes, made on the bridge's path only (`frame_capture::extend_covered_cells`); the symbol becomes empty, and the tape's observation changes, with #523.

**Cell codes (D-056).** `strop_bridge::cell` owns the numeric meanings, independent of the painter. `Color` uses 0 for the default, 1–16 for the ANSI names in order, 256–511 for indexed colours 0–255, and `0x01rrggbb` for RGB. Other numbers decode to `None`. `Style` uses the existing `Run` field (`u16`): bold 1, dim 2, italic 4, single underline 8, slow blink 16, rapid blink 32, reverse 64, hidden 128, crossed out 256. Bits combine independently; readers ignore unknown bits. The separate underline colour is a colour code, not an enable flag. Changing a host library's flag layout cannot change a recorded run.

**Facts.** The session fills the title and theme from the view and mouse capture from the last host outputs at each frame (`strop-server/src/ui_stdio/mod.rs::facts`). The window advertises all three capabilities, sets its title from `title` and sends mouse input only while `mouse_capture` is true.

**Window colours (D-061).** Before the first `theme` fact, or when `theme` was not agreed, the window uses the editor's default, Copper. The fact supplies `base` for the margin, root fill and default background, and `text` for the default foreground. The notice strip uses both. The editor has no separate cursor ink: it sends `text` as `cursor`. A block cursor draws its glyph in `base`.

Protocol 2 requires all four colours: removing `accent` would change the message shape. The window uses `cursor` if it reaches 3:1 against `base`, otherwise `accent` if it reaches 3:1, otherwise whichever of black and white contrasts more with `base`. The cells already carry their own accent colours.

**Resize.** `Resize` with a zero side or more than 131,072 cells ends the session. Only the latest resize counts. The next frame after it is full.

**Clipboard.** `SetClipboard` is a copy and has no answer. A text that does not fit in one message is not sent whole: without `clipboard_chunks` the editor keeps the register and shows a notice. `ClipboardRead { id }` asks for the system clipboard: one is outstanding at a time, ids increase, the client answers with `ClipboardReply` carrying the same `id`. A reply with another `id` is ignored. No reply within 2 s fails that paste and nothing else. The Windows window (#399) writes `SetClipboard` to the Windows clipboard, reads it on a worker thread (a stalled owner must not stop painting or input), converts CRLF to LF, and answers a non-text clipboard with `Unavailable` and, without `clipboard_chunks`, a text over one message with `TooLarge`. Ctrl+Shift+V and Shift+Insert send the clipboard as `Input::Paste`; no other chord is taken from the editor.

**Chunked clipboard** (capability `clipboard_chunks`, #408). A text of more than `clipboard::CHUNK` (1 MiB) bytes crosses in pieces, in either direction, when both sides named the capability. Without it nothing here is sent and the paragraph above is the whole rule (`BRIDGE-4`). The constants are in `strop_bridge::clipboard`: `CHUNK` = 1 MiB of text per piece (its JSON is at most 6 MiB, under `MAX_PAYLOAD`) and `MAX_TOTAL` = 64 MiB.

1. **Shape.** A transfer is a `Begin { id, total }`, then chunks, in order. `total` is the text's length in bytes, 1 to `MAX_TOTAL`. Each chunk carries a non-empty text of at most `CHUNK` bytes, cut at a character boundary; the chunks joined are the text, byte for byte. A copy (editor to window) is `SetClipboardBegin` and `SetClipboardChunk`, keyed by `transfer`, a number the editor takes from a counter of its own that increases over the session. A paste (window to editor) is `ClipboardReplyBegin` and `ClipboardReplyChunk`, keyed by the `id` of the `ClipboardRead` it answers. A text of at most `CHUNK` bytes is sent whole as before; a longer one is chunked, and a sender never sends a transfer for it any other way.
2. **Completion.** There is no end message. The transfer is complete when the chunks add up to `total`, and only then does the receiver publish: the window writes the Windows clipboard, the editor completes the read (and so the paste or the register). A chunk that would pass `total` is a violation (rule 4), and so is one that is empty or over `CHUNK` bytes. Nothing is published before completion: a transfer that does not complete leaves the clipboard and the register as they were.
3. **Cancelling.** Either side can end a transfer before it completes, and what it had received is dropped, never published. The sender abandons a copy with `SetClipboardCancel { transfer }` (from the editor) and a paste with a `ClipboardReply` of `Failed` for that `id`. The receiver refuses a copy with `SetClipboardCancel { transfer }` (from the window) and a paste with `ClipboardReadCancel { id }` (from the editor). A message of a transfer that is not the current one of its kind (cancelled, finished, superseded, unknown) is ignored, as a stale `ClipboardReply` is. The sender stops sending chunks at the cancel; chunks already on the pipe are ignored.
4. **Refusal.** A `Begin` with a `total` of 0 or over `MAX_TOTAL`, and a chunk against rule 2, cancel that transfer; they do not end the session. The editor, for a paste, fails the read ("clipboard reply is too large for the bridge" or "clipboard transfer malformed"); the window shows its notice ("paste: the clipboard text is over 64 MiB"). A sender whose text is over `MAX_TOTAL` sends nothing: the editor keeps the register and shows "clipboard copy is too large for the bridge; register kept", the window answers the read `TooLarge` and the editor fails that paste with "clipboard reply is too large for the bridge". A copy that the window refuses (a `Begin` over `MAX_TOTAL`) is answered by `SetClipboardCancel`, and the window shows "copy: the text is over 64 MiB". A paste shortcut (`Input::Paste`) has no chunks: over one message it is refused as before ("paste: the clipboard text is over 8 MiB"); `"+p` is the path for a large text. A chunked message sent without the capability ends the session as `Detach` does.
5. **One at a time, newest wins.** Each direction has at most one transfer. A `Begin` (or a whole `SetClipboard`) while one is unfinished supersedes it: its partial text is dropped, and the sender sends `SetClipboardCancel` for the old one first. A read is already one at a time.
6. **What the rest of the protocol means in the middle of a transfer.** Nothing. Frames, `FrameAck`, `Input`, `Resize`, `Focus` and `Close` are sent, received and acted on as always, and none of them cancels or completes a transfer. The editor sends at most one chunk between two turns of its loop; the window queues one chunk for its writer at a time (`strop-gui/src/clipboard.rs::wire`). So painting, acknowledgements and input wait for at most a chunk or two, never for the whole text, and the receiving thread appends a chunk and goes on reading. `Detach`, a `Bye`, the end of the connection, a take-over and a failed attach drop the transfers of that connection.
7. **Time.** The 2 s of a read run from the `ClipboardRead`, and, once the reply began, from the last chunk. A read that runs out fails that paste, and the editor sends `ClipboardReadCancel { id }` so that a window that is still sending stops. A transfer has no other deadline: a window that is slow at 1 MiB per 2 s makes progress.

**The end.** `Close` asks the editor to quit, as `:qa` would; the session goes on until the editor does. The editor may refuse it (a modified buffer, a running terminal, unconfirmed file changes) with its `:qa` message on the grid, and the reader goes on: `--ui-stdio` and a session server both pass `Request::Close` on (`:qa` as a request) and keep reading (#1014). A client whose `Close` was refused stays attached and may send it again after the user saved. End of the client's output without `Close` shuts the session down: accepted saves finish first. The server sends exactly one `Bye` as its last message, also after a failure, and then closes its output (it waits up to 2 s for the queue to drain): `Quit` when the editor quit, `Failed` with the error otherwise, `Detached` when another client took the session or the client asked to detach (*Detach and reattach*). The client exits cleanly on `Quit` and `Detached`, and shows the detail otherwise. End of the server's output without a `Bye` is a failure. Nothing follows a `Bye`, and a second `Hello` ends the session.

**Reading while writing.** Both pipes are bounded. A side that blocks writing while it is not reading can stop the other side from ever reading, and then both wait for ever. So:

- **The client reads on a thread that never waits for a write.** Reading a frame, applying it and queueing its acknowledgement don't depend on the input writer making progress. This is an obligation of every client, the test harness's included.
- **The server reads on a thread that never waits for a write.** An acknowledgement is taken by that thread without passing through the request channel, so it is not queued behind input.
- **The server holds at most one batch of output.** While the client has not read it, the session's loop is parked: no request and no completion is applied, the client's `Close` included. A client that stops reading stops the editor, and one that exits breaks the pipe and ends the session.

**The wire log.** `--bridge-log=FILE` on either side writes one JSON line per message sent or received, in order: `{"n":7,"dir":"send","kind":"Frame","seq":3,"size":[120,40],"rows":2}`. Fields: `n`, `dir` (`send` or `recv`), `kind` (the variant's name), and by kind: `seq` (`Frame`, `FrameAck`), `size` (`Frame`, `Resize`), `rows` (`Frame`: how many it carries), `facts` (`Frame`: whether present), `id` (`ClipboardRead`, `ClipboardReply`, `ClipboardReplyBegin`, `ClipboardReplyChunk`, `ClipboardReadCancel`), `transfer` (`SetClipboardBegin`, `SetClipboardChunk`, `SetClipboardCancel`), `total` (the two `Begin`s), `ok` (`ClipboardReply`), `bytes` (`SetClipboard`, the two chunks, `Input` that is a paste), `protocol`, `lowest`, `capabilities` (`Hello`), `bye` (`Bye`: its kind), and `{"kind":"Eof"}` at the end of input. Never a symbol, a key, a text or a detail. The model's trace validation (`models/validate_trace.py`, #515) reads this log. **today:** only `strop --ui-stdio` writes it (`--bridge-log=FILE`, in `strop-bridge::wirelog` and `codec::{encode,send,receive}_logged`); since #523 a `Hello` logs `protocol`, `lowest` and `capabilities` and a `Bye` logs its kind.

## Opening a file

A file dropped on the window opens in the **current** session, never in another window or process (#409). Protocol 2 stays: the message is additive (D-034).

**The capability and the message.** `open` is a capability. A server names it when it handles `Open`; a client names it when it can send one. `Open { path }` is a client message, sent only when `open` was agreed (`BRIDGE-4`). A client that did not agree has no way to open a file and shows that dropping is not available. A server that did not agree never receives one; if it does receive one anyway it ends the connection, as for any message it did not agree to (`Detach` without `detach` does the same).

**The path.** `path` is an absolute path in the editor's own file system, as the editor would read it (`/mnt/c/Users/a/note.txt`), at most 4096 bytes, with no NUL. **The client converts, the server does not.** A Windows path is converted by the window before it is sent, with `wslpath -u` through `wsl.exe`, by the same `strop-gui/src/operand.rs` and `platform.rs::path_operand` that convert a file operand at launch. Why not on the server: the server would spawn `wslpath` on the path of a request, and the editor's thread never waits on a process (AGENTS.md, the async invariant); it would be a job with its own completion, cancellation and ordering against the input that follows. The window has a place for that work already (it converts off the paint and input threads), it knows which distro it launched, and the server then has one rule to check, "an absolute path". It also keeps the wire free of a second path syntax: a server on a remote machine or a different Linux sees only paths it can open. A conversion that fails is shown by the window as its notice, and nothing is sent, so the session is unchanged. The server never rewrites `path`; one that is empty, relative, over the limit or holds a NUL is refused with a message and nothing else happens (`ssh://` and `file://` are not absolute paths and so are refused too: a drop opens a local file).

**What the server does.** It makes the request an engine `Request::Open { path }`, the same lane as input, and the engine opens the file as `:e FILE` does: the same open path and jump, with one extra guard. If the current buffer is modified, the drop is refused with `unsaved changes — save first, or :e FILE to keep this buffer`, and nothing changes. Only the explicit command switches away from unsaved work. A failed open (missing, unreadable, too large) reports as it does for `:e` and leaves the current buffer. A dropped directory lists it, as `:e DIR` does. It **never synthesises keystrokes**: the path is never typed into the command line, the picker or an embedded terminal, so a drop while a terminal owns input does not reach the terminal's child. The open switches the active window to the file, which leaves TERMINAL mode as any switch of buffer does; the terminal keeps running behind it. Nothing is answered: the result is the next frame, and the title fact follows the buffer. There is no second window.

**Several files.** A drop of several files opens the first and says so (`opened a.rs; 2 other dropped files not opened`). `:e` takes one file, an open is asynchronous so the second would be refused by the unsaved-work rule or replace the first before it was seen, and the editor has no multiple-file open that is not a split layout. The order is the order the system reports.

**The model.** `models/Bridge.tla` has `Open` as a client message that the window sends only when `open` was agreed (`OpenRule`), and as a request the server's reader takes like an `Input`; an unagreed `Open` fails the reader as a bad message does, so the session ends with `Bye(Failed)` (checked on the wire logs by trace validation, `validate_trace.py`). The facts of a frame are only those of `title`, `theme` and `mouse_capture`: `open` carries none.

**The wire log** records `Open` as `{"kind":"Open"}`; the path is never logged.

**Over a session.** `strop session attach` and a session server handle `Open` the same way (the reader passes the request on through the gate like any other); a request of a client that has been displaced is dropped with the rest (`DETACH-6`).

## Detach and reattach

A **session server** (`strop session serve`, #405) keeps one editor running across clients: the window can close and the next one finds the buffers, undo history, registers, language servers and terminals as they were. This section is the protocol of that; `--ui-stdio` is not changed and its session still ends with its client. The model is `models/Detach.tla` (the session around the connection; `Bridge.tla` is the connection). Part of the session's side is in [session.md](session.md) (*Lifetime*, `SESS-12`). Protocol 2 stays: nothing here changes an existing message (D-034).

**The capability and the message.** `detach` is a capability. A session server names it; a client names it when it can send `Detach` and can show `Bye(Detached)`. `Detach` is a client message, and a client sends it only when `detach` was agreed (`BRIDGE-4`: a side never sends a message whose capability was not agreed). A client that did not agree leaves by closing its output, which detaches as well (rule 4).

```rust
pub enum Client { /* .. */ Detach }   // close the window, keep the session; capability "detach"
```

**Rules.**

1. **One client at a time.** The server accepts connections one after another on its socket. Each runs the handshake of this spec unchanged, with its own `Hello`s, its own frame sequence (`seq` starts at 1) and its own acknowledged grid. At most one negotiated connection is open.
2. **Attaching.** A connection is attached when its handshake succeeded. The editor sees a `Focus(true)` and the client's `Resize`, and nothing else: its buffers, modifications, undo history and open services are untouched. The server has no acknowledged grid for the new connection, so its first frame is full (`Frames` rule 2). It is painted at the size the session has (the last `Resize` of any client) and does not wait for the client's own `Resize`, which a window sends first thing; that `Resize` makes the next frame full at the client's size. A window is not shown a first frame it has to guess the size of: it applies the size the frame says (*Frames*).
3. **Take-over.** When a connection attaches while another is, the server sends the old one `Bye(Detached, "attached elsewhere")`, closes its socket, and drops what it had not yet read from it: a message of a connection that is not the attached one never reaches the editor. This happens only after the new connection's handshake succeeded. A refused connection (`Bye(Mismatch)`), or one that fails before its `Hello`, displaces no one. The old client may be stuck or not reading, so the `Bye` is given the same 2 s to drain as at the end of a session, then the socket is closed regardless; the take-over never waits on the old client for longer.
4. **Leaving without ending.** These detach, and the session goes on: `Detach` from the attached client (the server answers `Bye(Detached)` as its last message if the connection is still open, then closes it); the end of the client's output with no message (the window was killed, the pipe broke); a client `Bye` (it is the client's last message, as for end of input, and in a session server the end of a connection is not the end of the session). **`Close` is not one of them:** it keeps its meaning from `--ui-stdio`, a request to quit as `:qa` would. It is refused while a buffer is modified, a terminal runs or file changes are unconfirmed (the editor's `:qa` and its message), and the client stays attached (the server's `Request::Close`). The window's close button sends `Detach` in session mode, and `Close` is what a client without the capability sends if it wants the session to end.
5. **While detached.** The loop keeps running turns: completions, language servers and terminals carry on, and their output is applied. No frame is produced (`Session::frame` is not called) and nothing is sent. A `ClipboardRead` outstanding when its client leaves fails as if its reply had timed out, and its id is never reused (ids increase over the whole session); a reply to it from a later connection is ignored by the id rule.
6. **The end.** Only `:qa` (and the other editor quit paths) and `strop session stop` end a session, and the latter refuses (as `:qa` does) while a buffer is modified unless `--force`. `stop` and `list` do not use the bridge socket, which would take the session over: each session has a second socket, `NAME.ctl`, in the same directory, with a line protocol (`status`, `stop`, `stop --force`; one answer line: `pid=N started=SECONDS attached=0|1`, `ok`, `refused: REASON`). It is also the lock of the name: a second `serve` of a running name is refused. The attached client, if any, gets `Bye(Quit)` and a connection not yet accepted is closed. Losing a client never ends it.
7. **What `Bye(Detached)` says.** You are no longer attached and the session lives on: sent on take-over and as the answer to `Detach`. A client exits cleanly on it and shows the detail when it did not ask to leave ("attached elsewhere"). It never means that the session ended: that is `Quit`.
8. **Not promised.** If the server process dies or WSL shuts down, the session is gone; draft recovery offers the unsaved drafts at the next start. A socket whose server is gone (nobody answers on `NAME.ctl`) is removed when next used (`serve`, `attach`, `list`, `stop`) and reported, never silently reused. Neither is in the model: the session is gone and nothing follows.
9. **Where.** `$XDG_RUNTIME_DIR/strop/sessions/NAME.sock` (the bridge) and `NAME.ctl`, or `/tmp/strop-$UID/sessions/` without a runtime directory. The directories are created `0700` and refused when they are a link, owned by another user or open to others; the sockets are `0600`. A name is up to 64 letters, digits, `.`, `_` and `-`, not starting with a dot.
10. **The wire logs.** `strop session serve --bridge-log=FILE` writes one log per connection, `FILE.1`, `FILE.2`, ... . Each is the log of one connection and should be a behaviour of `Bridge.tla`, but neither it nor `Detach.tla` is validated against real logs yet: `validate_trace.py` does not know the `detach` capability or the `Detach` kind, and `Detach.tla`'s session variables are not in a connection's log. Follow-up of #405.

**The wire log** records `Detach` as `{"kind":"Detach"}`, like any message without fields.

**Invariants of the section.** `models/Detach.tla`, `Detach.cfg` (safety) and `Detach-live.cfg` (liveness under weak fairness of the server's threads), each held by a mutant that TLC must reject (`models/mutants/Detach-*.cfg`, `models/check.sh`).

| ID | Statement | Held by |
|---|---|---|
| `DETACH-1` | At most one accepted connection is open | `tla`: `AtMostOneAttached`, mutant `Detach-takeover-keeps-old` |
| `DETACH-2` | A connection the server closes was told why first (unless the client had vanished) | `tla`: `ByeBeforeClose`, mutant `Detach-takeover-no-bye` |
| `DETACH-3` | `Bye(Quit)` only when the session ended; `Bye(Detached)` only for a take-over or a `Detach` | `tla`: `ByeKindMatches`, mutant `Detach-takeover-wrong-kind` |
| `DETACH-4` | `Detach` is sent only when `detach` was agreed | `tla`: `DetachNeedsCapability`, mutant `Detach-unagreed` |
| `DETACH-5` | A refused connection displaces no one | `tla`: `RefusedNeverDisplaces`, mutant `Detach-refused-takes-over` |
| `DETACH-6` | A message of a connection that is not the attached one never reaches the editor | `tla`: `StaleInputNeverApplied`, mutant `Detach-stale-input` |
| `DETACH-7` | Attaching and detaching change nothing in the editor | `tla`: `EditorSurvives`, mutant `Detach-attach-resets-editor` |
| `DETACH-8` | A session ends by `:qa` or `session stop` only; losing the client is not one | `tla`: `SessionEndsOnlyOnRequest`, mutant `Detach-quits` |
| `DETACH-9` | `:qa` and `session stop` without `--force` never end a session with unsaved changes | `tla`: `NoSilentLoss`, mutant `Detach-stop-ignores-dirty` |
| `DETACH-10` | The first frame of every connection is full (`SESS-12`) | `tla`: `AttachFullFrame`, mutant `Detach-reattach-diff` |
| `DETACH-11` | No frame is produced while detached (`SESS-12`) | `tla`: `NoFrameWhileDetached`, mutant `Detach-frame-while-detached` |
| `DETACH-12` | While detached, completions are still applied (`SESS-12`) | `tla`: `CompletionsApplied` (`Detach-live.cfg`), mutant `Detach-parked-while-detached` |
| `DETACH-13` | An attached client is shown its first frame (`SESS-12`) | `tla`: `AttachShowsFrame` (`Detach-live.cfg`), mutant `Detach-reattach-no-repaint` |

The tests that hold these in code are `crates/strop/tests/session.rs` (the real binary, a hermetic `$HOME` and `$XDG_RUNTIME_DIR`): `detach_then_reattach_keeps_buffer_undo_and_registers` (`DETACH-4`, `-7`, `-10`), `a_vanished_window_detaches_and_the_session_goes_on` (`-8`), `a_running_terminal_keeps_running_while_detached` (`-12`), `a_second_attach_takes_over_and_a_refused_one_does_not` (`-1`, `-2`, `-3`, `-5`, `-6`), `close_is_refused_while_modified_and_qa_ends_the_session` (`-9`), `stop_refuses_with_unsaved_buffers_and_force_works` (`-9`), `a_stale_socket_is_detected_removed_and_reported`; and in `strop-server` the gate that keeps a displaced client's input out of the editor (`session_server::conn::tests`).

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `BRIDGE-1` | Every message survives encoding and decoding; a length over the bound is refused before allocation; a clean end and a truncated message are told apart | `test`: `strop-bridge/tests/protocol.rs::every_v1_message_is_framed_and_roundtrips`, `::a_payload_of_exactly_the_limit_is_accepted_and_one_more_byte_is_refused`, `::clean_eof_truncation_and_oversize_are_distinct` |
| `BRIDGE-2` | No message but `Hello` or `Bye` is sent or accepted before both `Hello`s; the server does nothing to the editor before it | `tla`: `Bridge.tla` `NoMessageBeforeHello`, mutant `Bridge-frame-before-hello`; `test`: `crates/strop/tests/ui_stdio.rs::incompatible_hello_precedes_the_file_read_and_all_editor_actions` |
| `BRIDGE-3` | Both sides compute the same protocol and the same capabilities, or both refuse; an unknown capability name is ignored; a protocol 1 `Hello` decodes and is refused | `lean`: `negotiate` is symmetric, planned #514; `tla`: `NegotiationAgrees` over every pair of ranges and capability subsets (`Bridge-handshake.cfg`), mutant `Bridge-negotiate-asymmetric`; `test`: `strop-bridge/tests/protocol.rs::negotiation_is_symmetric_and_picks_the_highest_common_protocol`, `::a_protocol_1_hello_decodes_and_an_unknown_capability_is_ignored`; an older fake peer: `ui_stdio.rs::a_protocol_1_client_is_refused_with_the_ranges`, `strop-gui/src/session/tests.rs::mismatch_names_versions_and_sends_bye` |
| `BRIDGE-4` | A side never sends a message or a field whose capability was not agreed | `tla`: `CapabilityRule`, mutant `Bridge-fact-unagreed`; `OpenRule` (`Bridge-open.cfg`), mutant `Bridge-open-unagreed`; `test`: `strop-bridge/tests/protocol.rs::a_fact_whose_capability_was_not_agreed_is_never_kept`, `crates/strop/tests/ui_stdio.rs::a_peer_that_agreed_no_capability_gets_no_facts`, `protocol.rs::open_is_agreed_only_when_both_sides_name_it`, `ui_stdio.rs::an_open_without_the_capability_ends_the_connection`, `protocol.rs::facts_with_a_single_field_are_not_empty` (a fact is never dropped as empty); mutants `Bridge-fact-unagreed` and `Bridge-negotiate-caps-union` |
| `BRIDGE-5` | At most one frame is unacknowledged | `lean`: planned #514; `tla`: `AtMostOneInFlight`, and trace validation rejects a server that sends a second frame (`models/trace-check.sh`, build feature `mutant-early-flight`) |
| `BRIDGE-6` | After the client applies frame `k`, its grid equals the grid the server painted for frame `k` | `lean`: over `Frames` and `Mirror`, planned #514; `test`: `strop-gui/src/session/tests.rs::fake_peer_receives_key_and_acks_for_full_diff_and_resize`, `ui_stdio.rs::clipboard_reply_pastes_and_the_recorded_session_replays` |
| `BRIDGE-7` | A frame is diffed against the acknowledged grid, never against a paint the client did not acknowledge | `test`: `protocol.rs::diff_is_based_on_the_acknowledged_grid_not_a_skipped_paint`; `tla`: `ClientGridMatches`, mutant `Bridge-diff-against-unacked`; the same invariant rejects `Bridge-resize-not-full` |
| `BRIDGE-8` | An acknowledgement of a frame never sent ends the session; an old one changes nothing | `lean`: planned #514; `tla`: `AckSound`, mutant `Bridge-unsent-ack-accepted`; mutant `Bridge-ack-ignored` loses liveness (`PaintShown`) |
| `BRIDGE-9` | A clipboard reply with a stale `id` is never used, and a missing reply fails only that read | `tla`: `StaleClipboardNeverUsed`, mutant `Bridge-stale-clipboard-id`; `test`: `ui_stdio.rs::clipboard_reply_pastes_and_the_recorded_session_replays` |
| `BRIDGE-10` | Each side sends at most one `Bye`, and nothing after it | `tla`: `OneByeEach`, mutant `Bridge-bye-twice`; `test`: `ui_stdio.rs::a_client_bye_mid_session_ends_it_with_one_quit` |
| `BRIDGE-11` | No code compares a `Bye` detail | `test`: `strop-bridge/tests/protocol.rs::the_editor_quit_detail_is_formatted_once_and_compared_nowhere` |
| `BRIDGE-12` | With both sides reading concurrently, every frame is eventually acknowledged and a `Close` eventually ends the session; with a client that does not, the model shows the deadlock | `tla`: `Bridge-live.cfg` (`AckedEventually`, `PaintShown`, `CloseEnds` under weak fairness) and `mutants/Bridge-client-does-not-read.cfg`, whose deadlock TLC must find |
| `BRIDGE-13` | A message that does not fit never ends the session: a copy is refused with a notice; a frame always fits | `test`: `ui_stdio.rs::oversized_yank_refuses_only_the_copy_and_preserves_the_whole_register`; the frame: `strop-bridge/tests/protocol.rs::a_cluster_with_many_marks_is_capped_not_refused`, `::a_frame_of_base_characters_fits_in_one_message` (the arithmetic), conformance scenario `frame-near-8-mib` |
| `BRIDGE-14` | Every cell under a wide glyph carries that glyph's background | `test`: conformance scenario `selection-over-wide-glyph`; `strop-server/src/frame_capture.rs::tests::a_covered_cell_takes_its_glyphs_colours`; the cursor's width, `strop-gui/src/grid.rs::tests::a_cursor_on_a_wide_glyph_covers_both_cells` |
| `BRIDGE-15` | The wire log holds no content, and every log of the integration and conformance runs is a behaviour of the model | `test`: `strop-bridge/tests/protocol.rs::the_wire_log_holds_kinds_sequence_numbers_and_ids_and_no_content`; `models/trace-check.sh` validates the logs of `crates/strop/tests/ui_stdio.rs` (the conformance suite's, #486, and the packaged binary's, #520, are planned) |
| `BRIDGE-17` | A chunked transfer publishes only when complete, and the text is the chunks joined, byte for byte; a cancelled, superseded, over-limit or interrupted one publishes nothing | `tla`: `models/Clipboard.tla` `PublishedOnlyWhole`, mutants `Clipboard-publish-partial`, `Clipboard-begin-keeps-partial`, `Clipboard-chunk-after-refusal`; `test`: `strop-bridge/src/clipboard.rs::tests`, `strop-bridge/tests/protocol.rs::a_32_mib_text_crosses_in_chunks_and_reassembles_exactly`, `crates/strop/tests/ui_stdio.rs::an_interrupted_reply_publishes_nothing_and_the_editor_goes_on` |
| `BRIDGE-18` | A total over `MAX_TOTAL` is refused with a message on both sides, and a peer without `clipboard_chunks` sees today's refusal and no chunk message | `tla`: `Clipboard.tla` `LimitHeld`, mutants `Clipboard-over-total`, `Clipboard-chunk-after-refusal`; `test`: `ui_stdio.rs::a_copy_over_the_limit_is_refused_with_a_notice`, `::a_peer_without_chunks_sees_the_old_refusal_and_no_chunk` |
| `BRIDGE-19` | Painting and input go on during a transfer | `test`: `ui_stdio.rs::frames_and_input_go_on_while_a_reply_is_stalled`, `::a_chunked_copy_interleaves_with_frames` |
| `BRIDGE-16` | Input keeps every field across the wire | `test`: `crates/strop/src/ui_stdio/input.rs::input_preserves_variant_and_every_field` |
| `BRIDGE-20` | Colour and style codes round-trip without coupling to painter flags; the window decodes through `strop_bridge::cell` | `test`: `strop-bridge/src/cell.rs::tests`, `strop-server/src/frame_capture.rs::tests`, `strop-gui/src/paint.rs::tests`, `.github/scripts/test_mock_compare.py`; `gate`: `.github/scripts/gui-lints.py` rejects raw modifier masks |
| `BRIDGE-21` | The window starts in the default theme and honours the four theme colours with a cursor contrast floor of 3:1 | `test`: `crates/strop/tests/gui_palette.rs::gui_fallback_matches_the_core_default`, `ui_stdio.rs::facts_arrive_with_the_frame_for_each_agreed_capability`, `strop-gui/src/grid.rs::tests::the_palette_follows_the_theme_fact_and_falls_back_without_it`, `strop-gui/src/palette.rs::tests` |

## Errors

| Failure | What happens |
|---|---|
| The ranges don't overlap | `Bye(Mismatch)` from each side; the server exits 1 without opening anything |
| A message over 8 MiB, truncated, or not decodable | the receiver ends the session: `Bye(Failed)` "bridge message exceeds 8 MiB" or the decode error |
| A frame out of sequence or failing a check | the client sends `Bye(Failed)` and shows the detail (`strop-gui/src/main.rs`, `receive`) |
| `Resize` out of bounds, `FrameAck { seq: 0 }`, an unknown acknowledgement, a second `Hello` | the server ends the session with `Bye(Failed)` (`ui_stdio/transport.rs:79-112`, `strop-bridge/src/frames.rs:27-40`) |
| A `Bye` from the client mid-session | its last message: the server shuts the session down as for end of input |
| No clipboard reply in 2 s (or no next chunk in 2 s) | that paste fails with "clipboard read timed out"; the editor sends `ClipboardReadCancel` if chunks were agreed |
| A chunk that is empty, over 1 MiB or past `total`; a `total` of 0 or over 64 MiB | that transfer is cancelled and refused with a message; the session goes on |
| The output does not drain in 2 s at the end | the server exits with "bridge output did not drain" |

Every failure path still runs `Session::shutdown`, so an accepted save is finished.

**A frame that does not fit.** When a frame is over 8 MiB the server keeps the first 16 scalar values of each cell symbol, then, if it is still over, the base character alone (`Frame::cap_symbols`); the second always fits. The cap is on the wire only: the terminal and the tape's observation keep the whole symbol, so a marked-up cluster looks shorter in a window than in a terminal.

## Migration

| Today | Where | Becomes | Issue |
|---|---|---|---|
| `mismatch(peer)` is an equality check; `Hello { protocol }` | `strop-bridge/src/lib.rs:8,12-14,36-39,99-101` | `Hello` with a range and capabilities; `negotiate` (done) | #523, #444 |
| The window always says to update the WSL side | `strop-gui/src/session.rs:128` | the detail names the older side (done) | #523 |
| `Bye { reason }`, compared with `"editor quit"` | `ui_stdio/mod.rs:96-100`; `strop-gui/src/session.rs:105` | `Bye { kind, detail }` (done) | #523 |
| `text_input` derived from `InputOwner` and `Mode`; `Focus.pane` is an index | `ui_stdio/mod.rs:119-122,135-139` | copied from the view (done: `text_input` and the pane id come from `frame_facts`) | #533, #502 |
| No title, theme or mouse capture on the wire; the window's palette is compiled in | `strop-gui/src/palette.rs` (the fallback only) | `Facts` (done: the window uses all three) | #533 (#443, #450) |
| A continuation cell is a blank with the glyph's colours (bridge path only) | `frame_capture.rs` | the empty symbol (a tape version bump) | #523 |
| The receiver's frame checks live in the window | `strop-gui/src/grid.rs:34-70` | `strop_bridge::frames::Mirror` | #514 |
| The clipboard read is a trait object beside the event queue | `ui_stdio/clipboard.rs`; `ui_stdio/mod.rs:25-26` | `Job::Clipboard` and `HostOutputs` ([session.md](session.md)) | #499 |
| The bridge server has its own loop | `ui_stdio/mod.rs:24-100` | `serve` over `Session` | #479 |
| No wire log, no model | | the log above; `models/Bridge.tla`, `models/validate_trace.py` | #515 (done for the server side) |

Order: the model with ranges, capabilities and the typed end (#515), then #523, then #533. #405 part (a) adds detach to this spec and to the model (`models/Detach.tla`) before the session server is built.

## Out of scope

More than one client at a time. Detach and reattach across a server crash, a reboot or a stale socket (*Detach and reattach*, rule 8). A transport other than a pipe; `ssh://` runs the same protocol over the SSH channel (#421). Any message that describes the editor's state instead of its picture.
