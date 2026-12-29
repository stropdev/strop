# The session

## Purpose

A **session** is one running editor, and it is the only thing a presentation holds. A presentation sends it requests, asks it to run a turn, does what the turn's host outputs say, and asks it for a frame. For `strop FILE`, the terminal calls the session in process; for `strop session attach` in a terminal, `BridgeTuiDriver` connects the exact same terminal input decoder and presenter to the session over `strop-bridge` (#1100); `--ui-stdio` puts the same calls on a pipe; headless scripts, replay and the benchmark are drivers over the same type. There is one loop, not four.

## Code

| Layer | Target | Today |
|---|---|---|
| engine | `strop-engine`: `Engine`, `Request`, `Notice`, `HostOutputs`, `View` | `AppEvent` (`editor/events.rs:37-75`); `HostOutputs` (`editor/frontend.rs`; clipboard reads and the deadline still separate); 69 `Editor` methods read during paint |
| view | `strop-view`: `paint(&View, &mut Cells) -> Painted` | `crates/strop/src/render/`, called through `frame_capture::draw` (`render/frame_capture.rs:86`) |
| server | `strop-server`: `Startup`, `Session`, `RequestSender`, `serve`, the drivers for headless, replay and bench | `startup.rs` prepares the editor and installs the ports; the terminal, `serve`, headless and the benchmark drive `Session` (#479). **today:** `draw` paints into a surface the caller owns and the tape's frame step is still `frame_capture` (#480); `Action`, `recorded_action` and `apply_recorded` are still in the engine |
| presentation | the terminal program (`strop-editor`): depends on `strop-server` and `strop-bridge` only | `strop-editor` owns the CLI, terminal input and physical presenter, including the benchmark's sink |

## Interface

```rust
// strop-engine: what a presentation may send. Public and serialisable.
pub enum Request {
    Input(Input),                        // a key, text, a paste, the mouse (strop_core::frontend_input)
    Resize { columns: u16, rows: u16 },
    Focus(bool),
    ClipboardReply { id: u64, result: Result<String, ClipboardError> },
    Notice(Notice),
    Quit,                                // the window was closed
}
pub enum Notice { ClipboardCopyTooLarge, ClipboardUnavailable }   // closed; never free text

// strop-engine: everything the engine asks of its host after one step (#526)
pub struct HostOutputs {
    pub set_clipboard: Option<String>,   // once
    pub read_clipboard: Option<u64>,     // once: answer with Request::ClipboardReply { id, .. }
    pub repaint: bool,                   // once: paint every cell
    pub cursor_style: CursorStyle,       // state
    pub mouse_capture: bool,             // state
    pub quit: bool,                      // state
    pub deadline: Option<Tick>,          // state: wake no later than this
}

// strop-engine: the frame step. Writes only the view state and the ticket table (state.md)
impl Engine {
    pub fn view(&mut self, geometry: Geometry, tick: Tick, calls: &mut dyn Calls) -> (View, Vec<Effect>);
}
// strop-view
pub fn paint(view: &View, cells: &mut Cells) -> Painted;           // Painted { cursor: Option<(u16, u16)> }

// strop-server
pub struct Startup { /* files to open, the current directory, HOME, the state directory,
                        the configuration, the grid size, what the tape does */ }
pub struct Ports { /* fs, git, lsp, search, terminal: scheduler.md and fs.md */ }

impl Session {
    pub fn start(startup: Startup, ports: Ports) -> io::Result<Session>;
    pub fn requests(&self) -> RequestSender;                       // Clone + Send; sends Request and nothing else
    pub fn turn(&mut self, now: Instant) -> io::Result<Turn>;      // applies at most one event
    pub fn frame(&mut self, now: Instant) -> io::Result<Option<Frame<'_>>>;   // None: no frame is due
    pub fn next_wake(&self, now: Instant) -> Option<Duration>;     // None: sleep until an event arrives
    pub fn shutdown(self) -> io::Result<()>;
}
pub struct Turn { pub step: Step, pub host: HostOutputs }

// strop-server::host (D-058)
pub trait Frontend {
    fn set_clipboard(&mut self, text: String) -> io::Result<()>;
    fn repaint_all(&mut self);
    fn cursor_style(&mut self, style: CursorStyle) -> io::Result<()>;
    fn mouse_capture(&mut self, on: bool) -> io::Result<()>;
}
pub fn apply(outputs: HostOutputs, frontend: &mut impl Frontend) -> io::Result<bool>;

pub enum Step { Applied, Idle, Finished, InputClosed }
pub struct Frame<'a> {
    pub size: (u16, u16),
    pub rows: &'a [Vec<Run>],            // the whole grid; Run is strop_bridge::Run (tape.md)
    pub cursor: Option<(u16, u16)>,
    pub facts: &'a Facts,                // title, theme, mouse capture: strop_bridge::Facts (bridge.md)
    pub full: bool,                      // do not diff against what was shown before
}

pub fn serve(session: Session, transport: Transport) -> io::Result<()>;      // the bridge server (bridge.md)
```

`Completion` is defined in `strop-engine` ([scheduler.md](scheduler.md)) and `strop-server` does not export it. A presentation can't name `strop-engine`, so it can't make one.

## Rules

**One thread.** The thread that calls `start` is the only one that calls `turn`, `frame` and `shutdown`, and the only one that touches the engine. `Session` is not `Send`. Other threads (a terminal reader, a pipe reader, the workers) hold a `RequestSender` or deliver completions through the scheduler; both wake the session's thread.

**Startup (#1033).** The CLI passes the operand, read-only and stdin flags, terminal capture and theme override to `strop-server` as `Startup`. The server opens the initial buffer, loads configuration, installs host services and prepares deferred opens. A file refusal takes precedence over a configuration warning (`cli_locations.rs::startup_open_refusal_takes_priority_over_a_config_warning`). Only live drivers load recent files and restore a session, the latter only without an operand or stdin. Headless reads stdin whole; the terminal streams it. A bridge negotiates or binds before startup. **today:** `startup.rs` exposes driver-specific entry points instead of `Session::start`: `serve`, `serve_session`, `run_script` and `Startup::terminal`. The latter seeds the tape and records `Start` before raw mode; `TerminalStartup::connect` connects the live session and request sender only after the terminal is set up.

**Startup values (#500).** After changing to a directory operand, the server supplies the working directory to `Editor::new_in` and installs `HostEnv` (`HOME`, `PATH`, `XDG_DATA_HOME`). The reducer still asks `env.home` and `env.path` through the tape. The destination picker uses the supplied home only after `remote.destinations` is admitted. Folder edits and document saves share the same home and data home for Trash protection. These worker inputs add no tape call or seed field. Replay takes the directory from the seed and the answers and completions from the tape; unconfigured fixtures have no home or search path. A headless `buffer` directive retains the worker roots but, as before, starts with absent command answers for home and path.

**Watcher startup (D-073).** The recorded `Start` chooses whether to watch the local root: live drivers say yes, headless says no. The live session may connect the lane after `Start`. Connecting only attaches the lane and wakes it once for already queued records; it never starts a service. Replay needs no lane.

**A turn.** `turn` takes one event (a request before any completion, [scheduler.md](scheduler.md)), records it on the tape, applies it, launches its effects, and returns the host outputs of that step. The presentation performs the one-shot outputs before it calls `turn` again, so a clipboard write is ordered before the next key. `Finished` means the turn's budget (32 events or 2 ms) is used and a frame should be painted; `Idle` means nothing was queued; `InputClosed` means every `RequestSender` is gone.

**Modified keys (D-057).** The session passes the full event to its owner. In the editor, Super, Hyper or Meta makes the entire key unbound, including repeats, Alt prefixes, picker chords and Ctrl-C interrupts. A terminal pane in input mode receives the original event before this rule; its encoder decides what it can transmit.

**The loop every driver runs.**

1. `turn` until it does not return `Applied`.
2. `frame`; if it returns a frame, show it.
3. If the last step was `Idle`, sleep for `next_wake`, or until woken.
4. Stop when `host.quit` is set or the step is `InputClosed`; then `shutdown`.

**A frame.** `frame` returns `None` unless something changed or a deadline passed. Otherwise it records the tape's `Frame` action, asks the engine for the `View` at the current grid size (this is where work for what is visible is admitted; its effects are launched like a step's), paints it into cells, checks the cells against the tape, and returns them ([tape.md](tape.md)). The grid size is the last `Resize` request, or the startup size. No presentation code runs between the tape record and the check.

**The view.** `Engine::view` returns an immutable value with everything painting needs and nothing else: the panes with stable identifiers and their rows, the tab line and [bottom row](bottom-row.md), overlays and cards, the cursor, the theme, the title (the focused document's name and whether it is unsaved), whether the focus takes text (`text_input`), and the focused pane, document and revision. `strop_view::paint(&View, &mut Cells) -> Painted { cursor }` is a pure function. **today:** the bridge server derives `text_input` from `InputOwner` and `Mode` and uses the pane's index in a `Vec` as its identifier (`ui_stdio/mod.rs:119-122,135-139`); the cursor leaves the renderer through a thread-local (`render/frame_capture.rs:10-21`).

**Host outputs (D-058).** One value per step. A presentation reads no other state of the editor. `Session` produces the outputs; `strop_server::host::apply` alone unpacks it for the terminal, both bridge loops, headless and the benchmark. It calls the `Frontend` in order: mouse capture, a clipboard write if present, a full repaint if requested, cursor style. It returns the quit flag after dispatch, or the first I/O error without running later callbacks. Shutdown settles work without a frontend.

One-shots belong to the step that caused them. Copy before the next input; a detached bridge drops the copy. Repaints coalesce until paint. State is delivered every step: the terminal changes mouse reporting only on transitions and sends cursor style inside the frame; the bridge carries both on the grid. Offscreen drivers honour repaint and quit but have no system clipboard, mouse or hardware cursor. `deadline` is the only source of the idle timeout. **today:** the session computes `next_wake` separately and clipboard reads still use the installed port.

**The clipboard.** A copy is `set_clipboard`. A paste from the system clipboard is a `Job::Clipboard` whose port sets `read_clipboard` with a fresh `id`; the presentation answers with `ClipboardReply`, which the session hands to that port and not to the reducer. An answer with another `id`, or none within 2 s, ends the job as failed. One read is outstanding at a time.

**The request channel.** Bounded: at most 1,024 queued requests and 8 MiB of queued paste text (`events/channel.rs:56,62`). `Resize` and `Focus` keep only the latest. A request that does not fit is refused, the sender is told, and the editor shows that input was refused. A reader thread may instead block until there is room. A paste counts against the bound whatever sent it.

**Shutdown.** `shutdown` records the end once, lets every accepted write finish, cancels the rest, waits for the ticket table to empty (30 s at most), closes the tape, and returns the first failure: a write that failed, the timeout, or a tape error. A presentation calls it also when its own transport failed, so that an accepted save is not lost with the pipe.

**Lifetime.** A session ends when the editor quits (`:qa`, the last pane closed). What the end of input means is the driver's choice, not the engine's:

| Driver | Input ends | Editor quits |
|---|---|---|
| terminal, `--ui-stdio`, headless | `shutdown` | `shutdown` |
| session server (#405) | **detach**: keep the session, wait for the next client | `shutdown`; the client is told `Bye(Quit)` |

While detached, the loop keeps running turns, so completions, language servers and terminals carry on; `frame` is not called. A client that attaches gets a full frame at its size, and the editor sees a `Resize` and a `Focus(true)`. One client at a time: a new one replaces the old, which is told `Bye(Detached)` (the protocol is [bridge.md](bridge.md), *Detach and reattach*). The session server is `strop_server::serve_session` (`ui_stdio/session_server`): it holds a `RequestSender` itself, so `turn` never reports `InputClosed`, and a client's end is an event of its connection, not of the session. `Session::idle_detached` is the idle step without a frame deadline. The engine's `Request::Close` is `:qa` as a request (refused with a message while a buffer is modified); `Request::Quit` is the unconditional one.

**Control socket (D-049, D-052).** When `stop` or `stop --force` ends the session, the server waits for the reply to be written and flushed before exit, up to 250 ms. A failed write also releases the wait.

**Project snapshots (D-054).** Every saved file retains the last cursor line, byte column and viewport top, not just the current file. Restore clamps each to the reopened text. Persisted revision history retains each step's optional wall-clock commit second (`at: Option<u64>`, `#[serde(default)]`), so older session files without timestamps load with `at: None`. `undo_hash` hashes the buffer text only and does not cover `at`. The existing `BufferState` fields suffice; the project format stays at 1.

**Drivers.** Headless turns script directives into requests and implements `settle` as "run turns until `Engine::pending()` is false". Replay starts a session whose scheduler has no ports and feeds it the recorded actions. The benchmark drives turns without a tape. None of them has its own event channel or its own shutdown order.

**Dependencies.** The only workspace dependencies allowed for production and build code in `strop-editor` are `strop-server` and `strop-bridge`. Tests may drive the engine directly.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `SESS-1` | One function runs a turn for every driver: outside `strop-server` nothing calls `connect_events`, `recorded_action`, `handle_app_event`, `take_frontend_effects`, `async_pending` or `begin_shutdown`, and nothing builds an event channel | `gate`: `.github/scripts/session-gate.py` (production code and tools; tests drive the reducer directly) |
| `SESS-2` | A presentation can send a `Request` and nothing else | `type`: `RequestSender::send(Request)`, planned #498; `gate`: the dependency rule below |
| `SESS-3` | A presentation crate depends on no workspace crate but `strop-server` and `strop-bridge` | `gate`: `.github/scripts/gate-levels.py`, `presentation` and `edge_deps` in the root `Cargo.toml` |
| `SESS-4` | The same scenario gives the same frames and the same final state through the terminal, the pipe and headless | `test`: the conformance suite, `crates/strop/tests/conformance` (headless oracle and `--ui-stdio`) and `crates/strop/tests/terminal_editor/conformance.rs` (the terminal), 21 scenarios in `tests/conformance/scenarios/`; listed gaps carry their issue |
| `SESS-5` | Every event is recorded on the tape before it is applied, whatever sent it | `test`: `crates/strop/tests/tracing.rs::full_trace_roundtrips_literal_keys_and_closes_cleanly`; `ui_stdio.rs::clipboard_reply_pastes_and_the_recorded_session_replays` |
| `SESS-6` | No presentation reads the editor: each step's host outputs are returned by that step | `gate`: no call of `cursor_style()`, `mouse_capture()`, `take_frontend_effects()` or `should_quit()` outside the engine, planned #526 |
| `SESS-7` | The session sleeps until `next_wake` and still paints an animation on time | `test`: `editor/frontend/tests.rs::animation_paints_at_sixteen_ms_and_once_after_expiry`; the terminal loop with injected instants, planned #526 |
| `SESS-8` | The request channel is bounded, never drops an accepted request, and reports a refusal | `test`: `editor/events/tests.rs::sustained_output_flood_stays_bounded_and_input_is_never_lost`, `::a_full_semantic_lane_refuses_visibly_and_recovers_after_drain`, `::resize_and_focus_are_latest_wins`, `::paste_bytes_are_bounded_but_a_lone_oversize_paste_is_never_stranded` |
| `SESS-9` | `shutdown` lets accepted writes finish, also after a transport failure | `test`: `editor/events/tests.rs::shutdown_settles_owned_work_without_waiting_for_service_liveness`; the pipe closed during a save, planned #479 |
| `SESS-10` | Painting changes nothing: `strop-view` takes `&View` and has no `&mut Editor`, no thread-local and no tape | `type`: the signature of `paint`, planned #502; `gate`: `strop-view` on the clean list of #521 |
| `SESS-11` | A notice from a presentation is one of a closed list; it can't put its own text on the message line | `type`: `Notice`, planned #498 |
| `SESS-12` | A detached session applies completions and produces no frame; attaching produces one full frame | `tla`: `models/Detach.tla` (`DETACH-10` to `DETACH-13` in [bridge.md](bridge.md)); `test`: `crates/strop/tests/session.rs::detach_then_reattach_keeps_buffer_undo_and_registers`, `::a_running_terminal_keeps_running_while_detached` |
| `SESS-13` | Super, Hyper and Meta never lower to editor keys or a partial chord; terminal input retains every bit | `test`: `editor/input/frontend.rs::tests`, `editor/terminal/tests.rs`, `terminal_editor/journeys.rs`, conformance `system-chords` |
| `SESS-14` | One exhaustive dispatch of `HostOutputs` for every frontend, including a quitting step | `type`: `strop-server/src/host.rs::apply` (no rest pattern); `test`: `host::tests`, `terminal/tests.rs`, `terminal/present.rs` |
| `SESS-15` | Worker roots come from startup, not the process environment of the engine; replacing the initial buffer preserves them without changing command answers | `test`: `editor/filesystem/tests/mod.rs::a_folder_delete_without_a_supplied_home_is_refused`, `strop-server/src/headless.rs::buffer_preserves_worker_roots_but_not_command_home`, `crates/strop/tests/tracing.rs::remote_destinations_replay_without_a_home_call` |

## Errors

| Failure | Becomes |
|---|---|
| A request does not fit in the channel | `send` returns the refusal; the editor's status shows it (`editor/events.rs:266-283`) |
| The tape can't be written, or a replay diverges | `io::Error` from `turn` or `frame`; the driver stops and calls `shutdown` |
| A resize to zero cells or more than 131,072 | refused by the bridge reader before it becomes a request (`ui_stdio/transport.rs:89`); the session refuses more than 1,000,000 (`editor/trace/drive.rs:109`) |
| A clipboard read gets no answer in 2 s | that job's `Outcome::Failed` with `FailureKind::Wait` (`ui_stdio/clipboard.rs:90-98,119`) |
| Jobs do not settle, or a write failed | `io::Error` from `shutdown` ([scheduler.md](scheduler.md)) |

## Migration

| Today | Where | Becomes | Issue |
|---|---|---|---|
| `AppEvent`, one public type for requests and completions, with `Paste` beside `Input(Paste)` and `EditorKey` beside `Input` | `editor/events.rs:37-75` | `Request` and `Completion`; the duplicates go | #498 |
| `FrontendNotice(String)` | `editor/events.rs:52`; sent at `ui_stdio/mod.rs:104-109` | `Request::Notice` | #498 |
| A reader thread holds an `EventSender` that accepts any `AppEvent` | `terminal/reader.rs:20,66`; `ui_stdio/transport.rs:50` | `RequestSender` | #498 |
| `FrontendEffect` plus polled `cursor_style`, `mouse_capture`, `should_quit` | done: `editor/frontend.rs`, `strop-server/src/host.rs` | `HostOutputs` and `host::apply` | #526, #1033 |
| The renderer reads `Editor` | `crates/strop/src/render/` | `paint(&View, ..)` | #478, #502 |
| The clipboard read is a trait object the presentation installs; its reply bypasses the event queue | `ui_stdio/mod.rs:25-26`, `ui_stdio/clipboard.rs` | `Job::Clipboard`, `read_clipboard`, `Request::ClipboardReply` | #499 |
| Input closing makes the editor quit | done: `Step::InputClosed`; the driver decides | the session server detaches (#405) | #479, #405 |

Order: #498 and #526 first (the session's input and output types), then #478, #479, #480, and the first half of #502.

## Control socket (`strop ctl`, #1179)

Interactive terminal runs and `strop session serve` bind an authenticated `0600` UNIX domain socket inside a `0700` user-owned directory (`$XDG_RUNTIME_DIR/strop/ctl/<id>.sock`, or `/tmp/strop-$UID/ctl/<id>.sock`), export `STROP_SOCKET` into `:!cmd` child processes via `ProcessSpec::env`, and drain control requests (`open [--split|--vsplit|--tab] <file[:line[:col]]>`, `collect [--title NAME]`, `reload`, `status`) on the main session loop thread. When `STROP_SOCKET` is unset, `strop ctl` cleans up dead stale sockets and selects the live instance whose workspace root is the deepest ancestor of the caller's working directory.

## Out of scope

More than one client at a time. A session that survives its process. The wire (`bridge.md`). What the view contains row by row (#502). An interface for other programs to edit through (#384, closed).
