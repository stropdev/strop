# The tape

## Purpose

The **tape** is the ordered record of everything that entered the reducer from outside, with a check after each step of what the reducer did with it. A user makes one with `strop --log=FILE --log-content` and attaches it to a bug report; `strop replay FILE` runs the same handlers over it with nothing outside the process. It is a debugging artifact for the version that recorded it (decision F7). It is not a file format that strop keeps reading.

## Code

| Layer | Target | Today |
|---|---|---|
| trace | `strop-trace`: `Tape`, `Node`, `Tick` (`replay.rs`); the log writer, its limits and `export`; `SCHEMA_VERSION` (`event.rs:11`) | the same |
| engine | the types a tape contains: `Request`, `Completion`, `Effect`, `Call`; the `Seed`; the observation | `AppEvent`; `editor/trace/seed.rs`, `editor/trace/drive.rs`; the tape itself is `Editor.tape` |
| server | `Session` owns the tape: it records each action and gates launches and calls ([scheduler.md](scheduler.md)); `Action` and the replay driver live here | `recorded_action` and `apply_recorded` in the engine (`editor/trace/drive.rs`); viewport preparation is recorded before painting (`crates/strop-server/src/frame_capture.rs`) |

## Interface

```rust
// strop-trace::replay, unchanged
pub enum Node {
    Seed { value },                               // the startup state a replay is rebuilt from
    Action { tick: Tick, value },                 // one step, recorded before it runs
    Request { operation, arguments },             // a launched effect
    Call { operation, arguments, result },        // a synchronous call and its answer
    Check { value },                              // an observation both runs must reproduce exactly
    End,                                          // the recording was ended on purpose
}
pub struct Tick { pub monotonic_ms: u64, pub unix_seconds: i64 }

// strop-engine (`editor/trace/drive.rs`)
pub enum Action {
    Start { open: Option<StartupOpen>, watch: bool }, // start the services; open what was named on the command line
    Event(Event),                                 // a Request or a Completion
    Viewport { columns: u16, rows: u16 },         // viewport geometry for view preparation (no painted cells)
    Finish,                                       // shutdown has begun
}

// the two versions
pub const SCHEMA_VERSION: u32 = 3;                // the shape of a log row; strop-trace
const SEMANTIC_VERSION: u32 = 80;                 // what the recorded steps mean; stored in the seed
```

## Rules

**What is recorded, in order.**

1. One `Seed`, taken after startup has opened its files, loaded the configuration and restored the session, and before any service starts: every document with its identifier, text, revision, undo history and disk baseline and last view; panes with their remembered buffer views, tabs and the current directory; the configuration; the semantic version.
2. For each step: the `Action` with its tick, written before the step runs; then every `Request` and `Call` the step makes, in the order it makes them; then one `Check`.
3. `End`.

Version 56 records `grammar.resume` with its ticket number and a null key, not the queued input. Replay opens the same slot without posting a wake; `ResumeInput` remains a coalescible hint.

Version 57 records `watch` on `Start`. When true, `notify.start` records the ticket and local root, both at startup and on replacement after `:cd`. Replay issues the same requests and reads readiness, failures and hints from `notify.drain` without starting a watcher. Headless records `watch: false` and issues no watch request.

An event is recorded as it arrives, before the reducer decides whether it is stale, so a rejected result is replayed as a rejected result.

**Ordered headless shutdown.** The completion worker posts its stop before it finishes releasing snapshots. After `Finish`, the session holds `CompletionWake` until it has applied the analysis worker's `Stopped` (if owed) and the retiring native completion worker has finished. Until then it polls under the shutdown deadline without generating a retirement wake. Delivery records the actual `completion.drain` and `completion.retired` answers; replay uses those answers without a worker.

**What a check holds.** After every `Start`, `Event`, `Viewport` and `Finish`: for each document its identifier and a constant-size witness (revision, content digest, the undo tree's size and position); panes, tabs, the active pane and the recently used list; the mode, the theme id, the quit flag and the message; the headless logical state; the hover card, the hunks and the picker's rows (`editor/trace/drive.rs`).

**No painted cells in the tape (#1173).** Painted cell grids (`Vec<Vec<strop_bridge::Run>>`) are never recorded in `Node::Check` and `strop replay` does not invoke `strop-view` or paint a terminal. Visual regressions are verified by `crates/strop-view/src/golden/*.golden`, `crates/strop/tests/conformance/scenarios/*.strop` (via `strop headless --frames=PATH`), and `crates/strop/tests/themes.rs`; changing palette colours or chrome cells does not invalidate recorded tapes or require bumping `SEMANTIC_VERSION`.

**Time.** A step reads time only from its action's tick. The live session samples the clock once per action; replay uses the recorded tick. Nothing else in the engine reads a clock ([scheduler.md](scheduler.md), `SCHED-9`).

**The corpus.** `crates/strop/tests/tapes/` holds 21 golden tapes: each is a headless script (`NAME.script`), the tape it recorded (`NAME.jsonl`, at most 200 KB) and what `strop replay` prints for it (`NAME.out`). They cover edits and undo, Visual mode, search and replace, registers, marks and macros, text objects, windows and tabs, ex commands, paste, resize, wide and combining glyphs, and the mouse. Only tapes of the current semantic version are kept: raising the version records all of them again with `STROP_BLESS_TAPES=1 cargo test -p strop-editor --test tapes`, and the diff of the `.out` files is what reviewers read.

**The version rule.** A replay accepts a tape whose semantic version equals its own, and refuses any other with a message that says which version it wants and to record again. There is no migration. The semantic version is raised in the same pull request as any of:

- a change to the serialised form of `Action`, `Request`, `Completion`, `Effect`, `Job`, `Call`, their payloads, the seed or the observation;
- a change to the reducer that alters a recorded request, call or check for some input (a key means something else; a command launches different work).

Raising it regenerates the golden tapes in the same pull request. The types in the first item are declared as persisted shapes, so a change to their serialised form without a recorded disposition fails the gate.

**What replay guarantees.** For a complete tape of the current version, recorded with content:

- every request and every call the replayed reducer makes equals the recorded one, in order, and every semantic check is equal;
- the first difference stops the replay with an error that names it; a difference is never a warning, and the replay never asks the host instead;
- nothing outside the process is touched: no file, process, network, clock or environment;
- completions are applied in the order they were recorded, which is the order they were delivered, not the order the workers finished in.

**What replay does not guarantee.**

- That another version can read the tape.
- That running the same keys again gives the same result. `strop replay --script` extracts the keys as a headless script, and running it does the work again: a language server or the file system may answer differently.
- Timing. Ticks are replayed; how long anything took is not reproduced.
- State that no check covers. A worker's private cache, for example, is not compared.
- Anything about content that was not recorded.

**What is left out.** `--log` alone records kinds, keys, commands, paths and messages, and no file text; it can be turned into a script and can't be replayed. `--log-content` adds file text, pastes and language-server replies, and can be replayed. `strop export` keeps only the kind and order of events.

**Limits.** A recording stops at 512 MiB or 100,000 events, and one event is at most 256 KiB (`strop-trace/src/event.rs:19-21`). The editor keeps running, the log is marked incomplete, and replay refuses it. strop never overwrites an existing log.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `TAPE-1` | A complete content tape of the current version replays with every check equal and ends in the recorded state | `test`: `crates/strop/tests/tracing.rs::full_trace_roundtrips_literal_keys_and_closes_cleanly`, `::deferred_grammar_keeps_typeahead_repeat_and_macro_order_in_full_replay`, `::settle_waits_for_the_last_macro_key_and_replays_its_launches`; `editor/trace/tests.rs::recorded_frames_replay_the_same_cell_observation` |
| `TAPE-2` | Replay touches nothing outside the process | `test`: `tracing.rs::completion_payloads_obey_privacy_and_full_replay_needs_no_provider`, `::asynchronous_completion_macros_keep_vim_order_in_native_free_replay`; `editor/notify/tests/start.rs::live_start_before_lane_attachment_and_cd_replay_without_a_watcher`; a scheduler whose ports panic, planned #499 |
| `TAPE-3` | A replay whose reducer does something else fails at the first differing node | `test`: `tracing.rs::full_recording_grows_linearly_replays_and_still_catches_a_changed_key`; `editor/trace/tests.rs::changing_recorded_request_identity_fails_before_native_launch`; `tapes.rs::golden_tapes_replay_to_the_recorded_state_twice`, `::a_changed_recording_fails_the_replay` over the 21 golden tapes in `crates/strop/tests/tapes/` |
| `TAPE-4` | A tape of another semantic version, or without one, is refused with a message that says to record again | `test`: `editor/trace/seed.rs::a_seed_without_a_semantics_version_is_refused`; `tapes.rs::a_tape_of_another_semantic_version_is_refused` (a lower, a higher and a zero version) |
| `TAPE-5` | A change in what is recorded without a version bump fails CI | `test`: `tapes.rs::golden_tapes_are_of_the_current_semantic_version`; a reducer change that moves a recorded step fails `golden_tapes_replay_to_the_recorded_state_twice` until the version is raised and the goldens are recorded again |
| `TAPE-6` | Changing a palette colour or `strop-view` chrome cell leaves every golden tape valid without bumping `SEMANTIC_VERSION` | `test`: `tapes.rs::view_only_change_preserves_tape_replay`; `frame_capture.rs::tests::the_observation_of_a_fixed_grid_is_pinned_byte_for_byte` (for the bridge/headless cell encoder) |
| `TAPE-7` | A recording grows linearly with the session: each check has constant size per document | `test`: `tracing.rs::full_recording_grows_linearly_replays_and_still_catches_a_changed_key` |
| `TAPE-8` | A rejected or stale result replays as rejected, and a duplicate is applied once | `test`: `editor/trace/tests.rs::stale_picker_terminal_cannot_end_recorded_new_query`, `::duplicate_pipe_completion_is_applied_once_and_replay_undo_restores_original`, `::replay_preserves_rejected_filesystem_notification_status` |
| `TAPE-9` | A truncated or incomplete tape is refused | `test`: `strop-trace/src/tests.rs::reader_rejects_sequence_gaps_duplicates_and_trailing_records`, `::event_cap_ends_with_explicit_incomplete_terminal_marker`, `::oversize_record_marks_capture_incomplete` |
| `TAPE-10` | Without `--log-content` the log holds no file text and no paste; an existing log is never overwritten | `test`: `tracing.rs::metadata_does_not_disclose_paste_and_existing_log_is_not_truncated` |
| `TAPE-11` | A frame cannot prepare a live recording without recording `Action::Viewport` before `prepare_view` and emitting the semantic check after | `test`: `frame_capture::tests` (#480, #1173) |
| `TAPE-12` | The serialised form of the types that name the tape (`Action`, `Event`, `Request`, `Completion`, `Notice`, the input types, `Seed`) is a declared persisted shape | `gate`: tauten `TAU-P001`, `tauten.toml` + `tauten-persisted.lock` |
| `TAPE-13` | A seed is taken once, before any event, and nothing is recorded after `Finish` has ended | `test`: `editor/trace/tests.rs::seed_refuses_mid_session_capture`, `::recording_after_finish_is_refused` |

## Errors

| Failure | Message or effect |
|---|---|
| Another semantic version | "unsupported editor semantics version N; expected M; re-record with this version" (`editor/trace/seed.rs:78-81`) |
| Another schema, a gap in the sequence, no end marker | "unsupported schema or incomplete trace sequence" (`crates/strop/src/replay.rs:32-40`) |
| A request, call or check differs | the replay stops at that node; every later operation on the tape fails too |
| The tape fails while recording an event | `io::Error` from `Session::turn`; the driver stops and shuts down |
| The tape fails while recording or checking a frame | `io::Error` from `Session::draw`, handled the same way |

## Migration

| Today | Where | Becomes | Issue |
|---|---|---|---|
| 17 semantic versions and no golden tape | `editor/trace/seed.rs:18-32` | **done:** `crates/strop/tests/tapes/` (21 tapes, one version: the current one; a raise records them again) | #518 |
| `Action::Event` carries `AppEvent` | `editor/trace/drive.rs:34` | `Event`; a version bump | #498 |
| Each launch site asks the tape itself | 35 `tape.request`, 27 `tape.call`, 10 `tape.observe_owned` | the scheduler ([scheduler.md](scheduler.md)) | #499 |
| Work the tape does not see: a clock, a file and the environment read on the reducer thread | `recovery/mod.rs:292`, `recovery/surface.rs:137`, `ex/directory.rs:18` | jobs, the tick, startup values | #500 |
| The tape is a field of `Editor` behind an `Rc` | `editor/mod.rs:182` | owned by the session | #501 |
| The clipboard write is gated under the name `terminal.osc52` | `editor/trace/drive.rs:102` | a host output recorded with its step | #526 |

## Out of scope

Reading a tape of another version, in either direction. A tape as a test format for other tools. The trace model's oracle (`editor/trace/model.rs`) and the TLA+ trace validation that reads tapes (#517). The layout of the log file's rows beyond its schema version.
