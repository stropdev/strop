---
rfc: 2026-12-09-foundation-engine-server-presentation
title: Rebuild strop as engine, server and presentation on tauten's tiers, gated layer by layer
status: accepted
implementation: in-progress
authors: [Fable]
created: 2026-12-09
updated: 2026-12-27
issue: https://github.com/stropdev/strop/issues/458
milestone: 'Foundation 0: decisions and specs'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Engine, server and presentation on tauten's tiers

## Problem and observable outcome

Delivery epic: [#458](https://github.com/stropdev/strop/issues/458). Review epic: [#424](https://github.com/stropdev/strop/issues/424). This RFC is the synthesis asked for in [#432](https://github.com/stropdev/strop/issues/432). Its evidence is in the six sub-reviews ([#426](https://github.com/stropdev/strop/issues/426) layering, [#427](https://github.com/stropdev/strop/issues/427) design, [#428](https://github.com/stropdev/strop/issues/428) implementation, [#429](https://github.com/stropdev/strop/issues/429) proofs, [#430](https://github.com/stropdev/strop/issues/430) tests, [#431](https://github.com/stropdev/strop/issues/431) surface) and the experience review [#434](https://github.com/stropdev/strop/issues/434), all read at `e913f135` (0.81.0). Numbers below come from those reviews unless a file and line is given, in which case the synthesis read the code.

**The goal.** Everything in strop falls into engine, server and presentation. Every edit, read, write, search, Git operation, language-server request and terminal goes through one entry point per kind. The layers follow [tauten](https://github.com/tauten-dev/tauten)'s tiers, and tauten's checks are the gate each layer must pass. The pure decisions are proved in Lean; the two protocols are modelled in TLA+; everything else is held by tests whose strength is measured by mutation.

**Where strop is.** Four facts decide the plan.

1. **The crate graph is already layered; the engine is not.** With tiers and one layer list declared, tauten's structure rules pass on today's 16 manifests with no code change (#426). Inside `strop-engine`, 41 modules and 54,305 non-test lines form one cycle around an `Editor` with 104 fields; 55.5% of the engine's production lines are `impl Editor` (#426, #428).
2. **The leaves are sound.** The kernel (3.1k lines, 112 claims over 65 functions, no `sorry`), the buffer edit core, `strop-fs`'s prepare, execute and verify, the worker envelope, the bounded event channel, the tape and `strop-bridge` have the right boundaries and are kept (#427, #429).
3. **"One entry point" is true for input and for saves only.** Edits enter through 63 buffer leases, 29 `doc_mut` sites and 21 `Editor::apply` sites with 25 hand-paired undo groups; reads have one admitted reader and at least four that bypass it (replace planning, picker preview, the language server's `didOpen`, Git worktree reads); effects are launched from 49 spawn sites behind 56 hand-placed tape gates (#427).
4. **The oracle exists but is not yet portable.** 6,766 Neovim comparison cases, 397 goldens and tape replay are black-box. Of the engine's 1,451 tests, 803 touch a non-public field or method of `Editor` and would not survive a re-layering; 449 go through keys and visible output only (#430).

**The verdict.** Migrate; do not reset. Keep the tree, the leaf crates and the kernel, cut the outer layers as ordinary pull requests, and rebuild the `Editor` shell in place, one family at a time, behind the oracle. The decision is tested with measurements at a named checkpoint ([#534](https://github.com/stropdev/strop/issues/534)) and can flip for `strop-engine` alone. Both paths are estimated in "D1".

**The target in one table.** Layers are one linear order (tauten `docs/LAYERS.md`, TAU-T004): a crate may use its own layer or an earlier one.

`layers = ["kernel", "foundation", "io", "services", "search", "engine", "view", "server", "presentation"]`

| Crate | Tier | Layer | What it is |
|---|---|---|---|
| `strop-kernel` | kernel | kernel | pure decisions, `no_std`, proved |
| `strop-core`, `strop-grammar`, `strop-syntax`, `strop-workspace`, `strop-trace`, `strop-bridge` | core | foundation | the text model, the Vim resolver, syntax, the tape's model, the wire types |
| `strop-fs` | core | io | the one file port: read, store, receipts |
| `strop-git`, `strop-lsp`, `strop-terminal` (and the picker's and fs's effectful halves) | core models; I/O halves in edge at layer `server` (decision 3, #532) | services | service models and their ports; the I/O crates sit with the server |
| `strop-picker` | core | search | query language, ranking, the file walk |
| `strop-engine` | core | engine | **the engine**: the reducer. State, the input machine, the ex table, documents, panes. No thread, clock, file or process |
| `strop-view` (new) | core | view | cells from a `View` value; shared by every presentation |
| `strop-server` (new) | edge | server | **the server**: one `Session`, the scheduler and ticket table, workers, ports, the tape's files, `--ui-stdio`, headless, replay |
| `strop-editor` (the terminal), `strop-gui` | edge | presentation | **presentation**: raw mode and escapes, or a window. Startup |

The order of the layer list is the reverse of the call order in #424's prose ("engine, services, server"): the engine names the service models it reduces over, so they sit below it. #426 ran both orders; this one passes and the other gives six TAU-T004 findings.

**Non-goals.** A second semantic protocol for the window (painted cells stay the contract; decision 5). Shared multi-client sessions, collaborative editing, a persistent daemon as the default (#371 Q5). Proving the reducer as a whole. New features.

## Proof and test obligations

Verification is one stack with one gate. From the inside out: Lean for the kernel, tauten's checks for every crate, mutation testing for every tier's tests, TLA+ for the two protocols, trace validation against logs of the real binary, and the acceptance, comparison and conformance suites for behaviour. `AGENTS.md`'s survival rule and "every lane blocks" apply to all of it.

### V1. tauten is the gate, for every layer

tauten 0.9.1 offers exactly these, and the plan uses each (read from tauten's `README.md`, `docs/ADOPTING.md`, `docs/LAYERS.md`, `docs/RULES.md`):

| tauten mechanism | What it decides | Where strop uses it |
|---|---|---|
| tier and layer declarations, the structure check (TAU-T001, T002, T004) | every crate has a tier; dependencies point inward and backwards through the layers | #472, first pull request of the plan |
| closed dependency lists (TAU-T003, `allowed-deps`) | a crate depends only on the third-party packages it lists | each crate as it joins (#524) |
| `cargo tauten check` against `tauten-baseline.json` (TAU-R001) | no new finding; the baseline only shrinks | #475 |
| declared bans (TAU-A000) | project-specific banned calls in kernel and core, each exception a reasoned `#[expect]` | `ropey::Rope::insert` and `remove`, so that the one rope-mutation site (`strop-core/src/buffer/mutation.rs:310,313`) and the terminal projection are the only two exceptions and a third is a finding (#497) |
| persisted shapes (TAU-R005, `tauten-persisted.lock`) | a change to a stored format needs a recorded disposition | session, trust, recent files, recovery store, the tape's event types, the bridge wire types (#503, #518) |
| the existing-proof-gate route (`proofs/claims.toml`, `TAUTEN-PROOFS` lines, `proofs/claims.json`; TAU-R002, R003) | proved kernel functions are credited; a stale or weakened record is an error | #508 |
| `cargo tauten verify --level fast, ship, full` and `proofs --check-record --require-level full` | the cadence: check on every pull request, changed claims before merge, everything nightly and at release | #507, #508 |
| `Tauten.Machine` and `Tauten.Total` (the Lean-module-only route) | invariants of step machines; the total-shape audit | the bridge machines (#514) |
| `cargo tauten mutants` (proposed, tauten-dev/tauten#126) | the per-tier mutation policy | V2 |

**Gate levels.** A crate is *declared* (tier and layer, no TAU-T finding), then *baselined* (its findings recorded, shrinking only), then *clean* (no baseline entry in the blocking families: structure, authority, concurrency, globals, output, unsafe, stubs, exceptions, panics, dropped errors, wildcard arms), and a kernel crate is *proved* (a claim per public function, a full-level record). Arithmetic, indexing and documentation findings are ratcheted outside the kernel, not zeroed: #428 priced zero at about 340 hours of mostly mechanical work, and in the kernel those findings are proof obligations that claims subsume. A crate that is clean can't leave the list ([#521](https://github.com/stropdev/strop/issues/521)).

**The join order.** A layer is "enforced" only when its crates are clean. In order:

| # | Crates | Clean by | Then |
|---|---|---|---|
| 1 | `strop-kernel` | #472, #508, #509 | proved; mutation at zero or allowlisted |
| 2 | `strop-bridge` | [#524](https://github.com/stropdev/strop/issues/524) | the first clean core crate (0.4k lines, serde only) |
| 3 | `strop-grammar`, `strop-workspace`, `strop-syntax` | #524 | pure model crates with no side door |
| 4 | `strop-view` | born declared in #478; clean with #502 | a function from `View` to cells |
| 5 | `strop-core`, `strop-trace` | [#531](https://github.com/stropdev/strop/issues/531) | process capture, worker spawns and the global recorder move to the server |
| 6 | `strop-engine` | #500 | no ambient authority: "the engine is core" becomes a checked fact |
| 7 | `strop-fs`, `strop-git`, `strop-lsp`, `strop-terminal`, `strop-picker` | [#532](https://github.com/stropdev/strop/issues/532) | by the route decision 3 chooses |
| 8 | `strop-server`, `strop-editor`, `strop-gui` | [#525](https://github.com/stropdev/strop/issues/525) | the edge profile; `strop-gui` is its own workspace and its own run |

**What tauten can't hold, and what strop does instead.** tauten's layers stop at the crate boundary, so the engine's module cycle, function length and struct width are held by a script ratchet (#476) until crate cuts replace it. Layers are a linear order with no edge lists, so "a presentation depends only on `strop-server` and `strop-bridge`" is a check in the ledger script (#521). There is no capability type for a process, socket, pty or thread (tauten-dev/tauten#26 covers processes), which is why the service crates join last. Each gap is reported to tauten; none is worked around by weakening a tier.

### V2. Mutation testing on every tier, driven by tauten

Mutation testing answers "would a test notice if this line were wrong". Today it has been sampled once (#430): `strop-bridge` 7 of 44 mutants missed, `strop-kernel` 183 of 1,015, and four files of `strop-core`'s edit path 159 of 281 by the crate's own tests.

strop does not build its own mutation tooling. It adopts `cargo tauten mutants` from tauten-dev/tauten#126: cargo-mutants in the published image, the per-tier policy read from the tier declarations, one result line per crate ([#522](https://github.com/stropdev/strop/issues/522)).

| Tier | Policy | Issues |
|---|---|---|
| kernel | zero missed mutants, or each survivor in a committed allowlist with a reason | #490 (tests), [#527](https://github.com/stropdev/strop/issues/527) (interim lane), #522 |
| core | a ratchet per crate: missed mutants are baselined and can only fall; a new survivor in a pull request's diff fails it | [#528](https://github.com/stropdev/strop/issues/528) foundation layer, [#529](https://github.com/stropdev/strop/issues/529) io, services and search, [#530](https://github.com/stropdev/strop/issues/530) engine and view |
| edge | opt-in by path: protocol and codec code only (the bridge server's transport and clipboard, the input mirror, the terminal decoder, the window's session, grid and key lowering, argument parsing) | [#535](https://github.com/stropdev/strop/issues/535) |

**How it runs.** Pull requests: changed crates only, in-diff, as a required check. Nightly: the full run, sharded, jobs bounded by CPUs, each job in its own target directory (a shared one gave a wrong count in #430). Release qualification: the full run, blocking. The engine's cost is unknown (a 1.2 GB debug test build, rebuilt per mutant), so #530 measures first and baselines the edit-path modules before #497 rewrites them.

**From survivor to test.** A missed mutant is closed in one of three ways, in this order: a test at the lowest layer that can see the behaviour (in the kernel, a Rust test or a named theorem); deleting the code, when nothing a user can observe depends on it; an allowlist entry that says why the mutant is equivalent. Raising a baseline is not one of them. A survivor that only a test two crates up catches (6 of 10 sampled in `strop-core`) counts as missed for its own crate.

**Until tauten#126 lands.** A thin lane in release qualification runs cargo-mutants 27.1.0 from tauten's dev image (`tauten/docker/Dockerfile`) on the kernel and the bridge, with a plain exclude list (#527). #522 deletes it.

### V3. Lean: the kernel grows along the edit spine

"Prove the core" can't mean proving `Editor` (strings, hash maps, closures, threads; Aeneas can't translate it). It means moving the decisions every edit passes through into `strop-kernel`, with each theorem stated over the extracted Rust and broken by a mutant (`AGENTS.md`, "Verification").

| Step | Statement a user can read | Mutant that must break it | Issue |
|---|---|---|---|
| gate hygiene | a kernel pull request can't merge with a stale translation or a failing theorem | n/a | #507, #508 |
| arithmetic | no public function is proved only under a hypothesis a comment establishes | per function | #509, #474 |
| edit spine | applying a validated batch back to front equals replacing all ranges in the original at once; a byte outside every replaced range sits at `map(p)` afterwards, unchanged | apply front to back; journal off by one; anchor shifted by the wrong delta | #510 |
| undo tree | undo after redo restores the exact bytes; `jump(t)` leaves revision `t`'s text | wrong fork path; stale `last_child` | #511 |
| positions | a mark follows its byte, collapses to the start of a replaced range, and goes with a wholly deleted line; no holder is forgotten | drop one holder kind; map with the wrong affinity | #512, #495 |
| cursors | after any command at every cursor, cursors are sorted, disjoint, in bounds, and the primary is one of them | skip the merge | #513 |
| bridge machines | a frame is never diffed against a base the client lacks; at most one frame and one clipboard read are outstanding | `full` not reset; acknowledge the wrong sequence | #514 |

**Trusted, and said so.** Ropey (checked against a `Vec<u8>` oracle by a differential test; decision 8), tree-sitter, the regex engine, rustc, Charon and Aeneas, the OS. A proof says the code equals our statement; that the statement matches Vim is the Neovim comparison's job. Not proved and not planned: the reducer as a whole, search, the renderer, performance.

### V4. TLA+: the two protocols

Two models were deleted in 0108 for catching nothing and being tied to the code by naming only. A new model carries its own test of worth from the first day: mutant configurations TLC must reject, validation of real logs against it, and a survival rule (deleted once Lean proves its safety half, or after three releases with no recorded catch).

- **Server and presentation: the bridge. Yes, now** (#515). Handshake, one frame in flight, acknowledged-base diffs, resize, clipboard request with timeout, close, writer backpressure, and the deadlock when a client does not read while it writes (unstated today; `ui_stdio/mod.rs:37-39` parks on a full writer queue without reading `Close`). Protocol changes enter the model before the code: capabilities and the typed session end ([#523](https://github.com/stropdev/strop/issues/523)), detach and reattach (#405).
- **Engine and server: the ticket protocol. Decide after #499** (#517; decision 6). Today the reducer and the scheduler share one thread and loom covers the envelope, so a model would restate the code. Once one scheduler owns every launch, the protocol has interleavings no test enumerates: launch, completion, cancel, document close, revision change and shutdown in any order. Recommendation: write it then, at about 10^5 to 10^6 states, because #405 and #421 make a session outlive its client. The properties are fixed now: a result is applied only if its ticket's document and revision still match; a ticket ends exactly once; no accepted write is lost at shutdown; shutdown terminates.

### V5. Trace validation against real logs

A model that nothing compares with the running program drifts. Both protocols get a log and a validator.

- **Bridge.** A wire log (message kind, `seq`, `id`; never content) teed in `strop-bridge::codec`. The validator replays it against `Bridge.tla` (#515). Logs come from the bridge integration tests, the conformance suite (#486), and the packaged binary's run in release qualification (#520).
- **Engine and server.** The tape already records every request, completion and launch. Tapes from the committed corpus (#518, after #455) are exported as `trace/model.rs` events and checked against `Tickets.tla` if #517 writes it; the Rust oracle stays as the cheap check either way.
- Validation is testing, not refinement. It fails a pull request whose behaviour the model forbids; it proves nothing about traces that were not recorded.

### V6. The test architecture

| Layer | May touch | Today | Issue |
|---|---|---|---|
| L0 kernel | Lean claims and a Rust test per public function | 61 tests; three files have none | #490 |
| L1 engine behaviour | the public observation only: keys in, text, selections, mode, registers out; lives in `crates/strop-engine/tests/` | 449 portable tests among 1,451 | #484, #488 |
| L2 acceptance | the real binary, one script per feature, blessable goldens | a few ad-hoc scripts | #487 |
| L3 oracle | the Neovim comparison | 6,766 cases, floor set at 1,619 | #489 |
| L4 conformance | one scenario through headless, `--ui-stdio` and the terminal: same cells, cursor, clipboard, exit | 1 scenario | #486 |
| L5 trace | tape replay, golden tapes, model validation | 7 tests, no corpus | #518, V5 |
| L6 journeys | PTY, real `git`, real language servers; few, slow, own lane | 50 + 12 | kept |
| L7 release | L2, an L3 sample, L4 and V5 on the packaged musl binary | one `grep` | #520 |
| meta | mutation testing measures L0 to L4 | sampled once | V2 |

L1 and L2 come before the edit-path work: a test in an integration target sees only `pub` items, so it keeps its meaning while `Editor`'s inside changes. That ordering is the reason milestone "Foundation 3" precedes "Foundation 4".

## Decision and alternatives

### D1. Migrate, and rebuild the `Editor` shell in place

The question from #432: rewrite in place, as gripsack did, or migrate.

**What gripsack's rewrite was.** `903be5ce` deleted 187,080 lines and added 9,131 in one commit, a day after the specs (`12a32dfd`, 13 files, 1,141 lines), and shipped as 1.0.0 (`3782ab6b`). It went from 171,647 lines of Rust to 57,950. The reset removed surface gripsack no longer wanted (an IR, a TypeScript toolchain, every old command) and carried the proved kernel and the tested components across. It was a cut, with a small rewrite around what was kept.

**Why that shape doesn't fit strop today.** What a reset would delete in strop is not unwanted surface. It is the product: the Vim grammar's dispatch, the ex table's handlers, pickers, Git buffers and language-server routing all live in the `Editor` shell. The debloat list (#431) removes about 16k lines (6.7%), not two thirds. And the part of the behaviour that has no black-box test would be rewritten blind: multi-cursor and surround have no end-to-end test and are not in the comparison; sessions and recovery have one journey; Git has three; the mouse has one (#430 §4).

**Both paths, estimated.** These are estimates from line counts and the repository's recent pace (97 merge commits and 463 commits in the 30 days to 2026-12-09), not measurements.

| | Migrate; rebuild the shell in place (recommended) | Reset `strop-engine` and the binary; carry the leaves |
|---|---|---|
| Rewritten | 113 edit sites, 25 undo pairs, 56 tape gates, 13 forwarders, 45 scheduler fields and about 28k lines of `impl Editor` re-homed, family by family | about 60k non-test lines that are `impl Editor` or take `&mut Editor` (about 50k after the debloat), about 3k of loop, headless, replay and bridge-server code in the binary, and about 800 tests written against private state |
| Kept as is | everything else | the kernel and proofs, the leaf crates (about 55k), the renderer and its goldens, the 22k engine lines that never mention `Editor` |
| Size | 77 issues, about 120 pull requests | 30 to 40 large pull requests on a branch, or one reset commit and a long repair |
| Elapsed | 8 to 10 weeks | 4 to 6 weeks to pass the comparison and the goldens, then an open tail for behaviour that has no test |
| Shippable | after every merge; releases continue from `main` | no release from the new tree until parity; or two trees, which `AGENTS.md` forbids ("never leave old way and new way pairs") |
| Oracle at each step | all of it: comparison, goldens, tapes, engine tests | only the portable part: comparison, goldens, 449 tests. The rest must be lifted first (#484, #487, #488) |
| How proofs land | the same kernel issues (#507 to #514) | the same; slightly easier to shape new callers around kernel functions |
| Main risk | stalling half-split: the project's own ratchet fell from 115 to 104 fields in four weeks and has been flat since 13 November | silent regressions in features without an end-to-end test, found by users |

**What would have to be true for the reset to be right.** All of: the specs exist and are accepted (#459 to #461); the oracle is portable, with the lifted tests and an acceptance script per kept feature (#484, #487, #488); the debloat is decided, so the rewritten surface is the kept surface; the maintainer accepts a release pause of about two months; and the in-place conversion has been measured to cost more than twice its estimate while the module cycle did not shrink. None holds today. The first three are the first three milestones of this plan on either path, so nothing is lost by starting on the migration.

**What must stay true for the migration to be right.** Every pull request leaves the suites green and at most one edit family mid-conversion; the ratchets of #476 fall in every milestone; the gate is on from the first pull request so that cleaned crates stay clean; and the first two edit families (#497 steps 1 and 2) land within twice their estimate.

**The checkpoint.** [#534](https://github.com/stropdev/strop/issues/534) records those numbers after #495, #496 and #497 steps 1 and 2, and the maintainer confirms or flips the verdict. A flip applies to `strop-engine` only: a new reducer crate behind the same tests, the old one deleted in the pull request that switches the server over. The leaf crates, the kernel, `strop-view`, `strop-server` and the presentations are never reset.

**Alternatives rejected.** Doing nothing: the window, detach and the SSH host each add a fourth and fifth copy of the session loop and another reader of `Editor`. A second tree beside the first: forbidden by `AGENTS.md`, and it halves the oracle's value because fixes land twice.

### D2. The split as it stands in 0.81.0

0.81.0 put a window on the editor by adding a bridge, not by adding a server. Read at `e913f135`:

| # | Leak | Where |
|---|---|---|
| 1 | **No session.** Four loops each build two channels, call `connect_events`, wrap the shared `Driver` and choose their own idle and shutdown policy. The terminal parks a fixed 16 ms; the bridge server asks `next_wake`; headless calls `begin_shutdown` itself | `terminal.rs:84-116`, `ui_stdio/mod.rs:27-101`, `headless/driver.rs:52-68,182-188`, `bench.rs:160-173` |
| 2 | **The server lives in the terminal binary** and paints through ratatui's `TestBackend` | `ui_stdio/mod.rs:15,31,114-115` |
| 3 | **The scheduler lives in the engine.** `Driver`, `Turn` and `Delivery` take `&mut Editor` and read the wall clock | `strop-engine/src/editor/frontend.rs:52-205`, `Instant::now()` at `:177,179` |
| 4 | **The renderer upholds replay order.** It records the tape's `Frame` action, runs `prepare_view` (which mutates and admits work) and checks the cell hash. On replay the engine calls back up into the presentation through a function pointer | `render/frame_capture.rs:86-136`; `FrameDraw` at `editor/mod.rs:156`, called at `trace/drive.rs:108-120`, installed at `main.rs:173` |
| 5 | **The cursor crosses from the renderer to the server through a thread-local** | `render/frame_capture.rs:10-21`, read at `ui_stdio/mod.rs:144` |
| 6 | **The wire's cell type is the tape's observation type.** A bridge change is a tape change and nothing versions them together | `frame_capture.rs:7,24-52,130`; `strop-bridge/src/lib.rs:77` |
| 7 | **A presentation computes editor policy.** `text_input` is derived from `InputOwner` and `Mode` in the bridge server; `Focus.pane` is a `Vec` index | `ui_stdio/mod.rs:121-125,135-140` |
| 8 | **Requests and completions are one public type.** Any holder of the sender can post `AppEvent::Io(..)`; duplicates (`Paste`, `EditorKey`) are why the paste bound never applied (#435). A frontend can set the message line with free text (`FrontendNotice`) | `editor/events.rs:36-75`, `ui_stdio/mod.rs:104-108` |
| 9 | **Host outputs are half typed, half polled.** Clipboard and repaint are `FrontendEffect`; cursor style, mouse capture, quit and animation are getters each loop reads its own way. The bridge never reads mouse capture, so it can't reach the window | `frontend.rs:8-13,208-210`, `terminal.rs:82,133,177`; no `mouse_capture` in `ui_stdio/` or `strop-bridge/` |
| 10 | **The session's end is a string.** The server sends `Bye { reason: "editor quit" }` and the window tests `reason == "editor quit"` to tell a quit from a failure | `ui_stdio/mod.rs:96-100`, `strop-gui/src/session.rs:105` |
| 11 | **Versions must be equal.** No range, no capabilities (#444) | `strop-bridge/src/lib.rs:99` |

What is right and stays: one `Driver::turn` under every loop; one tape path for every applied event; prepare-then-paint; `strop-bridge` with no native dependency as the window's only link to strop; the acknowledged-base diff; the exhaustive input mirror between wire and engine types (`ui_stdio/input.rs`), which is the compatibility boundary and is kept on purpose.

### D3. The four boundaries

Names are the implementer's; the responsibilities are not.

**`Request` and `Completion`** (#498, moved ahead of the session). Two types where `AppEvent` is one.

```rust
// What a presentation may send. Public, serialisable, the bridge's input side.
pub enum Request { Input(Input), Resize { columns: u16, rows: u16 }, Focus(bool),
                   ClipboardReply { id: u64, result: ClipboardResult },
                   Notice(Notice), Quit }
// What a worker, timer or watcher returns. Constructible only by the server.
pub enum Completion { Io(..), Lsp(..), Git(..), Shell(..), Picker(..), Analysis(..),
                      Preview(..), Clipboard(..), Notify, Stdin(..), /* ... */ }
```

`Notice` is a closed enum (clipboard copy too large, clipboard unavailable), not a `String`. The tape records both kinds, as today.

**The engine's surface.** One way in, one way out; no clock, thread or file.

```rust
impl Engine {
    pub fn apply(&mut self, event: Event, tick: Tick) -> Outputs;   // Event = Request | Completion
    pub fn view(&mut self, geometry: ViewGeometry) -> View;         // admission happens here, not in paint
    pub fn observation(&self) -> Observation;                       // the test and script read model (#484)
}
pub struct Outputs { pub effects: Vec<Effect>,      // for the scheduler: read, store, spawn, request, timer
                     pub host: HostOutputs }        // for the presentation: clipboard, repaint, cursor style,
                                                    // mouse capture, title, quit (#526)
```

**`View`** (#502, staged so its first half lands before the `Editor` split). An immutable value that `strop-view` paints: panes with stable identifiers, rows, the cursor, status, overlays, and the two facts a presentation derives today (`text_input`, focus). `strop-view` is then `paint(&View, &mut Cells) -> Painted { cursor }`: no `&mut Editor`, no thread-local, testable without an editor.

**`Session`** (#479). The only thing a presentation holds.

```rust
impl Session {
    pub fn start(startup: Startup, ports: Ports) -> io::Result<Session>;
    pub fn requests(&self) -> RequestSender;             // can send Request and nothing else
    pub fn turn(&mut self, now: Instant) -> io::Result<Turn>;   // Applied | Idle | Finished | InputClosed, with HostOutputs
    pub fn frame(&mut self, now: Instant) -> io::Result<Option<Frame<'_>>>;  // records the tape's Frame action,
                                                         // prepares, paints, observes; cells and cursor
    pub fn next_wake(&self, now: Instant) -> Option<Duration>;
    pub fn shutdown(self) -> io::Result<()>;             // settles on the ticket table
}
```

The terminal calls it in process. `--ui-stdio` is `serve(session, transport)` in the same crate. Headless and replay are drivers over it, so the `FrameDraw` hook and the renderer's tape code are deleted (#480). A presentation crate lists `strop-server` and `strop-bridge` among its dependencies and no other workspace crate (#521 checks it).

**Do the existing issues get this right?** Mostly, with five corrections made in the issues:

- #479 left open whether `Driver` and `Turn` move. They move: they are the scheduler. Its acceptance now names the `Editor` methods no presentation may call, and it waits for the conformance suite (#486), which is the test that the four loops became one.
- #498 was in "Foundation 4" behind the scheduler spec. The type split is mechanical and is the session's input type, so it moves to "Foundation 2" and lands before #479.
- #502 waited for the whole `Editor` split. Its first half (the renderer reads one value) needs only #478 and removes 69 read edges into `Editor` before the split starts.
- #480 now also deletes the `FrameDraw` hook and the cursor thread-local.
- Three seams had no issue: typed host outputs ([#526](https://github.com/stropdev/strop/issues/526)), the protocol's version range and typed end ([#523](https://github.com/stropdev/strop/issues/523)), and typed facts beside the cells ([#533](https://github.com/stropdev/strop/issues/533)).

### D4. Entry points

| Kind | The one entry | Replaces | Issue |
|---|---|---|---|
| input | `Session::requests()` then `Engine::apply(Request)` | `AppEvent` posted from four loops | #498, #479 |
| edit | `transact(doc, base_revision, replacements, step, origin) -> Committed { revision, edit_map }` | 63 leases, 29 `doc_mut`, 21 `apply`, 25 `tx_begin`/`tx_commit` pairs | #496, #497 |
| position remap | one `Holders` registry fed by the `edit_map` | `sync_document`'s hand list and a dozen others | #495 |
| read | `Fs::read(location, limits) -> Read { rope, observation }` | five readers, `Buffer::open` | #493, #494 |
| write | `Fs::store(plan) -> Receipt` | the store, plus Git discard's `std::fs::write` and the dead writer in `strop-core` | #456, #493 |
| search, Git, language server, shell, terminal, timer, clipboard | an `Effect` returned by the reducer and launched by `Scheduler::launch(effect) -> Ticket` | 49 spawn sites, 13 forwarders, 56 tape gates, a 24-clause `async_pending` | #499, #500 |
| paint | `Session::frame()`: `Engine::view` then `strop_view::paint` | `frame_capture::draw` from each loop | #478, #480, #502 |
| observe | `Engine::observation()` | tests reading `Editor` fields | #484 |

### D5. Data and concurrency model

**Kept.** A rope with a monotonic revision and a journal of pre-edit geometry; a revision-tree history; generational `DocumentId`; `DocumentSource` so that every buffer kind is typed; `Buffer::from_read` taking the read's observation as evidence instead of probing the disk; `Ticket`, `Completion` and `Outcome` with a loom-checked cancel-versus-finish.

**Changed.**

- `Editor` splits by the field table of #460: reducer state stays in the engine; about 45 scheduler fields and handles move to the server; presentation state (`presentation`, `view_rows`, `prepared`, `needs_repaint`, `hscroll`, `view_top`, the cursor-fade clock) moves to the view (#501, #502).
- A pane has a stable identifier. Today a window-tree leaf `k` is `panes[k]` and that index is on the wire.
- `Editor.message` (written at 692 sites, read as text by 317 tests) becomes a typed status output; tests keep asserting the rendered text.
- Positions are held in one registry, each with its rule as data (follows the byte, collapses into a replaced range, line mark) and an affinity (#495); the rules then move to the kernel (#512).
- File-binding facts live once (`DocumentSource`, not also `Buffer.path`).

**Concurrency.** One writer: the server thread runs the reducer one event at a time. Input is polled before completions (`frontend.rs:84-90`), and the spec says so. Workers never touch state; they return a `Completion` carrying the ticket they were launched with. A ticket names its document and revision; a result whose ticket no longer matches is rejected; every ticket ends exactly once as finished, rejected or cancelled; shutdown settles on the table. Time enters as a sampled tick. Replay launches nothing: gating lives in `Scheduler::launch`, one place instead of 56.

### D6. Protocols

| Protocol | Today | Target | Issue |
|---|---|---|---|
| in-process | `AppEvent`, 26 variants | `Request` and `Completion`; `HostOutputs` | #498, #526 |
| bridge | `PROTOCOL = 1`, equality check, JSON under an 8 MiB cap, cells plus cursor and focus | protocol 2: a version range and capabilities in `Hello`, a typed `Bye`, a closed list of typed facts beside the cells, chunking behind a capability | #444, #523, #533, #408, #436 |
| tape | `SCHEMA_VERSION 3`, `SEMANTIC_VERSION 16` (17 bumps in three months), no golden | a debugging artifact for the current version only, a golden tape per semantic version, the frame observation versioned with the bridge's cell type | #518, #455 |
| persisted state | session, trust and recent files unversioned | a version field each, and declared as tauten persisted shapes | #503 |
| language server, Git | external | unchanged; their types leave the tape's surface when the services split | #532 |
| local-editor SSH | OpenSSH and SFTP | removed; `ssh://` runs strop on the host over the bridge | #421, #423 |

The window stays a grid client. `View` is the engine-to-renderer boundary inside the server process, not a wire format.

### D7. The debloated feature set

Kept: the Vim core, ex and the keymap; pickers, search, replace and collections; language servers and completion; Git working tree and history; the folder view; syntax; tabs and panes; themes; the terminal pane; headless, replay and export.

Cut, moved or to be decided, in the order that saves the most later work (#431):

| Change | Saves | State |
|---|---|---|
| Retire local-editor SSH | 10.4k lines, `strop-remote`, a variant in every path type, an 8-minute CI lane | decided; #423 after #421 |
| Grammar diet (C#, SQL, PHP, Ruby, Lean; three private grammars) | 12 to 20 MB of a 55 MB binary | needs maintainer, #465 |
| `bench` out of the shipped binary | 2.3k lines moved | #463 |
| Updater without a TLS stack | 23 crates | needs maintainer, #466 |
| Config from 12 keys to 4 | 0.45k lines; `cursor_fade` state leaves the engine | needs maintainer, #467 |
| Terminal behind a Cargo feature | Zig leaves the default build | needs maintainer, #468 |
| Git history trims, `.strop/workspace.toml`, duplicate entry points | about 3.4k lines | needs maintainer, #469, #470, #471 |

Not cut: tabs, multi-cursor, libgit2. The debloat comes first among code changes because whatever is cut does not have to be layered, specified, mutated or proved.

## Compatibility and delivery

**Milestones, in order.** Each issue is PR-sized or a stated sequence, with acceptance criteria and "Blocked by". Milestones 0, 1 and the first three issues of 2 start together.

| Milestone | What it delivers | Issues, in pickup order |
|---|---|---|
| Foundation 0: decisions and specs | the contracts the rest is built against | #459, #460, #461 |
| Foundation 1: debloat | less to carry | #462, #463, #464; then the cuts as decided: #465 to #471; #423 belongs here in effect |
| Foundation 2: layers enforced | the gate on; the outer cuts: view, session, typed boundaries | **#472**, #475, #521, #473, #474, #476, #483, #477, #532 (one PR per service), #524, #526, #498, #478, #502 (first half), #479, #480, #525, #481, #482 |
| Foundation 3: the test oracle | a portable oracle, and a measure of it | #485, #490, #491, #489, #492, #484, #486, #487, #488, #527, #522, #528, #529, #530 |
| Foundation 4: one path | one entry per kind; the `Editor` split | #493, #504, #505, #506, #503, #494, #495, #496, #497 (steps 1, 2), **#534**, #497 (rest), #499, #531, #500, #501, #502 (second half), #523, #533 |
| Foundation 5: proved core | the kernel along the edit spine | #507, #508, #509, #510, #511, #512, #513, #514 |
| Foundation 6: models and release checks | the two models, trace validation, the shipped binary | #515, #516, #518, #517, #519, #520, #535 |

"Foundation 5" does not wait for "Foundation 4": #507 to #510 and #513 depend on nothing in it and run alongside. #515 and #516 can start at once.

**Old and new together, and the cutover.** There is no second tree. Each conversion issue leaves one path for the families it has converted and removes the old route for them in the same pull request; the last step of #497 removes `DerefMut` from the lease so the compiler rejects any other route. New crates appear by moving code (`strop-view` in #478, `strop-server` in #479), not by copying it. Releases continue from `main` throughout, on the existing gates plus each new lane as it lands. If #534 flips the verdict, the reset of `strop-engine` is planned as its own milestone before any code is written.

**How the window work folds in.** The window is a client of the bridge, so client-side work is on the stable side of every cut.

- **Continue now:** #413 (review close-out), #425 (clipboard, #399) and #422 (mouse, #398) touch only `crates/strop-gui` and the bridge tests. The client bugs #437 to #441, #443 and #445 likewise.
- **Wait for a named issue:** #382 (the public Windows artifact) waits for #444 and #523, because the first public window fixes the compatibility floor and today's check is equality. #405 (detach and reattach) waits for #479, #523 and the model step in #515. #421 (strop on an SSH host) waits for #523; #423 follows it and should land before #499 and #500 so the remote variants are never converted. #397 (in-process window) waits for #479. #408, #436, #442 and #450 ride on protocol 2 (#523, #533).
- **Unchanged:** #375, #401, #396, #400, #409.

**Deferred architecture issues.** The 2026-12-05 persistent-session plan (#372 to #391 in "Later", and draft PR #385) is replaced by this RFC. Each issue is closed with its reason and its successor; the mapping is in #432.

**Compatibility.** Keys, files and sessions are unchanged by the plan itself; each debloat cut states what a user loses. Tapes from older versions are refused by version with a clear message (decision 7). The bridge's first public compatibility promise is made in #444 before #382.

## Decisions (all taken 2026-12-09)

Numbers 1, 3, 4, 5, 7, 8 and 9 are already cited by the milestone issues and keep their meaning.

1. **Rewrite or migrate.** **Decided 2026-12-09: migrate**, rebuilding the `Editor` shell in place. #534 stays as a measurement checkpoint.
2. **Crate names** (#371 Q8, reopened). **Decided 2026-12-09 (as recommended):** keep `strop-engine` as the reducer; add `strop-view` and `strop-server`.
3. **The tier of the service crates.** **Decided 2026-12-09: model and I/O halves from the start** (S2, #532, in "Foundation 2"): model crates in `core`, I/O crates in `edge` at layer `server`, engine through ports. Doing the layering once rather than redoing it later.
4. **The terminal in process or over the pipe.** **Decided 2026-12-09 (as recommended):** in process, on the same `Session`; the conformance suite runs the scenarios over the pipe.
5. **The server's output contract.** **Decided 2026-12-09 (as recommended):** painted cells, plus a closed list of typed facts (#533); `View` stays inside the server process.
6. **A TLA+ model of the ticket protocol.** **Decided 2026-12-09 (as recommended):** yes, small, after #499 (#517).
7. **The tape's contract.** **Decided 2026-12-09 (as recommended):** a debugging artifact for the current version, with golden tapes (#518).
8. **Trust Ropey or prove a text store.** **Decided 2026-12-09 (as recommended):** trust it, with a differential test against the proved `Vec<u8>` semantics (#510).
9. **Overflow checks in release builds.** **Decided 2026-12-09 (as recommended):** on, after measuring (#474).
10. **The bridge's compatibility promise** (#444). **Decided 2026-12-09 (as recommended in #444):** the editor accepts protocol N and N-1 for at least one release cycle.
11. **The proofs image and whether the proofs check is required** (#507). **Decided 2026-12-09 (as recommended):** tauten's public image, required, path-filtered.
12. **Which tauten rule families block.** **Decided 2026-12-09 (as recommended):** the families listed under "Gate levels"; arithmetic, indexing and docs ratcheted outside the kernel (#475, #521).
13. **Mutation policy.** **Decided 2026-12-09 (as recommended):** tauten#126's defaults as they are; the engine's nightly budget set after #530 measures it.
14. **The debloat cuts**, one decision each: #465, #466, #467, #468, #469, #470, #471, and the three private grammars. **Decided 2026-12-09: every cut as recommended in its issue**: cut the C#, SQL, PHP and Ruby grammars and the three private grammars, keeping Lean; `strop update` spawns curl and tar; config down to 4 keys; the terminal behind a default-on feature; remove permalinks, the commit-graph store and the dive sidebar; remove `.strop/workspace.toml`; remove the duplicate entry points except themes.
15. **Feature work during the foundation.** **Decided 2026-12-09 (as recommended):** bugs and the items already in flight continue; new feature issues wait (#347, #353, #360 in v0.82.0; #351, #352).
16. **One observation for tests and harnesses** (#484), with the external edit interface #384 closed until someone needs it.
17. **Archive the 122 RFCs** behind an index once the specs exist (#459).
18. **Versioning.** **Decided 2026-12-09 (as recommended):** stay on 0.x through the foundation; decide 1.0 when "Foundation 6" passes.

## Decision log and as-built notes

- 2026-12-09: drafted as the synthesis of the foundation review (#424, #432). Nothing here is accepted until the maintainer says so; a merged draft is not approval to implement.
- 2026-12-09: the maintainer adopted the recommendation for every remaining decision (2, 4 to 18), including every debloat cut. The RFC is accepted for implementation.
- 2026-12-09: the maintainer decided 1 (migrate) and 3 (service crates split into model and I/O from the start; #532 moved to "Foundation 2"). The blocked-on list drops both. The quick fixes labelled `quick-fix` are ordinary bug fixes and gate set-up that don't depend on any decision above.
- 2026-12-12: the #534 checkpoint confirmed decision 1. The edit-family conversion cost 8 pull requests against about 10 estimated, no regression reached a release and the module cycle shrank (41 to 39 modules), so `strop-engine` stays on the migration path; no reset milestone is planned. Recorded as D-043.
- This RFC amends, and does not supersede, [Prove the production kernel and enforce release gates](2026-11-09-verified-foundation.md) (the proofs gate moves into hosted CI; tauten's claim record is added) and [Drive one editor with a painted-grid stdio bridge](2026-12-08-painted-grid-bridge.md) (protocol 2).
- 2026-12-26, **proposed, not accepted** (from the triage of an independent critique, [record](2026-12-26-independent-critique-0.83.md), [#1094](https://github.com/stropdev/strop/issues/1094)):
  - **Decision 7, the tape: two versions.** Painted cells get their own number. `SEMANTIC_VERSION` keeps its rule for everything else. A tape of the same semantic version and another paint version replays with the cells of its frame checks not compared, and says so; a tape of another semantic version is refused as now. The golden tapes hold the reducer; the cell-grid goldens and the mock comparison hold the picture. Reason: of 35 raises between 2026-12-09 and 2026-12-26 five were paint only, each recorded all 21 golden tapes again, and about twenty redraws are queued. A tape recorded and replayed by one build is compared in full, as before. [#1096](https://github.com/stropdev/strop/issues/1096).
  - **Decision 4, the terminal in process: kept, with one addition.** `strop FILE` runs in process. A session that outlives its client, and the TUI's `ssh://`, are reached through a terminal client of the bridge. The design is an [amendment to the bridge RFC](2026-12-08-painted-grid-bridge.md#amendments-proposed-on-2026-12-26). [#1100](https://github.com/stropdev/strop/issues/1100), [#1101](https://github.com/stropdev/strop/issues/1101).
  - **Protocols (D6), the bridge row:** several frames in flight, with no change to the wire. Same amendment. [#1098](https://github.com/stropdev/strop/issues/1098), [#1099](https://github.com/stropdev/strop/issues/1099).
  - **A question on the order, for the maintainer.** "Foundation 4" ends with the engine on the clean list (#500, pull request 6), which needs the remote job family gone. #423 deletes it, and #423 is in "GUI 4" behind #421 and #1101. Recommended: run "Foundation 4" up to that step, then the bridge and remote work through #423, then the step. Until answered, the recorded order holds and "Foundation 4" stops before it.
