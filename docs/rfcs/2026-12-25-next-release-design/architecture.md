# B. Architecture work

Part of [the next release design](../2026-12-25-next-release-design.md).

Eight issues: #1030, #1032, #1033, #481, #499, #500, #501, #532. #972 is closed and needs nothing. #1029 stays blocked; the last section says where its checks attach.

The contracts are the specs: [state.md](../../specs/state.md) (the field table, the groups, the pull requests of #499, #500 and #501), [scheduler.md](../../specs/scheduler.md), [bridge.md](../../specs/bridge.md), [session.md](../../specs/session.md) and the [decision log](../../specs/decisions.md). Where this file and a spec differ, the spec holds; say so in the pull request and fix this file's as-built note.

## What `main` shows today

Checked on the branch this RFC was written on (main plus the round-two RFC), 2026-12-25.

| Fact | Value | Where |
|---|---|---|
| Fields of `Editor` | 67 (ratchet) | `.github/scripts/engine-ratchets.py`, `EDITOR_FIELDS` |
| `impl Editor` blocks | 150 (ratchet) | same, `EDITOR_IMPL_BLOCKS` |
| Largest module cycle | 39 modules | same, `CYCLE_MODULES` |
| Engine depends on I/O crates | `strop-core-io`, `strop-git-io`, `strop-lsp-io`, `strop-fs-io`, `strop-trace-io`; `strop-picker-io` optional | `crates/strop-engine/Cargo.toml` |
| Engine baseline entries | TAU-A001 19, G001 6, C001 2, O001 1, T002 2 | `tauten-baseline.json` |
| `async_pending` | the ticket table, `remote_work_pending()`, the resolution queue | `crates/strop-engine/src/editor/events.rs:282` |
| `Command::new` in engine production code | none | the one in `crates/strop-engine/src/config.rs` was test-only (see #500 as built) |
| `unreachable_pub` not enabled | `strop-engine`, `strop-core-io`, `strop-picker-io`, the `strop` binary crate | their `lib.rs` / `main.rs` |
| Git port (#532) | written, pull request #1024 open, checks green on 2026-12-21, needs a rebase | `services/532-git` |
| `presentation` list | `["strop-gui"]` | `Cargo.toml`, `[workspace.metadata.strop.gate]` |

Which pull requests of #501's table are merged was not established from the code alone (**unverified**): `ViewState`, `InsertSession`, `Places` and `Repeat` exist as sub-states, and `scheduler` and `tape` are still fields of `Editor`. Read the issue's latest status comment before starting a #501 slice.

## How this work sits beside the visible work

Three rules, then the slices.

1. **Visible work is never blocked by architecture work.** The only architecture pieces the visible work waits for are small: the Git port (#532, already written), and the first slice of typed status (A10 slice a).
2. **Never beside, in one family.** A pull request that moves a feature module (a #501 sub-state, a #532 port, a #500 move) does not run while a visible pull request for the same module family is open. One merges, then the other starts from it. The family of each issue is in its card.
3. **Architecture pull requests change no behaviour and redraw no golden.** If a golden or a recorded tape changes in one, it is a bug in that pull request, except where the slice below says the tape's version rises.

**What 0.83.0 waits for** (F1, answered by the maintainer on 2026-12-25): #1030, #1032, #1033, #499, the Git part of #532 (pull request #1024), #500 pull requests 1 and 2, #501 group 3 slice a, and #481 for `strop-core-io`, `strop-picker-io` and the `strop` binary crate. Every other slice comes after 0.83.0 and is finished before the GPUI window (GUI 3) starts. "The cut" below is the 0.83.0 tag, and "the release train" is that work after it.

## #1030 Super, Hyper and Meta chords

**Target.** `editor_key` in `crates/strop-engine/src/editor/input/frontend.rs` destructures `Modifiers { shift, control, alt, super_key, hyper, meta }` and `KeyState { keypad, caps_lock, num_lock }` in full, with no `..`. A key with `super_key`, `hyper` or `meta` set lowers to nothing for the editor. The embedded terminal still receives the original event, on the same path #433 uses.

**Slices.** One pull request, after #1028 (#433) merges, because both edit the same function.

**Proof.** A table test over all 64 modifier combinations times a letter, a digit and a named key: with any of the three set, no editor key is produced. A PTY test in `crates/strop/tests/terminal_editor/` sends `CSI 120;9u`, `120;17u`, `120;33u` in Normal mode and asserts the text is unchanged. A compile-time check is the destructuring itself.

**Tape.** Such keys replay differently: semantic version bump. **GUI.** `crates/strop-gui/src/keys.rs` sends `super_key`; add one test on the server side that a Super chord from the bridge is dropped.

**Risk.** Low. Do it early.

## #1032 One definition of cell colour and style codes

**Target.** `strop-bridge` owns two types and their codes:

```rust
// crates/strop-bridge/src/cell.rs
pub enum Color { Default, Named(u8 /* 1..=16 */), Indexed(u8), Rgb(u8, u8, u8) }
pub struct Style { pub bold: bool, pub dim: bool, pub italic: bool, pub reverse: bool, pub hidden: bool, pub underline: Underline }
impl Color { pub fn encode(self) -> u32; pub fn decode(code: u32) -> Option<Color>; }
impl Style { pub fn encode(self) -> u32; pub fn decode(bits: u32) -> Style; }
```

Today's numbers stay: default 0, named 1 to 16, indexed `256 + i`, RGB `1 << 24 | rgb` (`crates/strop-server/src/frame_capture.rs:124`); bold 1, dim 2, italic 4, reverse 64, hidden 128 (`crates/strop-gui/src/paint.rs`). `Run` keeps its seven positional fields and its bytes, so the protocol version and recorded frames stay valid.

**Slices.**

1. `strop-bridge`: the types, encode, decode, a test that pins every number, and `decode(encode(x)) == x`. `strop-server` encodes through them; the server maps ratatui's `Color` and `Modifier` to these types in one function, so a ratatui change can no longer alter the wire.
2. `strop-gui`: decodes through them; no raw mask is left. `.github/scripts/gui-lints.py` gains a check for `& 1`, `& 2`, `& 4`, `& 64`, `& 128` on a mods value in `strop-gui`.

**Proof.** The round-trip and pin tests; `crates/strop/tests/conformance/bridge.rs` and `ui_stdio.rs` unchanged; the recorded frames in `crates/strop/tests/tapes/` replay without a new version.

**Why now.** GUI 3 paints this grid. The [mock comparison](mocks.md) also reads captured frames with these codes; after slice 1 the reader's table of codes is checked against the pin test.

**Risk.** Low. Runs beside anything.

## #1033 The terminal frontend under the presentation rule

**Target.**

```rust
// crates/strop-server/src/host.rs
pub trait Frontend {
    fn set_clipboard(&mut self, text: String) -> io::Result<()>;
    fn repaint_all(&mut self);
    fn cursor_style(&mut self, style: CursorStyle) -> io::Result<()>;
    fn mouse_capture(&mut self, on: bool) -> io::Result<()>;
}
/// Applies every output. Returns true when the editor asked to quit.
pub fn apply(outputs: HostOutputs, frontend: &mut impl Frontend) -> io::Result<bool> {
    let HostOutputs { set_clipboard, repaint, cursor_style, mouse_capture, quit } = outputs; // no `..`
    ...
}
```

`crates/strop/src/terminal.rs`, `crates/strop-server/src/ui_stdio/mod.rs` (and `ui_stdio/session_server/mod.rs`) and `crates/strop/src/bin/strop-dev/bench.rs` implement `Frontend` and call `apply`. `crates/strop-server/src/headless/driver.rs` and `session.rs` also name `HostOutputs`; they call `apply` too or are shown not to need it.

**Slices.**

1. The trait, `apply`, and the three implementations. A new field of `HostOutputs` then fails to compile in one place.
2. Startup moves out of the terminal presentation code, and `strop-editor` joins `presentation` in `Cargo.toml`, so `gate-levels.py` checks it. This needs the config loader to live in the server (#500 pull request 1): do it after that.

**Proof.** Slice 1: a compile-fail note in the pull request (add a field locally, show the one error), the PTY journeys, and the frame-time benchmark (`strop-dev bench`) before and after. Slice 2: `gate-levels.py` passes with `strop-editor` in the list.

**As built.** D-058 covers host outputs. D-086 puts startup and the benchmark driver in `strop-server`; the physical benchmark sink stays in `strop-dev/screen.rs` and implements `bench::Presenter`. `gate-levels.py` checks both presentations. The terminal prepares before raw mode and connects afterwards ([session spec](../../specs/session.md)).

**Risk.** Slice 1 low. Slice 2 medium, because it follows #500. **Recommendation:** slice 1 in the first week; slice 2 right after #500 pull request 1; if that one slips, slice 2 slips with it.

## #532 Service model and I/O crates

D-050 is the pattern; the terminal is done. Per service: the port in the model crate, the engine's call sites on the port, the implementation wired in `strop-server`, the engine's dependency on the I/O crate dropped, the I/O crate flipped to `edge`/`server`, the model crate on the `clean` list, `Result<_, String>` replaced by typed errors.

| Slice | State | Family it touches | When |
|---|---|---|---|
| Git | written: pull request #1024 (82 files) | #1053, #1056, #1057, #1058, #1046 (commit buffer, log) | **first**, before any Git work starts |
| LSP | not started | #1042, #1043, #1066 | after #1042 and #1043 merge |
| Picker | not started | #1039, #1054, #1055, #1041, #1060 | after the list work merges |
| Files | not started | #1052, #1063, #1064, #1045 | after those merge |
| `Calls` port: the 10 `tape.call` and `observe_owned` sites | not started | each lives in one of the services above | with its service |

**Proof per slice.** The engine's `Cargo.toml` no longer names the I/O crate; `cargo tauten check` reports no new finding and the crate's baseline entries are gone; the tests that need a real process live under `crates/strop-server/tests/` as #1024 did for Git; tapes replay unchanged.

**Risk.** Git: low, it is written and was green; the cost is the rebase. LSP and files: **endanger the release** if they start while completion, hover or file work is open. **Recommendation:** Git now; the other three after the visible work in their family, in the order LSP, picker, files; any that is not green a week before the cut slips to the release train, with its issue open.

## #499 One scheduler and one ticket table

**At design time:** the resolution queue clause of `async_pending`; the notify watcher's start, which a replay never reaches (`start_notifications` is called from `crates/strop-engine/src/editor/events.rs:60` and `ex/directory.rs:113`); and the one `Command::new` in `config.rs`, which #500 pull request 1 takes.

**Slices.**

1. The resolution queue's work becomes tickets (`Effect::Launch`), so the clause goes.
2. The watcher start becomes an effect that is launched on `Action::Start` and recorded, so a replay passes through it.

**As built (D-072, D-073).** `grammar.resume` (semantics 54) and `notify.start` (55) are tickets. `Start` records the watch choice; lane attachment only wakes a nonempty notify queue. `async_pending` is the table plus `remote_work_pending()`, which #423 owns.

**Proof.** The scheduler's unit and loom tests; a headless script that would have quit early (a `settle` right after an action that queues resolution work); tape replay. **Tape:** launches are recorded, so both slices raise the semantic version.

**Risk.** Medium, contained. No visible issue touches these modules. Can run in the second lane at any time.

## #500 No ambient authority in the engine

The six pull requests of [state.md](../../specs/state.md):

| # | What | Risk | Recommendation |
|---|---|---|---|
| 1 | `config.rs`: `Config` data stays, the loader moves to the server | low | in the release, early in the architecture lane; it unblocks #1033 slice 2 and takes the last `Command::new` |
| 2 | Startup values and the clock (current directory, `HOME`, the environment capture, `now_ms`) | low | in the release |
| 3 | Recovery store and session persistence become `Job::Persist` | **endangers the release**: it is the path that saves drafts and sessions | after #1045 and #1052 merge (both edit recovery and session code); needs the recovery and session journeys green on the first try, or it slips |
| 4 | Clipboard, the shell process, native open | medium | after #1062 |
| 5 | The local namespace and the watcher subscription, behind the file port | medium | with or after #532 files |
| 6 | The channel's thread side; the engine's baseline entries go; the engine joins the `clean` list | **endangers the release**: it is the last step and depends on all of the above and on #532 | last; slips if any earlier slice slipped |

**As built (D-076, pull request 1).** The server loads the user file. The only `Command::new` in `config.rs` re-ran a test to capture stdout, not a production command. The engine now tests the formatted report directly; the CLI prints it.

**As built (pull request 2).** `Editor::new_in` already took the directory, `:cd` and LSP already used recorded environment answers, and recovery already used the recorded tick. The remaining captures were the filesystem state constructor, document Store preparation (also checks Trash destinations), and the remote destination picker. [Server startup](../../specs/session.md#rules) now supplies their roots. No new tape input or clock. SSH transport configuration remains with #423.

**Proof per slice.** The engine's baseline entries for the moved sites are removed in the same pull request (never by raising the baseline); engine tests, the Neovim comparison (`crates/strop/tests/differential/`), goldens and tapes unchanged.

## #501 Split `Editor`

The groups and their order are in [state.md](../../specs/state.md). The checkpoint #534 is closed and confirmed the in-place path (D-043).

| Slice | What | Interacts with | Recommendation |
|---|---|---|---|
| Group 3, slice a | `Notice` and `say` ([A10](shared.md#a10-typed-status-messages-with-key-hints)) | every issue that shows a message with keys | **in the release, early**: right after #1038 lands `KeyHint` |
| Group 3, slices b to d | `message` moves into `Status`; ~670 writes become calls, by module family | every engine pull request | **endangers the release** if run beside visible work. Run each family after its visible work has merged. Scripted, so it can be redone after a rebase rather than merged by hand |
| Groups 4 to 14 | one sub-state each, smallest first: `E-repeat`, `E-insert`, `E-analysis`, `E-term`, `E-edit`, `E-completion`, `E-collect`, `E-picker`, `E-lsp`, `E-git`, `E-files` | the visible work of the same family (rule 2) | each after its family's visible work. `E-repeat`, `E-insert`, `E-analysis` can go at any time: no visible issue touches them, except `E-repeat` and #1040 (the search register) |
| Group 15 | `E-core`: the explicit dispatch | A1's `key_row` reads `input_owner`; keep that function the one place the order is decided | last |
| Group 1 | the scheduler and every `S-` field move to `strop-server`; `Engine::apply` returns `Outputs` | #499 closed, #500 done | last of all; **endangers the release** |
| Pane identity | a stable identifier instead of the index `panes[k]` (on the wire as `Focus.pane`) | A4 keys `seen` by pane; #1061 marks the active pane | `Pane.id: u32` exists today. Use it, never the index, in everything new |

**Proof per slice.** `STATE-6`: engine tests, the Neovim comparison, goldens and tape replay unchanged; the three ratchets in `.github/scripts/engine-ratchets.py` do not rise, and each sub-state pull request lowers `EDITOR_IMPL_BLOCKS`.

**The honest size.** Groups 4 to 15 move about 34 thousand lines in fifteen pull requests. With two or three build agents and a serial queue of redraws, they do not all fit in front of the cut without holding the visible work. **Decision F1:** the release ships when the visible work, the small architecture issues (#1030, #1032, #1033, #532 Git, #499, #500 pull requests 1 and 2, #501 group 3 slice a, #481 for the three small crates) are done; every remaining slice continues in the same order on the release train, and none is dropped.

## #481 Narrow `pub`

**Slices.**

1. `strop-core-io`, `strop-picker-io` and the `strop` binary crate: enable `#![deny(unreachable_pub)]`, narrow what it reports, delete what only tests name. Three small pull requests, at any time, in the second lane.
2. `strop-engine`: the same, **after** #501's sub-state moves, as the issue says. It touches hundreds of items and conflicts with every open engine pull request. **Recommendation:** the last pull request before the cut if #501 has stopped moving items; otherwise it slips with #501.

**Proof.** The lint is on and warns on nothing; the crate's TAU-D001 count in the baseline falls by at least the number narrowed; all tests green.

## Where #1029's checks attach

#1029 stays blocked on a tauten release. Build these seams so its harnesses have something exact to hold:

| Check | Attaches to | Made ready by |
|---|---|---|
| Kani: key lowering is total, Caps Lock never changes a chord | `editor_key` and `KeyEvent::typed` | #433 and #1030: full destructuring, no `..` |
| Kani: the decoder never panics, always consumes, is split-invariant | `crates/strop-terminal-io/src/vt/input.rs` (the issue cites the older path `crates/strop/src/terminal/decode.rs`) | nothing new |
| Kani: any frame is applied or refused; colour and style decode is total | `crates/strop-gui/src/grid.rs`; `strop_bridge::Color::decode`, `Style::decode` | #1032 |
| Loom: the control reply is written before the process exits | the join in the session server | #1050 |
| Loom: the ticket table | `Scheduler` | #499 |
| Bounded: `list_layout`, `under_line`, `fit` never leave their area | the three pure functions of [A1, A2 and A5](shared.md) | their property tests are the cheaper check; add Kani only if it finds something they miss |
