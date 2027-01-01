---
rfc: 2026-12-31-first-principles-model-axioms-and-basis
title: First-Principles Mathematical Model, Axioms E1–E7, Alloy 6 Adversary Model & Completeness Basis (T01–T28)
status: accepted
implementation: partial
authors: [Carbon, Tarek Nawara]
created: 2026-12-31
updated: 2026-12-31
issue: https://github.com/stropdev/strop/issues/1214
milestone: '0.86-M1: Correctness, Security & Collet Bridges'
supersedes: [2026-12-26-independent-critique-0.83]
superseded_by: []
blocked_on: []
---

# RFC: First-Principles Mathematical Model, Axioms `E1–E7`, Alloy 6 Adversary Model & Completeness Basis (`T01–T28`)

## Problem and observable outcome

Tracking epic: [#1214](https://github.com/stropdev/strop/issues/1214). Gate integration ticket: [#1217](https://github.com/stropdev/strop/issues/1217). Companion RFCs: [Editing Grammar Completion & Pruning](2026-12-31-editing-grammar-completion-and-pruning.md) (`0.86-M2`) and [Collet Bridges, Trojan Source Security, Decommissioning & Ratchet Burn-Down](2026-12-31-collet-bridges-security-decommissioning-and-ratchet.md) (`0.86-M1`/`M3`/`M4`).

At `v0.85.4` (`4038ae85b`), Strop has grown to **307,775 lines of Rust `src/` across 1,288 files** (`14` crates, `10` locked to `effects = []` under Tauten `v2.11.1`, `135` calibrated Lean 4 claims in `proofs/`, `4` TLA+ protocol models in `models/`, and `280` semantic `.plate` Look-Plates). Its core editing spine is deeply verified, yet the workspace lacked:

1. **One unified physical model ($\mathcal{M}_{\text{strop}}$)** specifying all four physical substrates, concrete adversaries (`Adv1–Adv8`), explicit Host Assumptions (`A1–A5`), and minimal orthogonal domain axioms (`E1–E7`).
2. **A cross-substrate relational & temporal adversary model** exercising concurrent external writers, undo-tree ABA revision hazards, multi-file cohort commits, and prefix-free keymap tries together in one executable solver.
3. **A non-circular executable Completeness Basis (`T01–T28`)** measuring real daily editing tasks honestly against shipped `HEAD` (`17 PASS / 4 PARTIAL / 7 FAIL` at `v0.85.4`, `11` tasks to close) and driving `0.86-M1`–`0.86-M3` to `28/28 PASS`.

**Observable outcome.**

- `models/relational/StropEditor.als` and `StropKeys.als` search, in a small scope, for histories in which other programs, git or the key tables break objectives O1 and O2 of the draft world charter. `models/relational/calibrate.py` runs them and plants a wrong mechanism for each assert without a known counterexample. They were rebuilt on 2027-01-01 and do not encode `E1`; see the as-built notes.
- `docs/basis/{tools.toml,tasks.toml,check_basis.py}` provides a deterministic, non-circular completeness checker enforcing typed carrier composition ($\le 3$ stages), zero degenerate workarounds, honest `v0.85.4` baseline accounting, non-vacuity self-testing, and deletion-irredundancy across all `28` Strop morphisms.
- Verification boundaries across Alloy 6, Lean 4 (Charon/Aeneas), TLC, Loom, differential Neovim tests, `FrameAuditor`, and Tauten are explicitly allocated with zero duplication.

**Non-goals.** Hard total-repo/crate SLOC CI failure walls (total-crate SLOC targets remain advisory architectural scale bands while Tauten's per-function complexity/nesting checks and `tauten-structure-ratchet.toml` enforce modularity); re-proving protocol-level TLA+ or Ring-0 Lean theorems in Alloy.

## The Physics of Modal Code Editing ($\mathcal{M}_{\text{strop}}$)

### 1. Four Physical Substrates

1. **Substrate 1 — Text, Selection & Syntax Buffer ($\mathcal{B}$):**
   $$\mathcal{B} = \big(R,\; \mathcal{T}_{\text{hist}},\; \Sigma_{\text{sel}},\; \mathcal{A}_{\text{syn}},\; r\big)$$
   - **UTF-8 / Grapheme Rope ($R \in \Sigma_{\text{UTF-8}}^*$):** Indexed by UTF-8 byte offsets with indivisible `\r\n` preservation and zero mid-codepoint splits.
   - **Immutable-History Undo/Redo Tree ($\mathcal{T}_{\text{hist}} = (V, \text{parent}, \text{lastChild}, v_{\text{cur}}, v_{\text{saved}})$):** Every committed edit appends a fresh node $v' \notin V$ with $\text{parent}(v') = v_{\text{cur}}$; post-undo edits fork a sibling branch and never truncate history. Dirty state is topological inequality: $\mathsf{dirty}(\mathcal{B}) \iff v_{\text{cur}} \ne v_{\text{saved}}$.
   - **Disjoint Multi-Selection Algebra ($\Sigma_{\text{sel}} = (\text{SpanSet}, i_{\text{prim}})$):** Nonempty ordered UTF-8 spans $\{[a_k, b_k)\}_{k=0}^{m-1}$ with $0 \le a_k \le b_k \le |R|$, $b_k \le a_{k+1}$, idempotent overlap merge (`selections::merge`), distinct touching carets, and preserved primary index $i_{\text{prim}} \in [0, m)$.
   - **Revision-Synchronized Concrete Syntax Tree ($\mathcal{A}_{\text{syn}}$):** For $|R| < B_{\text{sync}}$ ($2\text{ MiB}$), incremental `tree-sitter` updates synchronously inside `transact` so $\mathsf{rev}(\mathcal{A}_{\text{syn}}) \equiv r$ holds after every edit, undo, and redo (`SYN-1`); for $|R| \ge B_{\text{sync}}$, syntax degrades deterministically to `DisabledTooLarge` (`SYN-3`).
   - **Strictly Monotonic `BufferRevision` ($r \in \mathbb{N}$):** Advances strictly ($r' > r$) on **every** buffer transition — including `Undo`, `Redo`, `Jump`, and `Reload` — defeating ABA revision reuse.

2. **Substrate 2 — Co-Inhabited Worktree & External Writers ($\mathcal{W}$):**
   The POSIX filesystem and `.git` ODB are mutated concurrently by `git`, formatters, `kerf splice`, and coding agents (`haft`, `claude`, `tally box`).
   - **Descriptor-Bound Read Witness:** Single FD with double-`fstat` before byte 0 and after EOF ($w_0 = (\text{dev}, \text{ino}, \text{size}, \text{mtime}, \text{mode})$; $w_{\text{pre}} \ne w_{\text{post}} \implies \mathsf{Refused}(\mathsf{Busy})$).
   - **Atomic Baseline-Checked Store:** Private `0600` sibling temp file + `fsync` + baseline check $w_{\text{disk}} = w_0$ (unless `:w!`) + `O_NOFOLLOW` atomic `rename` + parent-dir `fsync`, returning $\mathsf{Receipt} \in \{\mathsf{Committed}(w_1, \text{sha256}), \mathsf{Refused}(\mathsf{Conflict}), \mathsf{Cancelled}, \mathsf{Unconfirmed}(\text{ev})\}$.

3. **Substrate 3 — Asynchronous Semantic Oracles ($\mathcal{S}_{\text{sem}}$):**
   Out-of-process LSP servers, external formatters (`3s` `FORMAT_DEADLINE`), and ripgrep workers execute asynchronously across OS pipes. Every proposal carries `Scope::Revision(doc, r_0)` and is rejected at the boundary if $r_{\text{now}} \ne r_0$ (`SCHED-2`, `EDIT-4`). Multi-file proposals (`Space R`, LSP `workspace/applyEdit`) reify into an **`ExcerptSet` cohort** pinning `(base_revision, disk_witness)` across every open and closed target file.

4. **Substrate 4 — Human Motor, Visual & Collet $\mathcal{B}_2$ Pipe Channel ($\mathcal{H}_{\text{tty}} \leftrightarrows \mathcal{M}$):**
   - Pure non-suspending Mealy machine $\mathsf{step} : S \times \text{Event} \to S' \times \text{List}\langle\text{Effect}\rangle$ (`effects = []`, zero `.await`, `< 2 ms` turn cap) paired with pure integer frame projection $\mathsf{view} : S \times \text{Cols} \times \text{Rows} \to \text{Grid}\langle\text{SafeCell}\rangle$.
   - Lossless Collet $\mathcal{B}_2$ `Loc = (path, line, col)` ingress ($\mu_{\text{in}}$) and egress ($\eta_{\text{out}}$), plus exact byte-span piping ($\phi$) through stateless $\mathcal{M}$-plane tools (`kerf`, `jq`, `sd`).

### 2. Concrete Adversaries (`Adv1–Adv8`) & Host Assumptions (`A1–A5`)

- **`Adv1` (Concurrent Agent / `git` Race):** External process rewrites a file while dirty, during an in-flight `:w`, or mutates a peer file of a staged multi-file `ExcerptSet` cohort right before `:w`.
- **`Adv2` (ABA Edit-Then-Undo Stale Oracle Replay):** Async LSP/formatter request launched at `(N0, R0)` arrives after `userEdit (N1, R1)` + `undoStep (N0, R2)`; checking `HistNode` or content equality instead of monotonic `BufferRevision` silently applies a stale reply.
- **`Adv3` (Trojan Source & Terminal Escape Injection):** Untrusted files containing `Cc` controls, `Cf` Trojan Source bidi overrides (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`, `U+061C`), or Tag codepoints (`U+E0000..=U+E007F`) spoof visual code order.
- **`Adv4` (Malicious Cloned Repo Config / Symlinks):** Untrusted `.strop/languages.toml` setting arbitrary commands, or workspace symlinks targeting sensitive paths during project replace.
- **`Adv5` (Unconfirmed Transport / Crash Split-Brain):** SSH/FS drop leaves a save outcome `Unconfirmed`; blind retry risks overwriting a subsequent external edit.
- **`Adv6` (Pathological File DoS):** 50 MiB generated log/JSON or 200k-column single line attempting to stall syntax parsing or layout past `< 2 ms`.
- **`Adv7` (Prefix-Collision & Remap Loop):** Keymap prefix simultaneously firing a leaf command (forcing timeout ambiguity) or recursive user keymaps diverging.
- **`Adv8` (Column-Dropping Handoff Drift):** External tools emit exact `(path, line, col)` but CLI startup drops `col` or misparses `path:line:col`.

**Explicit Host Assumptions:**
- **`A1`:** POSIX atomic same-filesystem `rename` + `fsync` durability.
- **`A2`:** Kernel updates `(dev, ino, size, mtime_nsec)` on external file writes.
- **`A3`:** Kernel enforces `0700`/`0600` UID ownership on `$XDG_RUNTIME_DIR/strop`.
- **`A4`:** Host terminal renders sanitized UTF-8 graphemes per Unicode width tables.
- **`A5`:** `ropey` byte semantics agree with `strop_kernel::edit` (`edit_spine_differential.rs`).

### 3. Seven Minimal Orthogonal Axioms (`E1–E7`)

Under meta-axioms **M1 (Completeness)** over `T01–T28` at $k \le 3$, **M2 (Closure)** (full CRUD + C1–C5 closures), and **M3 (Faithfulness)** (specs, RFCs, README, and proofs never lie about `HEAD`):

| Axiom | Formal Contract | Degenerate-Tool Falsification Test |
| :--- | :--- | :--- |
| **E1 · Lossless History DAG, Monotonic Revision & Symbolic Repeat** | $\mathcal{T}_{\text{hist}}$ is an append-only rooted tree per reload epoch ($V \subseteq V'$, $\mathsf{undo} \circ \mathsf{redo} = \mathrm{id}$, $\mathsf{dirty} \iff v_{\text{cur}} \ne v_{\text{saved}}$). `BufferRevision` advances strictly ($r' > r$) on every `Batch`, `Snapshot`, `Undo`, `Redo`, and `Jump`. `.` replays the symbolic grammar term. | Linear undo truncating redo branch fails $V \subseteq V'$; rewinding `bufRev` on undo fails Alloy `Mutant_ABA_NodeCheckMissesEditThenUndo`. |
| **E2 · Descriptor-Pinned External-Writer & Dirty-Buffer Conservation** | `Fs::read` captures double-`fstat` $w_0$ on one FD; non-forced `Fs::store` commits via `O_NOFOLLOW` temp+fsync+rename iff $w_{\text{disk}} = w_0$. Watcher auto-reload runs iff $\neg\mathsf{dirty} \land \text{savePhase} = \mathsf{Idle}$. `Unconfirmed` blocks further writes until `verify` settles. | Path-only `mtime` check or auto-reloading over dirty buffers clobbers external writes or user keystrokes; blind retry after drop violates `FS-10`. |
| **E3 · Revision-Stamped Async Oracle Isolation & Cohort Atomicity** | Every async proposal carries `Scope::Revision(doc, r_0)` and drops with zero mutation if $r_{\text{now}} \ne r_0$. Multi-file `ExcerptSet` `:w` checks all open revisions and closed disk witnesses before writing any file, commits atomically (or rolls back on mid-cohort I/O failure), and records a 1-step inverse `CohortReceipt`. | File-by-file partial multi-file replace stopping mid-way or using `StorePolicy { force: true }` leaves a half-refactored worktree (`v0.85.4` `editor/excerpt/commit.rs:37-56, 269-277`, **fails E3 cohort atomicity until `#1230`**). |
| **E4 · Disjoint Multi-Selection Commutativity & Exhaustive Remap** | `SelectionSet` normalizes via idempotent `selections::merge`. Every verb declares `Each \| One(reason) \| NoEdit`. `Each` equals simultaneous parallel splicing (`apply_batch_eq_simultaneous`); `transact` remaps every holder via `..`-free destructuring (`POS-1`). | Front-to-back unshifted multi-cursor edits drift; adding a bookmark field without `holders::remap` fails compilation. |
| **E5 · Prefix-Free Modal Grammar, `Preview == Execute` & Strict `noremap`** | Zero internal-node/leaf collisions in any merged builtin+user modal key trie ($\forall n,\, \mathsf{hasActiveDesc}(n) \implies \mathsf{dispatched}(n) = \varnothing$; Insert mode's bounded 2-key `150 ms` chord escape hatch explicitly scoped outside modal Normal/Visual/Operator-Pending tries). Preview and execute call the same pure `strop-grammar::resolve` over synchronous `< 2 MiB` `SyntaxTree`. User `[keys.*]` is strict `noremap` and live-reflected in `Space ?`. | Separate preview vs execute regex/range paths (`#967`), unvalidated `[keys.*]` prefix/leaf collisions or unreachable `"g g x"` dead user chords (`v0.85.4` `user_keys.rs:403-485`, **fails E5 merged prefix check until `#1230`**), or recursive remaps. |
| **E6 · Non-Suspending `< 2 ms` Pure Mealy Surface & Bidi-Safe Look-Plates** | `step` and `view` live in `effects = []` crates, never `.await` or spawn, cap turns at `2 ms` / `32` events (`>= 2 MiB` syntax auto-disabled), replace/badge **both `Cc` controls and `Cf` Trojan Source bidi/tag codepoints** before width/paint, and pass `FrameAuditor` across 4 palettes + `NO_COLOR` (`48..140` cols). | Checking only `char::is_control()` (`v0.85.4` `layout.rs:32`) allows `\u{202E}` visual spoofing (**fails E6 until `#1216`**). |
| **E7 · Zero-Retyping Collet $\mathcal{B}_2$ `Loc` & Sub-Span Pipe Closure** | Exact 1-based `Loc = (path, line, col)` is preserved end-to-end across cold CLI (`strop path:line:col`), warm `strop ctl open`, `strop ctl collect`, universal `gf`, and outbound `Space y l` / `:loc`. Visual `\|` / `Space \|` pipes exact `[a_k, b_k)` bytes through $\mathcal{M}$ filters as one undo step. | Treating `a.rs:42:7` as file `"a.rs:42"` line `7` (`v0.85.4` `startup/location.rs:135`, **fails E7 until `#1215`**) or linewise-only `\|` (`#1221`). |

## Proof and test obligations

Non-overlapping verification allocation across Strop's verification stack:

| Boundary | Tool | Scope & Non-Vacuity Calibration |
| :--- | :--- | :--- |
| **Cross-Substrate Adversary & Key-Trie Algebra** | **Alloy `6.2.0`** (`models/relational/{StropEditor,StropKeys}.als`, `calibrate.py`) | Concurrent writes by other programs, saves with an unknown outcome, group writes, git discards, staging and commits, and merged built-in and user key tables, as read in the code of `v0.85.4` and in a small scope. Known failures are checks that are expected to fail (`#1230`, `#1278`, `#1281`, `#1282`). Undo-tree shape (`E1`) is left to Lean. |
| **Ring-0 Shipped Rust Decision Kernel** | **Lean 4** (`proofs/Audit.lean`, `proofs/DrawAudit.lean` via Charon/Aeneas) | Exact bit-level correctness of `strop-kernel` (`edit`, `history`, `selections`, `holders`, `grammar`, `draw`): `135` kernel + `21` draw claims, totality-audited and perturbation-calibrated by `TautenMachine.Calibrate`. |
| **Multi-Process Wire & Scheduler Protocols** | **TLA+ / TLC** (`models/{Bridge,Clipboard,Detach,Tickets}.tla`) | Protocol 3 bridge liveness/faults, clipboard sync, detach/reattach, and ticket flow control with per-property `models/mutants/*.cfg` and real wire-trace validation. |
| **Concurrency & Synchronization Seams** | **Loom** (`gate.sh loom`) | Exhaustive thread interleavings over shared synchronization primitives. |
| **Effect Budgets, Capabilities & Persisted Schemas** | **Tauten `v2.11.1`** (`tauten.toml`, `tauten-persisted.lock`, `tauten-structure-ratchet.toml`) | Compiler-backed MIR/HIR proof of `effects = []` on `10/14` crates, zero ambient I/O (`TAU-S050`/`S051`), locked serde schemas (`TAU-P001`), and `Editor` ratchet burn-down (`#1195`). |
| **Vim Grammar & Visual Look-Plates** | **Neovim Differential Harness + 280 `.plate`s + 4-Driver Conformance** | Byte-exact grammar parity vs Neovim, 6 `FrameAuditor` laws across 4 palettes + `NO_COLOR`, and identical painting across `headless`, `ui-stdio`, `pty`, and `attached-pty`. |
| **Workstation Task Completeness** | **Completeness Basis** (`docs/basis/check_basis.py`) | Typed carrier composition ($\le 3$ stages), zero degenerate tools, non-vacuity self-test, deletion-irredundancy, and honest `v0.85.4` (`17/28`) $\to$ `0.86` (`28/28`) tracking. |

## Decision and alternatives

1. **Adopt `models/relational/StropEditor.als` as Strop's canonical cross-substrate adversary model** (paired with existing TLC protocol models and wired into local verification in `#1217`).
   - *Alternative:* Express the ABA revision hazard and key-trie prefix-freeness only in prose specs or TLA+. Rejected: Alloy 6 handles both relational structural invariants (DAGs, prefix-free tries) and bounded temporal adversary interleavings cleanly in one ~1-minute SAT check with explicit non-vacuity mutants.
2. **Adopt `docs/basis/{tools.toml,tasks.toml,check_basis.py}` as Strop's non-circular completeness yardstick (`T01–T28`).**
   - *Alternative:* Measure completeness by counting Vim commands or internal feature flags. Rejected: internal counts are circular and hide workstation boundary failures like `T01` (dropping `:col`) and `T26` (Trojan Source `Cf`).
3. **Keep total-crate/repo SLOC strictly as advisory scale bands.**
   - *Alternative:* Add a hard total-SLOC ceiling in CI. Rejected: hard total-SLOC caps punish clean documentation/tests and encourage compressed, unreadable code; per-function complexity/nesting checks in Tauten and `MAX_PROD_FILE_SLOC` enforce modularity properly.

## Compatibility and delivery

- **Already landed (this RFC commit):** `models/relational/StropEditor.als` + `models/relational/calibrate.py` (Alloy `6.2.0` calibrated), `docs/basis/{tools.toml,tasks.toml,check_basis.py}` (`17 PASS / 4 PARTIAL / 7 FAIL` honest baseline $\to$ `28/28` target).
- **Scheduled delivery:**
  - `#1217` (`0.86-M1`): wire Alloy 6 (`StropEditor.als` + `calibrate.py`) and `check_basis.py` into local verification gates.
  - `#1230` (`0.86-M1`): close the `v0.85.4` `editor/excerpt/commit.rs` sequential partial-write & `StorePolicy { force: true }` TOCTOU gap (`E3`/`EXCERPT-1`) and add compile-time merged builtin+user prefix-collision rejection in `user_keys.rs` (`E5`/`KEYS-1`).
  - `#1215`, `#1216` (`0.86-M1`), `#1102`, `#347`, `#353`, `#1219`–`#1222` (`0.86-M2`), `#1224` (`0.86-M3`): close the `11` remaining `PARTIAL`/`FAIL` basis tasks.
  - `#1229` (`0.86-M4`): `python3 docs/basis/check_basis.py --assert-all-shipped` exits `0` (`28/28 PASS`).

## Decision log and as-built notes

- **2026-12-31:** Accepted under Epic [#1214](https://github.com/stropdev/strop/issues/1214). Supersedes the `0.83.0` critique triage record ([`2026-12-26-independent-critique-0.83.md`](2026-12-26-independent-critique-0.83.md)). `models/relational/StropEditor.als` non-tautology & single-line mutant calibration verified (`models/relational/calibrate.py`), `docs/basis/check_basis.py` exits `0`, and `v0.85.4` `commit.rs` / `user_keys.rs` gaps tracked in [#1230](https://github.com/stropdev/strop/issues/1230) (`0.86-M1`).
- **2027-01-01:** The Alloy model was rebuilt (`#1217`). The results recorded above for the first model are withdrawn: among other things it modelled a group write that rolls back when a file fails, which the code does not do (`#1230`). The new models follow the code where this RFC and the specs are silent; each header lists what was read, what is assumed and what is not modelled. No gate runs them.
