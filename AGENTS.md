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
   of that exception. A second stated exception: two keys follow Helix. `m` is the match
   prefix (`ms` `mr` `md` add, replace and delete a surrounding pair, `mm` jumps to the
   matching bracket, `mi` `ma` select inside and around an object); a mark is set with
   `gm{a-z}` and `'` and `` ` `` jump to it as in Vim. Visual `s` selects every match of
   a pattern inside the selection; `c` changes it, as in Vim. Both are listed under
   Reassigned in `strop compat` with the Neovim meaning and where it went. A difference
   from Neovim outside the listed exceptions is still a bug.
2. **The preview cannot lie**: preview and execute consume the same pure resolver in
   `strop-grammar`. Never special-case the preview.
3. **Async invariant**: input→render never crosses an `await`. Data sources (rg, git,
   LSP) are jobs posting onto the event loop. No exceptions, no "temporary" blocking
   call in the input path.
4. **Everything is a real buffer.** No widget that forgets how to be a text editor.
5. **Zero-config single static binary.** No required setup, no openssl in the tree
   (rustls-only rule — a dependency dragging in openssl is a bug), `git2` with
   `default-features = false` (0002 §2.3).

## Code quality

- **Refactor aggressively.** Big refactorings are welcome when they raise quality —
   rename, split, delete, restructure. Never leave shims, aliases, deprecated paths, or
   "old way / new way" pairs behind: migrate every caller, delete the old code, same
   change.
- **File size discipline.** ~800 lines is the ceiling for a source file unless the file
   is a well-established single-pattern artifact (a generated table, a keymap listing).
   Past the ceiling, split by responsibility — rootle's `settings_popup/{mod,render,
   sections}.rs` shape is the pattern: one component, one directory, files by concern.
   When a change pushes a file toward the ceiling mid-flight, fold the split into
   the same patch when it is cheap, or open a scoped GitHub issue and reference it in
   the same commit — never let an over-ceiling file drift uncommented. Test
   modules count toward the ceiling too: a test file past it splits by
   concern into a `tests/` submodule (see `query/plan/tests.rs`). The same
   rule applies to complexity, not just size: an if-chain whose branch order is
   load-bearing is over the limit regardless of its line count; compute typed
   owners as data instead (see `editor/dispatch.rs`).
   Readability is the test, not the number.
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

- **File size is a design signal.** ~400 lines is healthy, ~800 is the
  ceiling, past that split by responsibility (helix's `commands.rs` and
  zed's crates are the cautionary tales). An editor subsystem file that
  grows past the ceiling becomes a directory of modules by concern —
  `editor/normal/{mod,dispatch,operators,ex}.rs`, not
  `editor/normal.rs` at 1.5K. When a pattern's structure is unclear,
  research how helix/zed/neovim structure the equivalent before
  inventing one.
- After landing a feature that pushed a file past the ceiling, the
  follow-up split is part of the same change — not someday.

- **Layers and the tauten baseline are checked.** Every crate declares a tauten
  tier and layer in `[package.metadata.tauten]`; the workspace `Cargo.toml`
  lists the layer order (`kernel` first, `presentation` last). A crate may
  depend on crates in its own or an earlier layer only. `tauten-baseline.json`
  holds every error-level tauten finding on `main`, and it only shrinks: a new
  ambient-authority, thread, global, panic or arithmetic site fails the
  `tauten` CI job (`.github/scripts/tauten-gate.sh`). Fix the site rather than
  growing the baseline. Removing sites needs no baseline edit in the same
  pull request; the baseline is tightened on `main`, with
  `.github/scripts/tauten-baseline.sh` (a bare `cargo tauten baseline` without Zig
  silently drops strop-terminal-io's entries). A new crate declares its tier and
  layer in the same change.
- **Gate levels.** `[workspace.metadata.strop.gate]` in the root `Cargo.toml`
  lists the crates that are *clean*: no baseline entry in a blocking tauten
  family (structure, authority, concurrency, globals, output, unsafe, stubs,
  exceptions, errors, panics, wildcards). A clean crate can't leave the list,
  and crates join in the listed order. A pull request that touches a clean
  crate keeps it clean; check with `cargo tauten check --package <crate>
  --no-baseline`. When a crate gets there, add it to `clean`.

## Verification ([verified foundation](docs/rfcs/2026-11-09-verified-foundation.md))

strop follows the ring design: a pure, dependency-free kernel
(`crates/strop-kernel`, `no_std`, no IO) is translated to Lean 4 by
Charon/Aeneas and proved in `proofs/` — theorems are about the shipped code,
never a hand-written copy. Each ring outward (protocol machines, host
adapters, untrusted edges, the product) is checked a cheaper way: property
tests, Loom, real sshd/Docker journeys, the Neovim differential harness.

- **Code moves inward to gain guarantees.** Proving something means moving
  the decision into `strop-kernel` (moved, not copied; production calls it),
  stating the theorem, adding it to `proofs/Audit.lean`'s claims and a
  mutant to `proofs/mutants.py` that must break it. A property stated over a
  model of the code is broken by a *paired* mutant that patches the Rust and
  the model together; a bridge breaking does not calibrate it. The audit
  refuses a public kernel function no claim's statement mentions, and the
  calibration refuses a claim no mutant breaks ([0108 D4](docs/rfcs/2026-11-17-lean-and-correct.md)).
- **Kernel shape:** plain safe Rust, no dependencies, no closures or iterator
  adaptors in proved code, explicit loops over slices. After changing it run
  `sh proofs/refresh.sh` and commit `proofs/Extracted/` — the gate refuses
  drift between the crate and the committed translation.
- **Mutation testing** (RFC 2026-12-09 V2): `cargo-mutants` is run per crate by
  `.github/scripts/mutants.py` on hosted runners (never as part of local qualification),
  judged against `tauten-mutants.json` by the policy a crate
  opts into with `mutants = "strict" | "ratchet"` in `[package.metadata.tauten]`. A
  `strict` (kernel) crate lists a survivor only with a reason; a `ratchet` crate's list
  only shrinks. A survivor becomes a test at the lowest layer that sees it; the list is
  for mutants no test can tell apart. This is the interim shape of `cargo tauten mutants`
  (tauten-dev/tauten#126); #522 swaps the runner. `.github/workflows/mutants.yml` runs
  `--changed` (in-diff, changed crates) on pull requests. Nightly, four Linux groups each
  run four shards. The `verdict` job checks the union against every whole-crate selection,
  judges stale entries too and publishes `linux-mutation-evidence` for 14 days. Dispatch
  `gh workflow run mutants.yml --ref main -f packages='strop-core strop-kernel'` to
  refresh whole crates. A `files` filter is diagnostic only and never produces evidence.
  `release-local.sh qualify` and `package` check hosted outcomes before Compose;
  `.github/scripts/check_mutations.py` rejudges the newest matching whole crate from
  `main` at HEAD or an ancestor. Keep the runner settings in `mutation_evidence.py`
  current and register non-Cargo fixture inputs in `mutation_inputs.py`. When tests
  kill survivors, shrink the list and recheck the saved results. Never start a local
  mutation run to qualify a release. The Lean proof calibrations still run locally.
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
  fails once the gap closes. List each file in both `scenarios!` macros.
- **Models** (`models/`, TLA+ checked by TLC in a pinned image). A model stays
  only with a mutant configuration per property (a plausible bug TLC must reject,
  `models/mutants/*.cfg`), validation of real wire logs against it
  (`models/validate_trace.py`), and a catch or three releases of life; it is
  deleted when Lean proves its safety half (#514). `models/check.sh` runs the
  protocol and mutant configurations, `models/trace-check.sh` the trace validation.
- **Every lane blocks.** A gate that may fail without stopping a release is
  deleted, not tolerated.
  Timing budgets are measurements, not gates: `package` reports a missed
  budget and goes on, and the release ships when it is better overall than
  the previous one at about p90, measured on the same machine at the same load.
  `package` also records `size-by-crate.txt` and `native-build-times.txt` in the
  qualified directory (advisory, [#462](https://github.com/stropdev/strop/issues/462)).

## Release gates

"Cut a release" means **publicly available**, not "tag pushed" or "draft
created". The release task stays open until every gate below is verified
against the exact local artifact and live public surfaces. Partial progress is
exactly that: partial. The authoritative procedure is the [local Linux release RFC](docs/rfcs/2026-11-03-local-linux-release.md)
and `.github/scripts/release-local.sh`.

1. **Local qualification**: a clean committed Linux/WSL checkout whose GitHub
   `ci` run is green (test, ssh-pythonfree) passes the recorded mutation check,
   the Compose `test` and `proofs` gates, the release fixtures, a
   changed-feature smoke and the static artifact checks. `proofs` there runs
   every stage including the mutant calibration; in hosted CI a change that
   touches `crates/strop-kernel` or `proofs/` runs it without the mutants
   (the `proofs` job, tauten's public toolchain image), and the whole gate
   runs nightly (`nightly.yml`). The supported
   release artifact is `x86_64-unknown-linux-musl`; the one other artifact is the
   Windows window (gate 2). Every other platform is out of scope. Never claim an
   unrun lane passed.
2. **GitHub release**: `gh release view v<x.y.z>` — exists publicly and latest,
   with the Linux tarball, checksum and `catalog.json` built locally from the
   tagged source. The Windows window's `strop-gui-<x.y.z>-x86_64-pc-windows-msvc.zip`
   and its `.sha256` are attached to the same release (`release-local.sh gui`): built
   from the tag by a `gui-release` workflow run on a Windows runner (D-051), checksum
   verified before upload, never in `catalog.json` or `install.sh`. Its gates: the
   `windows-gui` CI lane is green for the tagged commit, `gui-release` ran on that
   tag, and a clean Windows 11 machine started the window against the release's own
   WSL binary (the checklist in #382; a person does this, no script claims it).
3. **Public installation**: the live catalog matches the local facts and
   `install.sh` installs the public tarball into a fresh directory; the installed
   `strop --version` reports the new version. crates.io and Homebrew are
   historical channels and are not updated by new releases.
4. **Website**: strop.dev serves the new version (version chip, changelog,
   installer). If stale, vendor `CHANGELOG.md`/`install.sh` into
   `stropdev/stropdev.github.io`, push, re-dispatch `rebuild`, then fetch the
   rendered site again.

The release is done when all four checks pass, and not one moment before.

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
  publishing a qualified artifact. A version bump is two moves, both in the
  tagged commit: the workspace `Cargo.toml` version + `cargo check` to sync
  `Cargo.lock` (the release gate runs `--locked` — a stale lock fails the
  tag's builds). `crates/strop-gui` is its own workspace and cannot inherit: set its
  `[package] version` and the `strop-bridge` and `strop-gui` version lines of its
  `Cargo.lock` to the same number in the same commit (`tests/release-catalog.sh`,
  run by `qualify`, fails a mismatch). Member crates inherit the version and are `publish = false`;
  workspace-internal deps are bare `path` deps with no version pin. A release is done only when the **Release gates**
  section above passes against the live public surfaces.
- The site must never lie (0004 §4): its frames are captured from the release binary
  (`tools/frames.py` in the site repo); a frame-only code path is a bug.
