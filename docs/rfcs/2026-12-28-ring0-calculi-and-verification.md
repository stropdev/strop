---
rfc: 2026-12-28-ring0-calculi-and-verification
title: Ring-0 calculi, verification stack alignment, and release-speed architecture
status: draft
implementation: not-started
authors: [Gemini 4 Neon]
created: 2026-12-28
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1149
milestone: null
supersedes: []
superseded_by: []
blocked_on: ['maintainer: acceptance of Ring-0 calculus additions (#1143, #1144) and tape painted-cell decoupling (#1142)']
---

# RFC: Ring-0 calculi, verification stack alignment, and release-speed architecture

## Problem and observable outcome

Tracking issue: [#1149](https://github.com/stropdev/strop/issues/1149). Audited against `origin/main` (`ad5d673a3`, mid-0.84, after #499, #1033 slice 2, #500 PR 1, and #1108).

Strop's ring architecture and release gates are unusually strong, but four structural bottlenecks now slow every release and leave gaps around the core:

1. **Ring 0 is a set of point-solution leaves with production bypasses rather than closed calculi.** `strop-kernel` proves 64 total public functions, yet key invariants are bypassed or duplicated in higher rings: `SelectionSet` primary mutators (`crates/strop-core/src/selection.rs:81-94`) and `#[derive(Deserialize)]` (`:46`) do not call `merge()`; `editor/view.rs:22-36,133-179` hand-computes viewport scroll/clamp math outside `strop_kernel::viewport`; operator-motion and Visual span normalization is split across four unproved sites (`strop-grammar/src/resolve/mod.rs:283-299,319-400,413-442`, `editor/visual/mod.rs:331-383`, `editor/cursor.rs:140-149`); and the editor's async scheduler (`TicketTable` in `effect/table.rs`, `Admission` in `effect/admission.rs`) sits outside Ring 0 while `strop_kernel::admission` serves only the workspace symbol/search index.
2. **Verification stack misalignments.** Moving `ui_stdio/` out of `crates/strop` left three dead paths in `crates/strop/Cargo.toml:61-63` while `crates/strop-server/Cargo.toml` has no `mutants` policy — dropping all 13.7k LOC of server/bridge code out of mutation testing (#1138). `models/Tickets.tla` lacks the tape trace validation promised by D-039 when #499 landed (#1144). `architecture.md:196` points Kani target #2 at `strop-terminal-io/src/vt/input.rs` (the FFI encoder) instead of `crates/strop/src/terminal/decode.rs` (the TTY byte decoder), and misses high-value pure-Rust bounded targets (`query/parse`, `strop-bridge`, `strop-git/{conflict,diff}`, `strop-paint/under_line`).
3. **Release-speed bottlenecks turn a cut into a multi-hour serial ordeal without adding safety.**
   - `.github/scripts/mutation_inputs.py:10-25` hashes raw `Cargo.toml`, `Cargo.lock`, `tests/*`, and `"crates/*.rs"` (whose `*` spans `/` in `fnmatchcase`), so a 2-line version bump or single-crate edit invalidates all 17 crates' hosted mutation evidence (#1139).
   - `proofs/claims.json` hashes raw root `manifest:Cargo.toml` and all 16 kernel `.rs` files into every claim, so unrelated root manifest edits trigger `TAU-R003` across all 64 claims and a 330-min recalibration (#1140), while monolithic `StropKernel.lean` forces 6 nightly shards (#1025).
   - `release-local.sh package` synchronously runs `docker compose run --build --rm measure` (`Dockerfile:109-116`), performing an uncached cold `lto = "fat"`, `codegen-units = 1` release rebuild for an unpublished advisory timing report, while `find crates docs -type f -exec touch {} +` forces full workspace recompilation across Compose stages (#1141).
   - Every visual PR conflicts on `docs/specs/decisions.md` (21/80 recent commits), `seed.rs` + `tape.md` + all 21 golden tapes (15–16/80 commits; `SEMANTIC_VERSION` jumped 51 → 65 in ~48 hours), `CHANGELOG.md` (15/80), and two hand-edited `scenarios!` macros (13/80) (#1142).
4. **Multi-host bridge preparation.** `strop-gui/src/startup.rs` and `operand.rs` hardcode WSL probes/messages/path mapping ahead of #421 (SSH) and #1107 (containers/arbitrary command) (#1147), and `strop_bridge::Capability` does not yet negotiate client clipboard read/write or terminal color depth for remote TUI clients (#1148).

**Non-goals:** Changing 0.84.0 scope or release gates; relaxing `AGENTS.md`'s survival rule or blocking-gate doctrine; adding a proved rope store (F8 keeps Ropey with differential tests); multi-client shared sessions (#1103 declined).

## Proof and test obligations

Every Ring-0 addition follows `AGENTS.md` ("Verification"): moved (not copied) into `strop-kernel`, extracted via Charon/Aeneas, proved total in Lean 4 over the extraction with axioms ⊆ `{propext, Classical.choice, Quot.sound}`, audited by `proofs/Audit.lean`, and calibrated by property-breaking mutants in `proofs/mutants.py`.

### Proposed Ring-0 calculi map

| Calculus | Kernel module | Production callers lowered through it | Headline Lean claims | Calibration mutants | Boundary oracle |
|---|---|---|---|---|---|
| Edit & undo spine | `edit`, `history` (#510, #511) | `strop-core/buffer/mutation.rs`, `history.rs` | `EDIT-6..8`, `HIST-1..5` (batch = simultaneous, undo restores bytes, jump = revision text) | apply front-to-back, wrong fork, skip `last_child` | Differential test vs `Vec<u8>` oracle; `history.rs` tests |
| Positions & selections | `anchors`, `selections` (#512, #513, #1145) | `editor/holders.rs`, `strop-core/selection.rs` | `POS-5..10`, `POS-12` (disjoint/sorted/primary-member preserved across moves & remap) | drop col-0 mark delete, drop merge on primary move | Neovim differential (`marks`, `:g`, `gv`, `gi`) |
| Grammar span lowering | `grammar` (#1143) | `strop-grammar/resolve/mod.rs` (`operated`, `select_object`), `editor/visual/mod.rs`, `editor/cursor.rs` (`selection_span`) | Totality; bounds `start <= end <= len`; linewise exact bounds; exclusive-at-col-0 promotion; `Force::Charwise` involution | drop `end < line_end` guard, drop `start_in_indent`, `+1` instead of `cluster_end` | Neovim differential lattice + `preview == execute` |
| Viewport & layout | `viewport`, `layout`, `tabline` (#1145) | `editor/view.rs` (`scroll_window`, `view_place`, `jump_visible`), `panes/layout.rs`, `strop-paint` | Existing `Viewport.*` + `clamp_top` / `line_at` reuse; zero unchecked `+` in `view.rs` | off-by-one clamp in `scroll_window`/`view_place` | Cell-grid goldens + `overflow-checks = true` |
| Scheduler & admission | `tickets` (#1144) | `strop-engine/effect/{table,admission}.rs` | `SCHED-1..4`, `SCHED-13` (unique monotonic ID, one end, `Write` never rejected on scope/shutdown, cancelled stream drops chunks, per-target slot exclusivity) | admit `Read` after `finish`, reject `Write` on `!holds`, accept cancelled chunk, stale `land` clears slot | `effect/loom_tests.rs`; `Tickets.tla` shrunk to liveness |
| Bridge protocol | `bridge` (#514, after #1097/#1099) | `strop-bridge/frames.rs`, `Mirror`, `negotiate`, `strop-gui/grid.rs`, TUI client (#1100) | `BRIDGE-3`, `BRIDGE-5..8` (symmetric handshake, bounded flight count + bytes, client grid == server grid) | exceed byte budget, skip resize full-frame check, ack unknown seq | `models/Bridge.tla` liveness + `validate_trace.py` |

### Right-tool assignment across the verification stack

| Defect class | Right tool | Concrete targets |
|---|---|---|
| Unbounded algebraic & state-machine safety invariants | **Lean 4** (Ring 0) | The 6 calculi above, starting with #1025 (per-module split) |
| Bounded untrusted-input parsers, UTF-8/slice panic-freedom, `u16`/`usize` overflow | **Kani** (#1029) | `editor/input/frontend.rs`, `crates/strop/src/terminal/decode.rs` (NOT `vt/input.rs`), `strop-gui/grid.rs`, `strop-grammar/query/parse/`, `strop-bridge/{codec,cell,clipboard}.rs`, `strop-git/{conflict,diff}.rs`, `strop-paint/geometry/under_line.rs` |
| Multi-threaded lock/atomic/park-unpark interleavings | **Loom** (#1029) | Existing 19 tests + `strop-picker/rank`, `strop-picker-io/worker.rs`, `strop-terminal-io/local.rs`, `strop-server/ui_stdio/session_server/` (displacement gate & #1050 join), `strop-gui/session.rs` (`Supervisor::shut_down`) |
| Async/distributed liveness under fairness | **TLA+ (TLC)** | `Bridge.tla` (wire-log validated), `Detach.tla` (#999 trace-validated), `Tickets.tla` (liveness-only after #1144) |
| Behavioral fidelity & visual rendering | **Neovim differential + goldens + conformance** | `STROP_REQUIRE_NVIM=1`, `strop-view/src/golden/`, `tests/conformance/` |
| Test-suite blind spots | **Mutation testing** (#1138, #1139, #522) | All core crates + `strop-server/ui_stdio`, with narrowed per-crate digests |

## Decision and alternatives

1. **Order of Ring-0 work:** Land **#1025** (per-module Aeneas split) and **#1140** (narrow `proofs/claims.json` inputs) **before** `#510–#514`, `#1143`, and `#1144`. *Alternative:* land `#510–#514` first; rejected because monolithic `StropKernel.lean` already consumes ~10 runner-hours nightly across 6 shards and unrelated `Cargo.toml` edits force 330-min recalibrations.
2. **Release-speed fixes without weakening gates:** Narrow `mutation_inputs.py` digests (#1139) and `claims.json` manifest inputs (#1140) to exact semantic dependencies; extract `size-by-crate.txt` from `release`'s `strop.unstripped` and move cold `measure` out of `release-local.sh package` (#1141); stop blind `touch` per Compose stage (#1141). *Alternative:* skip mutation/proof gates at release; rejected by `AGENTS.md` ("Every lane blocks").
3. **Merge-queue de-serialization (#1142):** Auto-discover conformance scenarios, stop per-PR `CHANGELOG.md` edits (use `changelog-notes.py` at cut), use union merge on `decisions.md`, and propose decoupling painted cells from reducer replay tapes (keeping cell checks in `strop-view/src/golden/` and `tests/conformance/`). *Alternative:* keep current per-PR 21-tape re-recording; rejected as an $O(N^2)$ rebase tax on parallel work.
4. **Unified bridge transports (#1147, #1148):** Introduce a small `Transport` abstraction in `strop-gui` ahead of #421/#1107 and negotiate TUI capabilities (`clipboard_read`/`clipboard_write`, color depth, optional compression if #1098 shows JSON frames exceed the #1099 byte budget). *Alternative:* bolt SSH and container commands onto WSL `startup.rs`; rejected as brittle duplication.

## Compatibility and delivery

No existing keybinding, persisted file format, or bridge wire v2 frame changes under this RFC. Additive bridge capabilities follow D-034. Every outcome is tracked as an independent post-0.84 issue (milestone 0.84.0 is untouched):

- **Foundation 3 (release speed & oracle):** #1138, #1139, #1140, #1141, #1142, and #1029 (updated).
- **Foundation 4 (engine hygiene):** #1146 (alongside #532, #501, #500, #481).
- **Foundation 5 (Ring-0 calculi):** #1025 → #510 → #511 → #513 + #1145 → #512 → #1143 → #1144 → #514.
- **GUI 4 (other hosts):** #1147 (ahead of #421/#1107), #1148 (beside #1100/#1101/#1098).
- **Later:** #961 (root-caused to double `History` `String` copy in `buffer/mutation.rs:321-334`).

## Decision log and as-built notes

- 2026-12-28: Drafted from independent architectural critique of `origin/main` (`ad5d673a3`), tracked by [#1149](https://github.com/stropdev/strop/issues/1149). Awaiting maintainer decisions on:
  1. Adding `strop_kernel::grammar` (#1143) and `strop_kernel::tickets` (#1144) to Foundation 5 after #1025.
  2. Decoupling painted cells from reducer replay tapes (#1142 item 4) vs batching `SEMANTIC_VERSION` bumps.
  3. Moving cold `measure` out of `release-local.sh package` (#1141) and switching to smaller verified release cuts post-0.84.
  4. TUI bridge capability negotiation scope (#1148).
