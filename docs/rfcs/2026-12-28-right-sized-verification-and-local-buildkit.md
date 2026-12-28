---
rfc: 2026-12-28-right-sized-verification-and-local-buildkit
title: Right-size Lean proofs and mutation gates, decouple replay tapes from painted cells, and optimize local Linux BuildKit
status: accepted
implementation: not-started
authors: [Carbon]
created: 2026-12-28
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1170
milestone: 'Carbon 1: Clean-slate trims, fast BuildKit & semantic tapes'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Right-size Lean proofs and mutation gates, decouple replay tapes from painted cells, and optimize local Linux BuildKit

## Problem and observable outcome

Tracking issue: [#1170](https://github.com/stropdev/strop/issues/1170). Delivery tickets:
- **Carbon 1:** [#1171](https://github.com/stropdev/strop/issues/1171) (`strop-gui` & Windows CI removal), [#1173](https://github.com/stropdev/strop/issues/1173) (semantic-only replay tapes), [#1142](https://github.com/stropdev/strop/issues/1142) (merge-queue de-serialization), [#1174](https://github.com/stropdev/strop/issues/1174) (BuildKit cache fix & `mold`), [#1175](https://github.com/stropdev/strop/issues/1175) (evict UI heuristics from `strop-kernel` + narrow mutation gate to 4 crates), [#1025](https://github.com/stropdev/strop/issues/1025) (per-module Lean split), [#1140](https://github.com/stropdev/strop/issues/1140) (decouple `proofs/claims.json` from root `Cargo.toml`), [#952](https://github.com/stropdev/strop/issues/952).
- **Carbon 5:** [#1185](https://github.com/stropdev/strop/issues/1185) (`proptest-state-machine` reducer fuzzing), [#510](https://github.com/stropdev/strop/issues/510)–[#514](https://github.com/stropdev/strop/issues/514), [#1143](https://github.com/stropdev/strop/issues/1143)–[#1145](https://github.com/stropdev/strop/issues/1145), [#1029](https://github.com/stropdev/strop/issues/1029).

Amends legacy 0079 (`2026-11-03-local-linux-release.md`), 0086 (`2026-11-09-verified-foundation.md`), and sections V1–V6 of `2026-12-09-foundation-engine-server-presentation.md` ([#458](https://github.com/stropdev/strop/issues/458)).

**Where verification and build plumbing went overboard in `0.81`–`0.84`:**

1. **Workspace-wide mutation testing burns 16 hosted shards for 5+ hours and tests plumbing instead of state transitions.** Running `cargo-mutants` across `strop-engine` (140k lines, ~1.2 GB test binaries per mutant), `strop-view`, `strop-editor`, `strop-terminal-io`, and I/O wrappers repeatedly hit runner timeouts, `ENOSPC`, and shard failures (`#939`, `#951`, `#952`), blocking releases while missing multi-step state-machine bugs (such as `SelectionSet::set_head` skipping `merge()` in `#1145`).
2. **`strop-kernel` mixes pure data algebra with UI chrome and statistical heuristics.** `tabline.rs` (305 lines of tab label truncation policy) and `indent.rs` (539 lines of 4/5-grid heuristic whitespace voting) live inside the Charon/Aeneas Lean 4 kernel alongside `editmap.rs` and `selections.rs`, and `StropKernel.lean` builds monolithically so every mutant rebuilds the entire proof cone (timing out nightly after 5.5 hours, `#857`), while `proofs/claims.json` invalidates on any root `Cargo.toml` version bump (`#1140`).
3. **Replay tapes (`--log`) couple reducer semantics to painted cells.** `Tape` `Check` nodes store `Vec<Vec<strop_bridge::Run>>` (`docs/specs/tape.md`). `SEMANTIC_VERSION` has climbed to **78**, forcing every PR that changes a statusline hint, color code, or reducer step to re-bless 21 binary-sensitive golden tapes and conflict with every concurrent PR (`#1142`) — even though `strop-view` golden snapshots and `conformance/` *already* pin cell-grid painting!
4. **Local BuildKit intentionally busts its own Cargo cache on every run.** `Dockerfile` executes `find crates docs -type f -exec touch {} +` before `cargo` in `test`, `ssh-pythonfree`, `ssh-bench`, and `release`, forcing Cargo to recompile all 26 workspace crates (~300k lines of Rust) from scratch on every single `docker compose run --build --rm test`, even when one line changed in `crates/strop`.

**Observable outcome.**

- **Lean 4 strictly on core data & protocol algebra:** `tabline.rs` moves to `strop-view` and `indent.rs` moves to `strop-core`; `strop-kernel` proves only algebraic data invariants where bugs corrupt text, undo history, positions, selections, tickets, or wire framing (`#510`–`#514`, `#1143`–`#1145`); Lean extraction splits per module (`#1025`) and decouples from root `Cargo.toml` (`#1140`).
- **4-crate targeted mutation gate + stateful `proptest-state-machine` reducer fuzzing:** blocking mutation testing runs **only** on `strop-kernel` (`strict`), `strop-core` (edit/history/fs-prepare spine, `ratchet`), `strop-grammar` (`ratchet`), and `strop-bridge` (`ratchet`). `strop-engine` is verified by fast, deterministic `proptest-state-machine` transition fuzzing ([#1185](https://github.com/stropdev/strop/issues/1185)) plus the 6,700+ Neovim differential cases.
- **Semantic-only `--log` replay tapes:** `Tape` `Check` nodes verify `Engine::observation()` (revisions, content SHA-256 digests, undo cursor, `SelectionSet`s, mode, registers, pane/tab topology, notice kind) and exact `Effect`/`Call` sequences — **never painted cell grids**. Visual changes in `strop-view` never bump `SEMANTIC_VERSION` or invalidate bug-report tapes.
- **Sub-15-second incremental local Linux/WSL BuildKit runs:** builds stay 100% focused on local Linux/WSL BuildKit (`x86_64-unknown-linux-musl`; zero Windows or macOS CI/release lanes), `find ... -exec touch` and Zig are removed from `Dockerfile`, and `mold` accelerates `test` linking ([#1174](https://github.com/stropdev/strop/issues/1174)).

**Non-goals.** Adding Windows, macOS, or ARM64 CI/release targets; weakening `overflow-checks = true`, `tauten` tier/clean checks, or static-musl ELF checks; making any remaining gate non-blocking (`AGENTS.md`: *every lane that stays blocks*).

## Proof and test obligations

Each verification tool is assigned strictly to the defect class where its signal-to-cost ratio beats every cheaper check:

| Ring / Layer | Defect Class | Authoritative Verification Tool |
|---|---|---|
| Ring 0 (`strop-kernel`) | Off-by-one byte/edit mapping, undo-tree fork corruption, non-disjoint selections, stale ticket admission, bridge frame desync | **Lean 4** over Aeneas extraction (per-module `#1025`, in-Lean mutant calibration) + **`strict` mutation gate** |
| Ring 1 (`strop-core` spine, `strop-grammar`, `strop-bridge`) | Rope/transaction validation, atomic fs-prepare/store rules, Vim motion/operator edge cases, binary wire framing bounds | **`ratchet` mutation gate** (4-crate scope) + **Neovim differential oracle** (`strop-grammar`) + **Kani** bounded codecs ([#1029](https://github.com/stropdev/strop/issues/1029)) |
| Ring 2 (`strop-engine` `World` + reducers) | Multi-step cross-feature state interactions, multi-cursor + undo + wrap + async cancellation interleavings | **`proptest-state-machine`** stateful fuzzing ([#1185](https://github.com/stropdev/strop/issues/1185)) + black-box L1/L2 behaviour tests + semantic `--log` tape replay |
| Ring 3 (`strop-view` & `crates/strop` TUI) | Cell layout, soft-wrap painting, ANSI/kitty escape decoding, local vs `strop-bridge` parity | **`strop-view` golden cell snapshots** + **4-driver `conformance/` PTY/bridge suite** |
| Ring 4 (`strop-server` & `strop-host`) | Cancel-vs-complete races, pipe backpressure deadlock, `Detach` takeover, real `sshd`/`git`/LSP integration | **Loom** concurrency harnesses + **`Bridge.tla` / `Detach.tla` trace validation** + `ssh-pythonfree` Compose gate |

| ID | Invariant | Held by |
|---|---|---|
| `VERIF-1` | `strop-kernel` contains only pure data and protocol algebra modules (`admission`, `boundary`, `cache`, `coverage`, `editmap`, `excerpt`, `generation`, `intervals`, `layout`, `lines`, `rank`, `selections`, `viewport`, plus `history`, `positions`, `grammar`, `tickets`, `bridge` as `#510`–`#514` / `#1143`–`#1144` land); zero UI chrome or heuristic voting modules | `gate`: `proofs/Audit.lean` and [#1175](https://github.com/stropdev/strop/issues/1175) |
| `VERIF-2` | `[package.metadata.tauten] mutants` is enabled strictly on `strop-kernel` (`strict`), `strop-core` (`ratchet`, scoped to `buffer/`, `history/`, `fs/`), `strop-grammar` (`ratchet`), and `strop-bridge` (`ratchet`), and completes in `< 20 min` on CI | `gate`: `.github/workflows/mutants.yml` ([#1175](https://github.com/stropdev/strop/issues/1175)) |
| `TAPE-SEM-1` | Changing a theme colour, statusline separator, or `strop-view` rendering span without altering `Engine::observation()` or emitted `Effect`/`Call` records requires zero `SEMANTIC_VERSION` bump and passes `strop replay` over all golden tapes | `test`: `crates/strop/tests/tapes.rs::view_only_change_preserves_tape_replay` ([#1173](https://github.com/stropdev/strop/issues/1173)) |
| `BUILD-1` | Incremental `docker compose run --build --rm test` after editing a leaf file recompiles only the affected crate cone in `/cache/target`, and `release` produces a stripped static musl binary with zero `NEEDED` dynamic libraries | `gate`: `Dockerfile` `test` and `release` stages ([#1174](https://github.com/stropdev/strop/issues/1174)) |

## Decision and alternatives

### D1. Evicting UI heuristics from `strop-kernel` and splitting Lean per module

1. **Evict `tabline.rs` and `indent.rs` ([#1175](https://github.com/stropdev/strop/issues/1175)):**
   - `crates/strop-kernel/src/tabline.rs` moves to `crates/strop-view/src/tabline_fit.rs`; `proofs/Kernel/Tabline.lean` is deleted and replaced by a fast `proptest` asserting current-tab visibility and `<= columns` width in `< 5 ms`.
   - `crates/strop-kernel/src/indent.rs` moves to `crates/strop-core/src/indent.rs`; `proofs/Kernel/Indent.lean` is deleted and replaced by property + sample-file unit tests.
2. **Per-module Lean compilation and narrow claim digests ([#1025](https://github.com/stropdev/strop/issues/1025), [#1140](https://github.com/stropdev/strop/issues/1140)):**
   - Extract and check Lean theorems per kernel module so modifying or mutating `selections.rs` rebuilds only `Kernel/Selections.lean`, not `Editmap.lean` or `Intervals.lean`.
   - Narrow `proofs/claims.json` `check_inputs` to `crates/strop-kernel/**` and `proofs/**` so bumping workspace version in root `Cargo.toml` at release time never invalidates recorded proof claims.

### D2. Narrowing mutation testing to 4 crates + stateful `proptest-state-machine` fuzzing

1. **4-crate mutation boundary ([#1175](https://github.com/stropdev/strop/issues/1175)):**
   - Remove `mutants = "ratchet"` from `strop-engine`, `strop-view`, `strop-editor`, `strop-terminal-io` (deleted), `strop-fs-io`, `strop-git`, `strop-git-io`, `strop-lsp`, `strop-lsp-io`, `strop-syntax`, `strop-trace`, `strop-trace-io`, and `strop-workspace`.
   - Keep blocking PR (`--changed`) and nightly whole-crate mutation gates on `strop-kernel`, `strop-core` (edit/history/fs-prepare), `strop-grammar`, and `strop-bridge` — cutting nightly mutation cost by **>85%** while keeping 100% mutation discipline on the data, grammar, and wire-protocol core.
2. **Stateful reducer property fuzzing ([#1185](https://github.com/stropdev/strop/issues/1185)):**
   - `crates/strop-engine/tests/state_machine.rs` models a `ReferenceWorld` and drives `Engine::apply` across generated sequences of 50–200 mixed transitions (text edits, multi-cursor splits/merges, visual block operations, `u`/`Ctrl-R` undo-tree forks, `:set wrap` toggles, AST object motions, window splits/closes, and interleaved out-of-order `Completion` deliveries and ticket cancellations).
   - After *every* step, asserts: UTF-8 char boundary validity of every cursor/anchor, `SelectionSet` sorted & disjoint (`POS-10`), `SyntaxTree` revision == `BufferRevision` (`< 2 MiB`), `preview == execute` on sampled operator-motions, undo→redo identity, and panic-free `Engine::view()`.

### D3. Semantic-only `--log` replay tapes ([#1173](https://github.com/stropdev/strop/issues/1173))

`docs/specs/tape.md` is amended as follows:
- `Action::Frame { columns, rows }` is replaced by `Action::Viewport { columns, rows }` recorded only when terminal geometry changes (startup and `Resize`).
- `Node::Check` records `SemanticCheck` (derived from `Engine::observation()`):
  - per-document `(DocumentId, BufferRevision, content_sha256, undo_len, undo_cursor)`
  - per-pane `(PaneId, DocumentId, SelectionSet, view_top)` and tab topology
  - `(Mode, RegistersDigest, ActiveNoticeKind, should_quit)`
- `Vec<Vec<strop_bridge::Run>>` painted cell observations and `FrameDraw` replay callbacks are deleted from `strop-trace` and `strop-server::recording`.
- Result: bug-report `--log` tapes shrink dramatically, never record rendered screen cells, and survive every `strop-view` visual/theme/layout iteration untouched. Visual regressions remain 100% gated by `strop-view` golden tests and the 4-driver `conformance/` suite.

### D4. Fast local Linux/WSL BuildKit builds ([#1174](https://github.com/stropdev/strop/issues/1174))

1. **Local Linux/WSL BuildKit only:** `Dockerfile` and `docker-compose.yml` target `x86_64-unknown-linux-musl` exclusively. `windows-gui` CI, `gui-release.yml`, and Zig installation layers are deleted.
2. **Stop busting Cargo's cache in `Dockerfile`:** Remove `find crates docs -type f -exec touch {} +` from every `Dockerfile` stage. Instead, scope the BuildKit cache mount id by target stage (`id=strop-test-v2`, `id=strop-release-v2`) and let Cargo's content/fingerprint tracking recompile only dirty workspace crates (if multiple worktrees build concurrently on one host, pass `ARG CACHE_NS=default` or rely on Cargo's `CARGO_BUILD_DEP_INFO_BASEDIR=.` relative-path fingerprints rather than touching every source file!).
3. **Fast linking with `mold`:** Install Alpine's `mold` package in `toolchain` and set `RUSTFLAGS="-C link-arg=-fuse-ld=mold"` for `test` / `dev` lanes (keeping standard static-musl LTO linking and `readelf -d` zero-`NEEDED` verification on the `release` stage).

### Alternatives considered

- **Keep workspace-wide mutation testing and buy/shard more runners.** Rejected: mutating 140k lines of UI/reducer glue has poor defect yield per compute-hour compared to `proptest-state-machine` transition fuzzing, and multi-hour shard pipelines slow down release qualification.
- **Keep cell grids on tapes behind a second `PAINT_VERSION` number (`#1096`).** Previously rejected because skipping cell checks on older golden tapes silently disables visual checking anyway; removing cells from tapes completely and letting `strop-view` goldens + `conformance/` own visual checking gives each tool one clear job.

## Compatibility and delivery

1. **Carbon 1, immediate pickup:** [#1171](https://github.com/stropdev/strop/issues/1171) (retire `strop-gui`), [#1174](https://github.com/stropdev/strop/issues/1174) (fix `Dockerfile` cache busting + `mold`), [#1173](https://github.com/stropdev/strop/issues/1173) + [#1142](https://github.com/stropdev/strop/issues/1142) (semantic-only tapes & merge-queue unblocking), [#1175](https://github.com/stropdev/strop/issues/1175) (evict `tabline.rs`/`indent.rs` + narrow mutation gate to 4 crates), and [#1025](https://github.com/stropdev/strop/issues/1025) + [#1140](https://github.com/stropdev/strop/issues/1140) (per-module Lean + narrow claim inputs).
2. **Carbon 5:** [#1185](https://github.com/stropdev/strop/issues/1185) (`proptest-state-machine` over `World` + independent reducers), [#510](https://github.com/stropdev/strop/issues/510)–[#514](https://github.com/stropdev/strop/issues/514) and [#1143](https://github.com/stropdev/strop/issues/1143)–[#1145](https://github.com/stropdev/strop/issues/1145) (complete Ring-0 core data & protocol algebra proofs), and [#1029](https://github.com/stropdev/strop/issues/1029) (Kani/Loom harnesses).

## Decision log and as-built notes

- 2026-12-28: accepted by the maintainer for immediate execution starting in Carbon 1 right after `v0.84.0` ships. Closes `#522`, `#529`, `#552`, `#934`, `#939`, `#1138`, `#305`, and `#589`.
