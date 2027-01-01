# AGENTS.md — working rules for strop

Strop is a modal text editor in Rust. The [vision and design contract](docs/rfcs/2026-08-31-vision-and-design.md)
and the accepted [RFCs](docs/rfcs/README.md) govern the editor. Numeric citations below are
legacy IDs in that registry. These rules govern any agent or human working in this repo.

What a component must do today is in its [spec](docs/specs/README.md): interface, rules,
invariants and the check that holds each one. Read the spec before changing a component it
covers, change the spec first when the contract changes, and record a design choice as one
line in the [decision log](docs/specs/decisions.md). An RFC says why; a spec says what.

## Doctrine (never trade these away)

1. **Fidelity**: the vim grammar is the product. Deviations are bugs, and bugs are found
   by the differential harness (0001 §5.10), not by vibes. One stated exception: search
   patterns keep Vim's syntax but are matched by Rust's regex engine, for speed.
   Back-references in a pattern are refused, and the listed divergences in `strop compat`
   (empty-first alternatives, the Unicode word class, Unicode case folding) are the whole
   of that exception. On `v0.85.4` `HEAD`, surround still sits on `ms`/`mr`/`md` and
   marks on `gm{a-z}` (Visual `s` is `Change`); accepted RFC
   [`2026-12-31-editing-grammar-completion-and-pruning.md`](docs/rfcs/2026-12-31-editing-grammar-completion-and-pruning.md)
   (`0.86-M2`, `#1102`, `#347`, `#353`) returns marks to `m{a-zA-Z}`, moves surround to
   prefix-free `ys`/`yss`/`cs`/`ds`/Visual `S`, and lands Visual `s` (select regex
   matches inside selection). Any difference from Neovim outside the listed exceptions
   in `strop compat` is a bug.
2. **The preview cannot lie**: preview and execute consume the same pure resolver in
   `strop-grammar`. Never special-case the preview.
3. **Async invariant**: input→render never crosses an `await`. Data sources (rg, git,
   LSP) are jobs posting onto the event loop. No exceptions, no "temporary" blocking
   call in the input path.
4. **Everything is a real buffer.** No widget that forgets how to be a text editor.
5. **Zero-config single static binary.** No required setup, no openssl in the tree
   (rustls-only rule — a dependency dragging in openssl is a bug, and `[dependencies_policy]`
   in `tauten.toml` fails the gate), `git2` with
   `default-features = false` (0002 §2.3).

## Code quality

- **Refactor aggressively.** Big refactorings are welcome when they raise quality —
   rename, split, delete, restructure. Never leave shims, aliases, deprecated paths, or
   "old way / new way" pairs behind: migrate every caller, delete the old code, same
   change.
- **File size and complexity discipline.** ~750 non-blank, non-comment
   production SLOC is the ceiling for a source file (inline `#[cfg(test)]`
   modules, doc comments, and blank lines are excluded — enforced by
   `MAX_PROD_FILE_SLOC` in `.github/scripts/engine-ratchets.py`), unless the
   file is a well-established single-pattern artifact (a generated table, a
   keymap listing). Past the ceiling, split by responsibility — one component,
   one directory, files by concern. Never punish clean flat match tables or
   inline unit tests for raw line count; instead watch **cognitive complexity
   and nesting depth** — an if-chain whose branch order is load-bearing or a
   deeply nested control-flow knot is over the limit regardless of line count;
   compute typed owners as data instead (see `editor/dispatch.rs`).
   Readability is the test, not a raw line number.
- **Boring > clever.** No needless abstractions, no speculative generality, no
   dependency for a twenty-line function. Delete weightless code.
- **Fix sources, not symptoms.** No warning suppression, no special-cased inputs, no
   swallowed errors. If an invariant is load-bearing, `debug_assert` it.

## Testing

- Coverage is by contract, not percentage: every observable behavior a user can hit has
   a test; every dispatchable keybinding renders in `?` (0003 §5.7); every motion in the
   corpora diffs clean against nvim.
- Test behavior, boundaries, invariants — not plumbing, not source text, not incidental
   defaults. Deterministic and hermetic: no network, no real `$HOME`, no wall-clock
   sleeps. The [e2e harness RFC](docs/rfcs/2026-09-01-e2e-harness.md) defines the tiers.
- Golden cell-grid snapshots via `TestBackend` for anything visual; state assertions for
   anything grammatical.

## Code structure

- **File size is a design signal.** ~400 production SLOC is healthy, `750`
  non-test production SLOC is the enforced ceiling (`MAX_PROD_FILE_SLOC` in
  `.github/scripts/engine-ratchets.py`); past that split by responsibility
  (helix's `commands.rs` and zed's crates are the cautionary tales). Inline
  `#[cfg(test)]` blocks do not count against the ceiling, though very large
  test suites still split cleanly into `tests/` submodules by concern. An
  editor subsystem file that grows past the ceiling becomes a directory of
  modules by concern — `editor/normal/{mod,dispatch,operators,ex}.rs`, not
  `editor/normal.rs` at 1.5K. When a pattern's structure is unclear,
  research how helix/zed/neovim structure the equivalent before inventing one.
- After landing a feature that pushed a file past the ceiling, the
  follow-up split is part of the same change — not someday.

- **Effect budgets, persisted schemas, and gate levels are checked.** `tauten.toml`
  declares every crate's compiler-checked effect budget (`effects = [...]`),
  protocol checks (`deny_extern_c_unwind = true`), and persisted root ADTs, and
  `tauten-persisted.lock` locks the transitive serialized schema of every
  `#[tauten::persisted]` root. `.github/scripts/tauten-gate.sh` runs
  `cargo-tauten check` inside `ghcr.io/tauten-dev/tauten-cli:v2.11.1`: fix any
  new finding at the source rather than widening a budget. When a persisted type
  intentionally changes (with a semantic/protocol version bump), refresh the lock
  with `cargo-tauten persisted --record` in `tauten-cli:v2.11.1`.
- **No ambient I/O; ratchets only shrink (#1198).** A clock, file, program or
  variable is reached through `strop_host::cap::HostCaps`, passed down from
  `main`: `caps.files.read(..)`, never `std::fs::read(..)`. An ambient call is a
  build error outside `strop_host::cap::files`, `rustix` and Unix sockets
  included. `tauten-structure-ratchet.toml` lists the types and panics over
  budget. New code never adds an entry; a change that improves one runs
  `cargo-tauten structure --write-ratchet`. A type that crosses serde carries `#[tauten::persisted]`, or has an audited line in
  `tauten.toml` `exempt_types`.
- **Reach for the `tauten` primitive, not the plain std pattern** (from
  `cargo-tauten init --agent-guide`; `strop-kernel` stays dependency-free):

  | When you are writing... | Reach for | Enforced by |
  |---|---|---|
  | File, clock or subprocess I/O | `HostCaps::{files, clock, wall_clock, programs, env}`, minted once in `mint_host_caps` | `TAU-E001`, `TAU-S050`, `TAU-S051` |
  | Atomic crash-safe file writes | `tauten::durable::publish_atomic` | `TAU-S050`, `TAU-S051` |
  | Persisted or serialized config, ledger or wire root | `#[tauten::persisted]` + `cargo-tauten persisted --record` | `TAU-P001`, `TAU-P002` |
  | Bounded number or string at a boundary | `#[tauten::refined(expr, serde)]` | compile time |
  | Transaction, guard or handle that must be closed | `#[tauten::must_finish]`, its finisher emptying the value, then `core::mem::forget(self)` | `TAU-R006` |
  | Guard that must not cross `.await` | `#[tauten::non_suspendable]`; for state that does, `tauten::stamped::{StateCell, Stamped}` | `TAU-A008` |
  | Pure domain math, pre- and postconditions | `#[tauten::pure]`, `#[tauten::requires(...)]`, `#[tauten::ensures(...)]` | `TAU-E001`, Lean 4 |
  | Generational arena or stateful protocol loop | `tauten::pool::Pool<T>`, `Brand<'id>`, or `Machine` + `WorldDriver` + `#[derive(tauten::Conform)]` | Lean 4, conformance |
- **Gate levels.** `[workspace.metadata.strop.gate]` in the root `Cargo.toml`
  declares the crate join order, presentation/edge dependency boundaries, and
  checked tier structure enforced by `.github/scripts/gate-levels.py`. A new
  crate declares its `tauten.toml` component budget and its gate entry in the
  same change.

## Verification ([verified foundation](docs/rfcs/2026-11-09-verified-foundation.md))

strop follows the ring design: a pure, dependency-free kernel
(`crates/strop-kernel`, `no_std`, no IO) is translated to Lean 4 by
Charon/Aeneas and proved in `proofs/` — theorems are about the shipped code,
never a hand-written copy. Each ring outward (protocol machines, host
adapters, untrusted edges, the product) is checked a cheaper way: property
tests, Loom, real sshd/Docker journeys, the Neovim differential harness.

- **Code moves inward to gain guarantees.** Proving something means moving
  the decision into `strop-kernel` (moved, not copied; production calls it),
  stating the theorem, and registering it in `proofs/Audit.lean` (`claims`,
  `publicFunctions`, and `auditTotality`). `proofs/Audit.lean` checks three
  things in a single Lean session: every public kernel function is named by a
  claim, every claim uses only Lean's three standard axioms, and
  `TautenMachine.Calibrate` (prebuilt in `tauten-lean:v2.11.1`) perturbs every
  extracted kernel definition in Lean and verifies each claim's proof fails
  against its perturbation ([0108 D4](docs/rfcs/2026-11-17-lean-and-correct.md),
  `#1186`).
- **Kernel shape:** plain safe Rust, no dependencies, no closures or iterator
  adaptors in proved code, explicit loops over slices. After changing it run
  `sh proofs/refresh.sh` and commit `proofs/Extracted/` — `cargo-tauten proofs`
  (`sh .github/scripts/proofs-ci.sh` or `docker compose run --rm proofs` inside
  `ghcr.io/tauten-dev/tauten-lean:v2.11.1` with `--network none`) refuses drift
  between the crate and the committed translation.
- **The survival rule:** an artefact stays only if it is a machine-checked
  proof about shipped code, a test of behaviour a user can see, or a
  counterexample finder with a recorded catch. No evidence inventories,
  digest receipts, freezes or re-pin commits.
- **Frontend conformance** (`crates/strop/tests/conformance/`, #486). A scenario is a
  headless script in `scenarios/` with `#!` expectations (its header says which). `strop headless`
  is the oracle; the bridge (`tests/conformance`) and the terminal
  (`tests/terminal_editor/conformance.rs`, a PTY and `vt100`) must paint the same cells,
  cursor and host effects. A new editor behaviour that a frontend shows gets a scenario;
  a known difference is a `#! gap DRIVER ISSUE WHY` line, never a skipped test: the test
  fails once the gap closes. Scenarios in `scenarios/*.strop` are auto-discovered at build
  time by `crates/strop/build.rs` for both drivers (#1142).
- **Models** (`models/`, TLA+ checked by TLC in a pinned image). The Alloy
  models in `models/relational/` ask what other programs, git and the key tables can do to
  objectives O1 and O2 of the draft charter: `StropEditor.als` (files, saves, group writes,
  git) and `StropKeys.als` (built-in and user keys). They follow the code as it was read, in
  a small scope, and say nothing about the Rust code itself. Their `Limit_*` runs and the
  checks with `expect 1` show what strop does not prevent. Run `models/relational/calibrate.py`
  after a change there; no gate runs it (`#1217`). A TLA+ model stays
  only with a mutant configuration per property (a plausible bug TLC must reject,
  `models/mutants/*.cfg`), validation of real wire logs against it
  (`models/validate_trace.py`), and a catch or three releases of life; it is
  deleted when Lean proves its safety half (#514). `models/check.sh` runs the
  protocol and mutant configurations, `models/trace-check.sh` the trace validation.
- **Completeness Basis** (`docs/basis/{tools.toml,tasks.toml,check_basis.py}`, `#1214`):
  a 28-task table (`T01–T28`) whose `v0.85.4` score is a constant in the script. It is an
  earlier claim under repair, not evidence, and no gate runs it (`#1217`); the flow's
  objective checks will replace it. Total-crate/repo SLOC
  targets in RFCs are advisory scale bands, never hard CI walls; Tauten's
  per-function complexity/nesting rules and `MAX_PROD_FILE_SLOC` enforce modularity.
- **Every lane blocks.** A gate that may fail without stopping a release is
  deleted, not tolerated.
  Timing budgets are measurements, not gates: `package` reports a missed
  budget and goes on, and the release ships when it is better overall than
  the previous one at about p90, measured on the same machine at the same load.
  `package` also records `size-by-crate.txt` and `native-build-times.txt` in the
  qualified directory (advisory, [#462](https://github.com/stropdev/strop/issues/462)).

## The project flow

strop follows the flow of the tauten repository, from "why build it" to proved code and
back. The method and its skills live there, under `skills/`: `project-flow`,
`world-charter`, `objective-check`, `rust-architecture` and `second-opinion` (on `main`;
not in a release yet). `skills/project-flow` says which step a piece of work is at: read
it before new work.

- **Brief:** [docs/decision-brief.md](docs/decision-brief.md). Draft, awaiting the owner.
- **Charter:** [docs/world-charter.md](docs/world-charter.md). Draft, awaiting the owner.
- **Inventory:** [a dated snapshot](https://github.com/stropdev/strop/blob/f8e60c32069fc15367f5fa413a09d16eb849fde7/docs/world-inventory.md)
  on branch `charter/world-inventory-2027-01-01`, kept off `main` under the survival rule.
- An agent never records a proposal as the owner's answer.
- An agent never accepts an RFC.
- An agent never removes a feature on its own.

## Release gates

Strop is a solo personal editor with local-first releases and zero GitHub
Actions dependencies. Local BuildKit / Docker Compose is the sole authoritative
source of truth (`.github/scripts/release-local.sh`):

1. **Local qualification & packaging** (`release-local.sh package <x.y.z>`): a
   clean committed Linux/WSL checkout passes all local blocking gates
   (`docker compose run --rm tauten`, `test`, `ssh-pythonfree`, `model`, and
   `proofs`), `cargo deny check` (`deny.toml`), the release fixtures, and the static + containerized
   packaged-binary checks (`x86_64-unknown-linux-musl`). Never claim an unrun
   lane passed.
2. **Local installation** (`release-local.sh install <x.y.z>`): atomically
   installs the exact qualified static musl binary to `~/.local/bin/strop` and
   verifies `strop --version`. Once gates 1 and 2 pass, the local release is
   done — no GitHub release ceremony is required.
3. **Optional public publication** (`release-local.sh publish <x.y.z>` + site
   rebuild): only run when explicitly publishing publicly to GitHub Releases
   and `strop.dev`. Never rebuild while publishing a qualified bundle.

## Rust specifics

- `cargo fmt --check` + `cargo clippy --locked --workspace --all-targets -- -D warnings`
  + `cargo test --locked` are the gate (docker `test` stage, 0002 §4). All three green,
  always, before a change is done.
- The release profile has `overflow-checks = true` (#474): arithmetic that overflows traps in the
  shipped binary as it does in tests. Use `checked_`/`saturating_` where wrapping or clamping is meant.
  `crates/strop-core/tests/overflow.rs` fails under `cargo test --release` if the setting is lost.
- No `unwrap`/`expect` outside tests and `main`'s top edge; libraries return typed
  errors (`thiserror`), the binary aggregates them as `Box<dyn Error>` at the edge.
- No `unsafe` without a comment naming the invariant it relies on and why safe Rust
  can't express it.
- Hot paths (input→render, per-keystroke preview): no avoidable allocation, no
  `String` materialization of rope content, no per-keystroke process spawn (0001 §3:
  libgit2 for git hot paths, not shell-outs).
- For architectural work, follow [governance](GOVERNANCE.md): tracking issue first,
  then a dated [RFC](docs/rfcs/README.md) or amendment, accepted before implementation.
  Track outstanding work and release picks in GitHub issues and milestones, not RFC checklists.
- **Docker compose is the default build/test path.** `docker compose run --build --rm test`
  is how changes get validated — layer caching keeps it fast, and the source tree is
  never clobbered with build assets (no host `target/`, no stray tool installs). Host
  `cargo` is acceptable for rapid iteration mid-change, but "done" means the compose
  gate passed; never commit build artifacts.
- Release: tags `v*`; local BuildKit qualification and manual GitHub publication
  follow the [release RFC](docs/rfcs/2026-11-03-local-linux-release.md) and `.github/scripts/release-local.sh`. Never rebuild while
  publishing a qualified artifact. Do not edit `CHANGELOG.md` in feature PRs (#1142); assemble the release section once at release cut (verified by `.github/scripts/changelog-notes.py`). A version bump is two moves, both in the
  tagged commit: the workspace `Cargo.toml` version + `cargo check` to sync
  `Cargo.lock` (the release gate runs `--locked` — a stale lock fails the
  tag's builds). Member crates inherit the version and are `publish = false`;
  workspace-internal deps are bare `path` deps with no version pin. A release is done only when the **Release gates**
  section above passes against the live public surfaces.
- The site must never lie (0004 §4): its frames are captured from the release binary
  (`tools/frames.py` in the site repo); a frame-only code path is a bug.
