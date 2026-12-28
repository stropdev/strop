---
rfc: 2026-12-28-workspace-consolidation-and-reducer-architecture
title: Collapse the crate graph to 14 architectural boundaries and split Editor into World and feature reducers
status: accepted
implementation: not-started
authors: [Carbon]
created: 2026-12-28
updated: 2026-12-28
issue: https://github.com/stropdev/strop/issues/1165
milestone: 'Carbon 2: 14-crate workspace & World feature reducers'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Collapse the crate graph to 14 architectural boundaries and split `Editor` into `World` and feature reducers

## Problem and observable outcome

Tracking issue: [#1165](https://github.com/stropdev/strop/issues/1165). Delivery tickets: [#1176](https://github.com/stropdev/strop/issues/1176), [#1177](https://github.com/stropdev/strop/issues/1177), [#500](https://github.com/stropdev/strop/issues/500), [#501](https://github.com/stropdev/strop/issues/501), [#1146](https://github.com/stropdev/strop/issues/1146), [#481](https://github.com/stropdev/strop/issues/481). This RFC amends [Rebuild strop as engine, server and presentation on tauten's tiers](2026-12-09-foundation-engine-server-presentation.md) ([#458](https://github.com/stropdev/strop/issues/458)), preserving the three-part **engine / server / presentation** architecture while repealing Decision 3's twin-crate proliferation ([#532](https://github.com/stropdev/strop/issues/532), closed) and unblocking `strop-engine`'s purity gate without prematurely deleting `strop-remote` ([#423](https://github.com/stropdev/strop/issues/423), closed).

**What an engineer or build sees today.** At `0.84.0`, the repository spans 27 Cargo manifests (`26` workspace members plus `crates/strop-gui`):

1. **Micro-crate and twin-crate ceremony.** `strop-rope-edit` is 39 lines; `strop-fs` is 307 lines; `strop-paint` (5,702 lines) mirrors types between `strop-engine` and `strop-view` solely because `strop-view` could not depend on `strop-engine` while holding engine `[dev-dependencies]`; and seven separate `*-io` twin crates (`strop-core-io`, `strop-trace-io`, `strop-fs-io`, `strop-git-io`, `strop-lsp-io`, `strop-picker-io`, `strop-terminal-io`) duplicate manifest, tier, baseline, and port-wiring boilerplate even though `strop-server` is their sole permitted consumer.
2. **An artificial deadlock between engine purity and remote editing.** Putting `strop-engine` onto `[workspace.metadata.strop.gate] clean` ([#500](https://github.com/stropdev/strop/issues/500)) previously waited on deleting `strop-remote` ([#423](https://github.com/stropdev/strop/issues/423)). Deleting `strop-remote` before an alternative works everywhere would remove agentless SSH/SFTP editing on non-`x86_64` or unmanaged remote hosts.
3. **A 39-module cycle inside `strop-engine`.** While outer crates were split into 27 manifests, `strop-engine` remains 140,614 lines with 39 mutually dependent modules under `crates/strop-engine/src/editor/` and ~150 `impl Editor` blocks calling one another across feature boundaries (`picker` calling `lsp`, `git` calling `picker`, `ex` mutating every sub-state directly). Moving fields into sub-structs alone does not break the cycle as long as feature handlers still take `&mut Editor` or call sibling reducers directly.

**Observable outcome.**

- After [Carbon 1](2026-12-28-drop-zig-and-embedded-terminal.md) removes `strop-gui`, `strop-terminal`, and `strop-terminal-io`, Carbon 2 collapses the remaining 24 manifests to **14 true architectural crates** across eight linear `tauten` layers.
- All six remaining `*-io` crates merge into one `strop-host` (`tier = "edge"`, `layer = "host"`) crate that depends only on `foundation` and `services` pure crates — never on `strop-engine` or `strop-view` — so Cargo compiles all OS, `libgit2`, `ignore`, filesystem, and subprocess code **in parallel** with `strop-engine`.
- `strop-remote` stays intact in `layer = "host"` behind a pure `RemotePort` (`Effect::Remote` / `Completion::Remote`), allowing `strop-engine` to drop `strop-remote` from its `Cargo.toml` and join `clean` immediately.
- Inside `strop-engine`, `Editor` is replaced by a disjoint `World` data store plus eight independent feature reducers that cannot import or call one another; `.github/scripts/engine-ratchets.py` ratchets the largest module cycle in `strop-engine` from `39` down to `1`.

**Non-goals.** Weakening `tauten` tier or layer enforcement; re-introducing ambient I/O into `strop-engine`; changing user-facing Vim bindings; deleting `strop-remote`.

## Proof and test obligations

Nothing in this RFC changes the mathematical statements in `strop-kernel`. Every invariant of the architecture is mechanically enforced by `tauten`, `gate-levels.py`, `edit-gate.py`, and `engine-ratchets.py`:

| ID | Invariant | Held by |
|---|---|---|
| `ARCH-1` | Every crate declares a `tauten` tier and layer; dependencies point strictly downward through `layers` and `tiers` | `gate`: `cargo tauten check` (`TAU-T001`, `TAU-T002`, `TAU-T004`) and `.github/scripts/gate-levels.py` |
| `ARCH-2` | A document's `ropey::Rope` is mutated only inside `strop_core::buffer::rope_edit` called from `Buffer::replace_validated` (`EDIT-1`) | `gate`: `[[workspace.metadata.tauten.ban]]` on `Rope::insert` / `Rope::remove` + `.github/scripts/edit-gate.py` |
| `ARCH-3` | `strop-engine` and `strop-view` have `tier = "core"` and zero blocking `tauten` baseline entries (no file, socket, process, clock, thread, or global access) | `gate`: `strop-engine` and `strop-view` in `[workspace.metadata.strop.gate] clean` ([#500](https://github.com/stropdev/strop/issues/500)) |
| `ARCH-4` | `strop-host` and `strop-remote` (`tier = "edge"`, `layer = "host"`) do not depend on `strop-engine` or `strop-view`, and `strop-engine` cannot depend on them | `gate`: `TAU-T002` (`core -> edge` forbidden), `TAU-T004` (`engine`/`view` precede `host`), and `gate-levels.py` `closed` list |
| `ARCH-5` | No feature reducer module in `strop-engine` imports a sibling feature reducer module; the largest module cycle in `strop-engine` is `1` | `gate`: `.github/scripts/engine-ratchets.py` (`max_cycle == 1`, `impl_editor_blocks == 0`) |
| `ARCH-6` | Presentation (`crates/strop`) depends on no workspace crate outside `["strop-server", "strop-bridge"]` | `gate`: `gate-levels.py` `presentation` / `edge_deps` check |
| `ARCH-7` | Every black-box engine behaviour test, Neovim differential corpus case, `strop-view` golden, and `ssh-pythonfree` remote journey passes unchanged across the consolidation | `test`: `docker compose run --build --rm test` and `ssh-pythonfree` |

## Decision and alternatives

### D1. The 14-crate workspace and parallel compile DAG

`[workspace.metadata.tauten]` declares eight linear layers:

```toml
[workspace.metadata.tauten]
layers = ["kernel", "foundation", "services", "engine", "view", "host", "server", "presentation"]
```

```
                         ┌──────────────────┐
   presentation (edge)   │  strop (editor)  │
                         └───────┬──┬───────┘
                                 │  │
                         ┌───────▼──┼───────────┐
   server (edge)         │     strop-server     │
                         └──┬───────┬────────┬──┘
                            │       │        │
              ┌─────────────▼─┐     │   ┌────▼─────────────────────────┐
   view       │  strop-view   │     │   │  strop-host    strop-remote  │  host (edge)
   (core)     └───────┬───────┘     │   └──────┬───────────────┬───────┘  [compiles in
                      │             │          │               │           parallel with
              ┌───────▼───────┐     │          │               │           engine & view]
   engine     │ strop-engine  │◄────┘          │               │
   (core)     └───┬───────┬───┘                │               │
                  │       │                    │               │
                  │   ┌───▼────────────────────▼───────────────▼───┐
   services       │   │   strop-git     strop-lsp    strop-picker  │
   (core)         │   └────────────────────┬───────────────────────┘
                  │                        │
              ┌───▼────────────────────────▼───────────────────────┐
   foundation │  strop-core  strop-grammar  strop-syntax           │
   (core)     │  strop-bridge                                      │
              └────────────────────────┬───────────────────────────┘
                                       │
                               ┌───────▼────────┐
   kernel (kernel, no_std)     │  strop-kernel  │
                               └────────────────┘
```

**Disposition of every crate from `0.84.0` (27 → 14):**

| Target crate | Tier / Layer | Owns (and folded crates) |
|---|---|---|
| `strop-kernel` | `kernel` / `kernel` | Pure `no_std` verified data and protocol algebra ([RFC: Right-sized verification](2026-12-28-right-sized-verification-and-local-buildkit.md) evicts `tabline.rs` and `indent.rs`). |
| `strop-core` | `core` / `foundation` | `Buffer`, revisions, undo history, selections, layout, indent detection; **folds** `strop-rope-edit` (`buffer::rope_edit`), `strop-workspace` (`workspace`), `strop-fs` pure types (`fs`), and `strop-trace` pure model (`trace`). |
| `strop-grammar` | `core` / `foundation` | Pure Vim + surround + selection-command + AST-object key/motion/operator resolver and keymap tables. |
| `strop-syntax` | `core` / `foundation` | Incremental tree-sitter parsers, highlight & text-object queries, and the Wasm grammar host ([RFC: Extensibility](2026-12-28-multifile-review-config-and-extensibility.md)). |
| `strop-bridge` | `core` / `foundation` | Portable binary styled-span wire protocol v3, `Frames`, `Mirror`, `negotiate`, and wire-log schema ([RFC: TUI-first bridge](2026-12-28-tui-first-presentation-and-binary-span-bridge.md)). Zero editor dependencies. |
| `strop-git` | `core` / `services` | Pure Git status, diff, hunk, blame, and history data models & patch algebra. |
| `strop-lsp` | `core` / `services` | Pure LSP protocol models, `languages.toml` schema (including external `formatter`), completion/diagnostic types. |
| `strop-picker` | `core` / `services` | Pure filter/query grammar, `nucleo` fuzzy scoring, and collection/excerpt models. |
| `strop-engine` | `core` / `engine` | Deterministic `World` + independent feature reducers (`Engine::apply`, `Engine::view`, `Engine::observation`), exporting immutable `strop_engine::view::View`. Zero I/O, clock, process, or thread dependencies. |
| `strop-view` | `core` / `view` | **Folds** `strop-paint`; pure soft-wrap layout (`WrapLayout`) and styled-span / cell projection (`paint(&View) -> StyledFrame`). |
| `strop-host` | `edge` / `host` | **Folds** `strop-core-io`, `strop-trace-io`, `strop-fs-io`, `strop-git-io`, `strop-lsp-io`, and `strop-picker-io` (`host::{process, trace, fs, git, lsp, picker}`). Depends only on `foundation` and `services`. |
| `strop-remote` | `edge` / `host` | Retained agentless OpenSSH / SFTP adapter behind `RemotePort`, depending only on `strop-core` and `strop-host::process`. |
| `strop-server` | `edge` / `server` | `Session`, `Scheduler`, ticket table, worker pool wiring `strop-engine` + `strop-view` + `strop-host` + `strop-remote` + `strop-bridge`, `--ui-stdio`, `session serve`, `ctl` socket, headless, and replay. |
| `strop` (`strop-editor`) | `edge` / `presentation` | Pure-Rust TUI binary: raw terminal I/O, kitty escape decoder, `Ctrl-Z` job control, direct local `Session` driver, remote/attached `strop-bridge` TUI client, and `strop ctl` CLI. (Retired: `strop-gui`, `strop-terminal`, `strop-terminal-io`.) |

**Why `strop-host` sits at `layer = "host"` after `view` while depending only on `foundation` and `services`.**
`tauten` enforces two orthogonal rules: `TAU-T002` forbids `core` crates from depending on `edge` crates, and `TAU-T004` forbids any crate from depending on a later layer. Placing `host` after `view` makes `strop-engine -> strop-host` illegal under *both* rules, while listing `closed = { strop-host = ["strop-core", "strop-kernel", "strop-git", "strop-lsp", "strop-picker"], strop-remote = ["strop-core", "strop-host"] }` in `[workspace.metadata.strop.gate]` prevents `strop-host` and `strop-remote` from depending on `strop-engine` or `strop-view`. Cargo schedules crate compilation by `Cargo.toml` edges, not metadata list order, so `strop-host` (`libgit2`, `ignore`, `rustix`) compiles concurrently with `strop-engine` and `strop-view`.

### D2. Isolating `strop-remote` behind `RemotePort` instead of premature deletion

`strop-core::workspace` retains `ResourceLocation::{Local, Ssh}` and pure remote request/receipt value types (`strop_core::remote_model`). All OpenSSH `ControlMaster`, SFTP, and remote `rg`/`git`/LSP transport execution stays in `strop-remote`, invoked exclusively by `strop-server`'s `Scheduler` when `strop-engine` emits `Effect::Remote(RemoteOp)`.

This breaks the old dependency cycle between Foundation 4 and remote SSH:
- `strop-engine` removes `strop-remote` from `crates/strop-engine/Cargo.toml` in [#1177](https://github.com/stropdev/strop/issues/1177).
- `Editor::async_pending` checks the unified `TicketTable` alone (`remote` operations are ordinary tickets in `TicketSlots`).
- `strop-engine` joins `[workspace.metadata.strop.gate] clean` in [#500](https://github.com/stropdev/strop/issues/500) without losing agentless SSH/SFTP editing on hosts where `strop` is not installed.

### D3. Untangling `strop-engine`: `World` + independent feature reducers

Moving fields off `Editor` without changing method receivers leaves 39 modules mutually recursive through `&mut Editor`. Instead, `strop-engine` separates **shared state (`World`)**, **feature reducers**, and **top-level dispatch (`Engine`)**:

```rust
// crates/strop-engine/src/world/mod.rs
pub struct World {
    pub docs: Documents,          // generational buffers, revisions, transactions, undo trees
    pub panes: Panes,             // nested split tree, stable PaneId, viewports, SelectionSets
    pub tabs: Tabs,               // tab pages over shared Documents
    pub places: Places,           // position-holder registry, marks (m{a-zA-Z}), jump list, change list
    pub registers: Registers,     // yank/delete/macro/search/clipboard registers
    pub status: Status,           // typed Notice, feedback hints, command-line prompt state
    pub tickets: TicketSlots,     // pure ticket IDs and per-target revision admission state
    pub config: Config,           // pure immutable/reloaded editor settings and [keys] tables
    pub mode: Mode,               // Normal, Visual(Kind), Insert, Command, OperatorPending
    pub cwd: PathBuf,             // logical working directory supplied at seed/cd
}
```

`World` owns data invariants (`World::transact`, `World::remap_holders`, `World::switch_document`, `World::set_notice`) and knows **nothing** about pickers, Git views, language servers, completions, directory buffers, or shell filters.

Each feature lives in its own private reducer module under `crates/strop-engine/src/reducers/` with private internal submodules and one public reducer struct:

1. `reducers::editing` (`InsertState`, `RepeatState`, normal/visual/operator execution, surround, `gq`)
2. `reducers::picker` (`PickerState`, fuzzy finder, retained project search, symbol/buffer lists)
3. `reducers::collect` (`CollectionState`, unified multi-file refactoring & review buffers)
4. `reducers::git` (`GitState`, status/stage/commit/blame/hunk/log buffers)
5. `reducers::lsp` (`LspState`, diagnostics, hover, goto-definition, formatting, rename)
6. `reducers::completion` (`CompletionState`, nonblocking completion & snippet tabstops)
7. `reducers::files` (`FileState`, open/save cohorts, directory buffers, external-change notifications, recovery)
8. `reducers::shell` (`ShellState`, `:!cmd` scratch output buffers, `:r !cmd` and `!` range filters)

**The acyclic reducer law:**

```rust
pub struct StepOut {
    pub effects: Vec<Effect>,     // external work for strop-server's Scheduler
    pub intents: Vec<Intent>,     // cross-feature transitions handled by Engine::dispatch
    pub host: HostOutputs,        // title, clipboard, cursor_style, mouse_capture, suspend, quit
}

pub enum Intent {
    OpenLocation { target: ResourceLocation, placement: OpenPlacement, line_col: Option<(usize, usize)> },
    PopulateCollection { title: String, excerpts: Vec<ExcerptSeed>, editable: bool },
    RequestLspDocumentSync { doc: DocumentId },
    RefreshGitSnapshot,
    EnterMode(Mode),
}
```

A feature reducer signature is `fn apply(&mut self, world: &mut World, input: FeatureInput, tick: Tick, out: &mut StepOut)`. When `PickerReducer` accepts a selected hit, it pushes `Intent::OpenLocation { .. }` onto `out.intents`; `Engine::apply` drains `out.intents` in bounded FIFO order (depth cap `4`, `debug_assert`ed against cycles) and routes each intent to its owning reducer. No reducer module may `use crate::reducers::<other>`.

### Alternatives considered

- **Keep 27+ crates and finish `#532` as originally written.** Rejected: 7 `*-io` crates and micro-crates (`strop-rope-edit` at 39 lines, `strop-fs` at 307 lines) add Cargo metadata, baseline, and cross-crate visibility overhead without creating new trust boundaries beyond `core` vs `edge`.
- **Fold `*-io` adapters directly into `strop-server` instead of `strop-host`.** Rejected: `strop-server` depends on `strop-engine` (140k lines) and `strop-view` (27k lines). Putting `libgit2`, `ignore`, and LSP/FS workers directly in `strop-server` would serialize their compilation behind `strop-engine`. `strop-host` preserves parallel compilation while collapsing 6 manifests to 1.
- **Delete `strop-remote` now (`#423`) to unblock `#500`.** Rejected by maintainer directive: `RemotePort` unblocks `#500` with ~150 lines of port types while preserving agentless SSH/SFTP editing.
- **Keep `Editor` as one struct and only move fields to sub-structs.** Rejected: as long as feature handlers take `&mut Editor`, any handler can call any other handler, keeping the 39-module cycle intact.

## Compatibility and delivery

keys, persisted session files, user configuration, and existing local and `ssh://` workflows are unchanged.

**Migration sequence (Carbon 2, after Carbon 1 removes `strop-gui` and `strop-terminal*`):**

1. **Engine hygiene ([#1146](https://github.com/stropdev/strop/issues/1146)):** fix swapped `StaleRevision` fields in `commit_snapshot`, remove duplicate `admit_replacements`, and split over-ceiling files before moving modules.
2. **Foundation & view consolidation ([#1176](https://github.com/stropdev/strop/issues/1176)):** fold `strop-rope-edit`, `strop-workspace`, pure `strop-fs`, and pure `strop-trace` into `strop-core`; move `View` types to `strop-engine::view` and fold `strop-paint` into `strop-view`. Delete the 5 merged crate directories in the same PRs.
3. **`strop-host` & `RemotePort` ([#1177](https://github.com/stropdev/strop/issues/1177)):** merge the 6 `*-io` crates into `crates/strop-host`; place `strop-remote` behind `RemotePort`; drop all `*-io` and `strop-remote` dependencies from `strop-engine`.
4. **`strop-engine` joins `clean` ([#500](https://github.com/stropdev/strop/issues/500)):** finish moving config, persistence, shell, and clock authority behind ports; add `strop-engine` to `[workspace.metadata.strop.gate] clean`.
5. **`World` + independent feature reducers ([#501](https://github.com/stropdev/strop/issues/501), [#481](https://github.com/stropdev/strop/issues/481)):** extract `World`, convert each of the 8 reducer families onto `(&mut World, &mut StepOut)`, delete `Editor`, tighten `engine-ratchets.py` to `max_cycle = 1`, and enable `#![deny(unreachable_pub)]` across every crate.

## Decision log and as-built notes

- 2026-12-28: accepted by the maintainer as part of the post-`0.84.0` clean-slate architecture. Amends `2026-12-09-foundation-engine-server-presentation.md` (#458); closes `#532` and `#423` in favor of `#1176`, `#1177`, `#500`, and `#501`.
