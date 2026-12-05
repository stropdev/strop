---
rfc: "2026-12-05-proof-first-session-foundation"
title: "Proof-first foundation for one persistent editor session path"
status: "draft"
implementation: "not-started"
authors: ["tknawara"]
created: "2026-12-05"
updated: "2026-12-05"
issue: "https://github.com/stropdev/strop/issues/386"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Proof-first foundation for one persistent editor session path

## Proof and test obligations

The [persistent-session epic](https://github.com/stropdev/strop/issues/371) starts with obligations before runtime or GUI completion. [Architecture decision #391](https://github.com/stropdev/strop/issues/391) is separately closable; implementation does not depend on epic closure. Every invariant below is proposed. Authoring this RFC has run no proofs, model checks, calibration campaigns, or implementation tests.

The proof subject is one closed, pure production Rust transition system: #387's text/command/transaction machine composed with #388's protocol/recovery machine. Eligible editing transitions also implement prediction. Explicit transaction/effect outputs and typed host completions preserve one mutation authority. A handwritten replacement does not prove the shipped machine correct.

For each obligation, identify its production entry point, admitted inputs, invariant, premises, host assumptions and calibration defect beside the theorem/test and owning issue. Do not introduce a separate receipt inventory.

### Candidate invariant catalogue

| Candidate | Required property | Calibration and boundary |
| --- | --- | --- |
| `admission_total` | Production admission either returns a defined refusal or constructs inputs on which the transition cannot overflow, index illegally, or panic. | Remove a bound check or narrow a value incorrectly; premises must hold at the real call boundary. |
| `transaction_refines_bytes` | Applying an admitted transaction to the concrete text store produces the specified bytes, revisions, and mapped anchors, or publishes no partial transaction. | Apply an offset to the wrong snapshot, omit a replacement, or publish half a batch; the store/lowering relation is part of the claim. |
| `resolver_conforms` | The admitted command's actual transition satisfies its declared modal, register, selection and configuration laws; equal full inputs also produce equal results without host reads. | Ignore mode, pending grammar, register contents or indentation and break the corresponding command law. Determinism alone would not detect this defect. |
| `preview_agrees` | Preview has no effects; execution agrees while its identified state and preconditions remain valid. | Execute a preview after a relevant revision changes, or issue an effect during preview. |
| `causal_base_exact` | Confirmed tokens or retained predecessor post-states resolve the complete required read set; intervening relevant changes cause refusal. | Treat `After` as current state, omit configuration, or run a dependent tail after predecessor refusal. |
| `grant_fences` | A stale authority incarnation or writer epoch cannot authorize a mutation. | Ignore either field; real exclusive daemon ownership remains a host obligation. |
| `replay_once` | Durable bounded journal issuance/retirement and per-journal floors prevent forgotten identities becoming new operations. | Re-register a retired journal, allocate twice after a lost registration reply, or accept below a floor. |
| `partial_replica_coherent` | Available bytes and read-set state share an identified cut; absent documents retain latest versions and invalidate stale staging. | Install old optional chunks after an absent-document edit or skip a required tail event. |
| `durable_ack_sound` | A durable acknowledgement names only a recoverable transaction prefix, including deduplication and semantic state. | Acknowledge application instead of persistence completion; the filesystem completion law is explicit. |
| `save_marker_exact` | Save completion identifies the immutable serialized snapshot actually published. | Mark the current revision saved after an older write completes; publication and synchronization are host effects. |
| `service_result_fresh` | A response is admitted only for its workspace, service incarnation, request, and declared document/resolver revision policy. | Accept an LSP response from a previous process or silently apply an outdated workspace edit. |
| `attempt_fenced` | A non-idempotent dispatch permission is consumed once, only after its durable fence; unresolved fenced attempts remain unknown. | Dispatch before synchronization or redispatch after a duplicate completion; OS ordering is a host obligation. |
| `credits_conserved` | Admission and unique release preserve aggregate resource limits. | Allocate before reservation or release twice after cancel/finish; all relevant host allocations must be charged. |
| `work_budget_respected` | One transition consumes bounded declared work or emits an explicit continuation. | Ignore fuel, process an entire queue, or scan an unbounded document in one step. |
| `transport_observations_agree` | Equivalent semantic inputs and host results yield equivalent observations through local, WSL, and SSH hosting. | Add a transport-specific edit/LSP rule or fall back to local execution after a remote failure. |

These are not global labels that later issues can cite without specifying their part of the contract. In particular, proving range admission does not establish `transaction_refines_bytes`, and checking a durable watermark does not prove that the filesystem honored synchronization.

### Production extraction, totality, and premises

Use pinned Charon/Aeneas extraction and Lean proofs over the Rust that production calls. Require fresh translation to match committed extracted definitions, complete coverage of the relevant public transition surface, a transitive axiom audit, and intentional source mutants that break the intended claim. An extraction failure, unrelated build error, or timeout does not count as a successful semantic calibration.

Classify entry points as total over admitted inputs, conditional with named established premises, or outside the proof boundary. [Existing issue #282](https://github.com/stropdev/strop/issues/282) remains the canonical record of the current totality and arithmetic gap. A theorem mentioning a function is insufficient; comments and `debug_assert!` do not establish a release caller's premises.

Prefer explicit checked, saturating, or deliberately wrapping arithmetic whose meaning matches the specification. Bounded types require validated constructors; private fields alone do not prove every constructor correct. [Tauten's experiment on package overflow settings](https://github.com/tauten-dev/tauten/issues/88#issuecomment-7277156538) found that generic and inlinable functions could inherit unchecked caller behavior. A kernel-package profile override therefore cannot, by itself, establish correspondence. Test actual release behavior and separately decide any workspace-wide overflow policy.

Permit only the accepted Lean axioms and declared theorem premises. Reject `sorryAx`, opaque-function axioms used to skip relevant production behavior, and unreviewed native-evaluation assumptions. The [Lean reference](https://lean-lang.org/doc/reference/latest/Axioms/) explains the axiom boundary; extraction, compilation, and the models of library operations remain trusted components. Real allocation failure is not excluded merely because an extracted arithmetic theorem is total.

### Text storage is inside the applied-byte claim

Choose a new authoritative store of bounded immutable UTF-8 chunks and an ordered flat sequence of piece descriptors. A descriptor identifies a live chunk and a valid character-boundary slice; concatenating those slices defines the document's byte-sequence abstraction. The production readers, materializers, splice operations and undo operations belong to the extracted proof subject. Prove their actual results against that abstraction, including line-ending policy, batch ordering, mapped selections/anchors and atomic failure/publication. A theorem about valid intervals or a separate reference buffer does not establish applied-byte correctness.

Prove descriptor validity, retained-chunk ownership and the accounting needed by document snapshots, undo and pending preparation. Bound chunk sizes, descriptor counts and staged allocation. The initial flat descriptor sequence has O(p) metadata work in the number of pieces; give preparation explicit work budgets and revision-bound continuations instead of allowing a long splice or materialization to monopolize the authority. Preparation can yield or refuse a resource limit, while publication remains one admitted semantic transition. Chunk reclamation and metadata compaction must preserve all live snapshot/undo references and the same byte abstraction.

Current Ropey storage is not carried through an opaque mutation adapter into this foundation. An assumed rope or equivalent store may support an exploratory prototype, but cannot satisfy this RFC's completion gate or enter production cutover as verified. If extraction exposes a blocker, simplify the chosen representation or resolve the blocker before accepting it. Differential tests complement the required production-store refinement. Measure the initial metadata and allocation costs, then optimize indexing or representation only with the same refinement and resource obligations; disappointing measurements do not restore the old engine.

### Executable checks outside the kernel

Generated histories and fault injection exercise production transitions and their actual effect driver. Include duplicate messages, lost acknowledgements, takeover, reconnect, history expiry, stale LSP results, interrupted snapshots, external file changes, and save/typing races. Restart from surviving storage, never retained pre-crash objects. Inject failures around append, synchronization, checkpoint publication, rename, directory synchronization, and acknowledgement.

Preserve Neovim comparisons for declared matching Vim semantics. Compare text, selections, registers, undo grouping, and modified state through the session route. Preview/execute agreement is Strop's own contract; Neovim is not an oracle for unspecified remote recovery or collaborative undo.

Fuzz actual framing and decoding code. Generated structured streams test resource accounting and cancellation. Loom is reserved for actual shared-memory synchronization, such as cancel-versus-finish credit ownership; a serial reducer needs adversarial event schedules, not an invented threaded replica. Missing tools, exhausted rejection budgets, infrastructure failure, and nonreproducing failures are reported distinctly rather than converted into passing campaigns.

## Problem and observable outcome

Strop's GUI and persistent-session direction introduces protocol, prediction, and recovery boundaries that cannot be justified by a functioning demonstration alone. A visually immediate edit may be absent from the authority; an accepted edit may not be durable; a completed old save may not contain the current buffer. A rewrite can remove accumulated branching, but only if the new design makes those distinctions precise.

The latest direction permits replacing the architecture and dropping backward compatibility. The target is one production session, edit, and host-side service/LSP path across local IPC, WSL, SSH, and a future container adapter. TUI, GUI, and scripted clients consume that path. There is no separate embedded production editor or legacy remote protocol retained to avoid proving the replacement.

The observable outcome is reliable editing with bounded immediate feedback, honest pending/durable/saved status, coherent detach and recovery, and equivalent semantics across frontends and hosts. The [replication RFC](2026-12-04-session-replication-and-recovery.md) supplies the detailed user-visible states. This foundation makes their implementation obligations explicit; it does not declare them delivered.

## Decision and alternatives

### One closed reducer with explicit effects

The reducer accepts closed command/event data and returns a next semantic state, an admitted transaction or refusal, and typed effect requests. Decompose its implementation into modules; "one reducer" does not require a monolithic file. It means there is one mutation admission and publication path, with no alternate destructor, opaque handler pointer, service callback, or transport branch able to change authoritative documents outside it.

Commands resolve against complete edit-relevant state: document identity and revision, mode and pending grammar, active view and selections, relevant registers, undo grouping, and semantic configuration. A bounded versioned resolver snapshot and semantic profile identify the subset needed by each predictable command family. Wire-version agreement alone is insufficient.

Each admitted family also needs independently stated text, modal, register and undo laws. The first slice includes selected-register paste and Insert/Normal transitions followed by undo. Running the same wrong reducer twice establishes neither law; unsupported families are explicitly refused or deferred.

Prediction uses the same eligible transition code. It produces local speculative state and effect descriptions; it cannot execute filesystem, LSP, or process effects. Missing, stale, oversized, or unsupported required state makes prediction wait or decline explicitly. Confirmation reconciles document and resolver state together. Durable checkpoints and recovery retain the semantic state needed to continue editing, not text alone. Uncommitted IME preedit and device geometry remain frontend state.

The authority's effect driver executes typed requests and returns typed completions with request identity, service generation, and freshness policy. One host-side LSP manager serves the workspace; clients do not start parallel language servers or reinterpret their own edit stream for LSP. WSL and SSH change where the same runtime starts and how bytes reach it. They do not add remote variants of editing, language-service admission, or save semantics.

### Causal bases and partial replicas

Use `BaseRef = Confirmed(server-issued read-set token) | After(previous OpId)`. An earlier operation in the same journal's acyclic causal order can name an unconfirmed base without guessing a CommitId or changing a submitted body. Bounded retained predecessor post-state projections cover every required document, view/resolver and configuration version. Admission revalidates that projection against intervening relevant events; `After` never means current state. Failed, revoked or expired predecessors refuse dependent edits and service tails. An unresolved predecessor waits only within explicit queue/time policy; service `after_op` additionally waits for required LSP synchronization.

V1 fixes a bounded prediction context at the confirmed token. Reducer preparation/admission checks actual reads and writes, including dynamic register/macro/undo/configuration dependencies, against that set. Every member validates the complete expected context, rechecks it at commit after any yielded preparation and derives its successor projection only from the admitted transition. Adding another component needs reconciliation and a fresh confirmed context. A change to a later command's document before its predecessor cannot be silently adopted as the client's expected state. Prove this context-closure condition and calibrate omission of a component that only the dependent command reads. Predictor/authority equivalence is up to explicit authoritative identity assignment, not equality of speculative labels with future CommitIds. The conservative whole-context check can cause false conflicts; measure this tradeoff.

A confirmed partial replica distinguishes absent, staging and available documents; prediction is a separate overlay. Absent documents retain latest authoritative version metadata; tail events advance it and invalidate incompatible staged bytes. Activation requires complete bytes at an identified coherent cut plus a bounded contiguous tail and matching read set. Old optional chunks cannot activate a stale document. Expired tails restart hydration or require a fresh checkpoint; commands needing unavailable state wait.

### Concrete crate boundaries

| Boundary | Allowed responsibility | Enforced constraint |
| --- | --- | --- |
| `strop-kernel` | Pure admitted transitions, resource algebra, edit/resolver decisions, and proved store primitives. | Safe, deterministic Rust; closed dependencies; no IO, clocks, runtime handles, toolkit types, or host capability creation. |
| Session/core modules | Typed protocol composition, semantic state, explicit transactions/effects, and bounded continuations. | Depend inward; effects arrive as data or capabilities; no hidden global authority or per-transport editing forks. |
| Host/service edge | Filesystem, persistence, locking, process/LSP ownership, transports, and effect interpretation. | Own and validate effects; return completions through the reducer; do not independently mutate editor semantics. |
| TUI/GUI edge | Input normalization, presentation, local geometry, and the shared predictor's speculative replica. | Consume the same protocol and semantic profile; cannot create workspace service authority. |

These are reviewed boundaries, not a mechanical assignment of every library to Tauten's `core` tier. IO libraries belong at the edge or need a real split. Kernel decisions must remain reachable from production, and exceptions must not move authority into the core merely to satisfy a dependency graph.

[Tauten](https://github.com/tauten-dev/tauten/blob/a1791a562da5044fa0eda82c92b7375287176e8c/README.md) enforces selected clean boundary, dependency, and strictness rules for the new crates with zero accepted baseline. Heuristic findings remain heuristic. Report unexamined scopes as not checked. Do not add `claims.json`, a findings baseline, or receipt inventories solely to adopt its CLI; preserve the existing proof gate of record and reuse compatible Lean helpers directly where useful. [Issue #281](https://github.com/stropdev/strop/issues/281) remains the historical advisory trial and is not retroactively described as adoption or bug discovery.

### Minimal verification stack

**Production safety and reachability: Charon/Aeneas and Lean.** [Aeneas](https://github.com/AeneasVerif/aeneas/blob/main/README.md) targets a subset of safe sequential Rust. Keep the proof-facing code tractable rather than pretending an async runtime is extracted. Lift proved production steps into reachable-state invariants using their actual translation. Compatible [Tauten.Machine helpers](https://github.com/tauten-dev/tauten/blob/a1791a562da5044fa0eda82c92b7375287176e8c/proofs/Tauten/Machine.lean) can supply induction, crash/restart, and quiet-run machinery; they do not supply Strop's world interpretation or prove its host.

**Protocol exploration: one focused TLA+/TLC model.** Model writer grants, operation identities, volatile/durable prefixes, messages, retained history, snapshot fences, and save phases. Start with explicit finite client/document/history bounds. Search delay, duplication, loss, restart, takeover, and interrupted publication. Report completed exploration and its configuration; a bounded or interrupted search is not an unrestricted proof.

Define a projection from concrete Rust state/events to abstract model actions. Replay counterexamples and representative schedules against production and reject drift. This is trace-conformance testing, not a formal Rust-to-TLA refinement proof. [Gripsack #490](https://github.com/gripsack-dev/gripsack/issues/490) provides a relevant precedent for separating extracted-machine reachability from tested host correspondence. Do not duplicate the reducer by hand in Lean to make that boundary disappear.

**Host evidence: properties, faults, fuzzing, and targeted Loom.** Each checks the real implementation at its boundary. None becomes a theorem by being wrapped in a common runner. Do not add Verus, Prusti, Kani, Apalache, or another mandatory lane without a demonstrated unsupported guarantee and an explicit decision about replacement versus duplication.

### Safety and progress are separate

Safety must not assume that the network eventually delivers messages. Old grants stay invalid, duplicate identities do not reapply, and bounded state remains bounded during indefinite delay. Recovery may preserve an unresolved draft rather than promise a result it cannot know.

Progress claims require stated conditions: a stable live authority interval, retained authorization, eventual required message delivery and storage completion, and fair processing. Draining a pending tail additionally needs quiescence or bounded arrivals. Infinite crashes, permanent disconnection, or an endlessly failing disk cannot imply eventual completion.

TLC temporal checks must name their fairness assumptions. Weak and strong fairness are not interchangeable, and stronger fairness must not be inserted merely to pass a property. Use a separate liveness configuration without unsafe reductions; the [TLC documentation](https://tla.msr-inria.inria.fr/tlatoolbox/doc/model/model-values.html) specifically warns against symmetry for liveness. A quiet-run decrease or finite-step bound proves logical progress under its premises, not a millisecond response time.

### Bounded work, framing, and scheduling

Termination is not responsiveness. A transition that eventually scans a huge document can still monopolize the session. Give costly work explicit budgets and resumable continuation data. Continuations carry their state/revision preconditions; cancellation or a stale base prevents late publication. Preparation may be incremental, but transaction visibility remains atomic at the admitted commit boundary.

Define maximum frames, headers, nesting, decoded collections, snapshots, pending edits, and queued requests. Reserve cumulative credits before allocation, accounting for decoder expansion and staging. A serialized-byte cap alone is not a heap bound. Receiver-consumed credits are distinct from accepted, durable, and saved acknowledgements.

The scheduler reserves control progress, chunks bulk work, and gives reliable traffic and replaceable presentation hints explicit policies. A slow attachment cannot indefinitely stall authority or force unbounded history retention. Per-step work and reservation invariants support resource claims; real decoder costs, scheduler behavior, allocation, and ordered-stream head-of-line blocking remain measured or tested boundaries.

### Storage assumptions and unknown external effects

The storage world distinguishes volatile changes, durable records, publication, and crash survivors. A recoverable transaction includes identity, text, semantic state, result and undo metadata. Acknowledgements cannot exceed its storage-confirmed prefix; compaction preserves checkpoint and deduplication floors first.

Journal generations are authority-issued and session-bound. Persist an issued high-water mark, contiguous retired floor and bounded ordered table above it, including retired holes. Holes occupy capacity until the floor advances; full tables backpressure issuance. An explicit policy may retire inactive journals while clients preserve pending drafts. Publication/pruning follows durable issuance, retirement and floors. Never-issued generations, retired journals, below-operation-floor retries and unknown outcomes have distinct responses; retired IDs never register anew. Bounded request-token/attachment scope deduplicates issuance replies; lost replies cannot bypass capacity. Exhausted generations refuse issuance.

State filesystem assumptions explicitly: atomic replacement where provided, file synchronization, directory synchronization where required, lock exclusion, metadata handling, and which unsynchronized writes may survive. A crash relation reconstructs from survivors alone. Tauten's [trust description](https://github.com/tauten-dev/tauten/blob/a1791a562da5044fa0eda82c92b7375287176e8c/proofs/TRUST.md) makes the same distinction: an assumed world law is not proof that a real filesystem satisfies it.

Test the actual persistence adapter and advertised platform/filesystem profiles. Process-kill tests do not establish power-loss behavior. A metadata check followed by rename does not exclude an uncooperative writer between them. Only editor-managed saves pass through the session authority; terminals, tasks, and other programs may change workspace files and require external-change reconciliation.

Non-idempotent effects follow `IntentDurable -> AttemptFenceDurable -> OS dispatch -> ResultDurable`. Intent and fence may share one durability unit. Never dispatch before fence synchronization; consume dispatch permission once despite duplicate completions. A recovered fence without a durable result is `OutcomeUnknown`, even if the process never launched, and cannot automatically replay. An intent without a fence means never dispatched only under the host ordering law. Saves and derived reads retain their own policies; editor deduplication does not establish exactly-once shell effects.

## Compatibility and delivery

The clean rewrite has one production local-IPC/session route and one edit/LSP implementation. WSL, SSH, and later containers are startup/transport adapters. No embedded production bypass, old SSH implementation, or protocol compatibility shim is required. Pure in-process tests remain useful but cannot stand in for real IPC journeys. Unsupported old state must be refused clearly rather than interpreted as the new schema.

Begin with [#387: one deterministic command, transaction and effect machine](https://github.com/stropdev/strop/issues/387). Define admitted state and prove the smallest useful edit/preview/undo/save-request and stale-LSP traces, including their concrete text-store correspondence. Reuse correct proved algorithms where they fit; permission to rewrite is not a requirement to discard them.

[Issue #388](https://github.com/stropdev/strop/issues/388) implements and proves the production protocol-control modules: grants/causal bases, journal lifecycle, snapshot/credit ownership, durable-prefix/save/effect states and crash projection. It also owns the focused TLC model and trace bridge. Typed host completions permit these proofs before real adapters exist; a model alone cannot complete the issue. [Issue #389](https://github.com/stropdev/strop/issues/389) supplies byte-codec correspondence and transport/scheduler drivers; #377 supplies journal/save host qualification. No earlier issue waits for those later implementations to supply its missing proof subject.

The first end-to-end slice crosses real local IPC with one source buffer, one writer, durable acknowledgement, save, undo, detach, and crash recovery. Add one host-side LSP path, then carry the same semantic corpus over WSL and SSH. Extend views, buffers, and services only through the established admission/effect boundaries. Native GUI polish and future collaboration consume this foundation rather than supplying alternate engines.

Correctness gates block on their exact source and supported configuration. Keep proof, completed model exploration, tested host correspondence, and measured performance visibly distinct. Compare approximately p90 input feedback, open/save, large-buffer operations, concurrent bulk traffic, and peak memory on named workloads and comparable hardware. Asymptotic/resource proofs do not replace those measurements; wall-clock timing does not become flaky CI correctness tests.

No lane passes because a tool is absent, a timeout was ignored, or a claim silently became conditional. Scope reductions may defer capabilities, but cannot relabel accepted as durable, omit relevant resolver state, or describe an unproved lowering boundary as verified. The implementation issues own concrete limits, supported host profiles, and completion evidence.

## Decision log and as-built notes

2026-12-05: Drafted for [#386](https://github.com/stropdev/strop/issues/386) following the requested clean rewrite and proof-first direction. No implementation, new theorem, model-check result, or performance measurement is claimed. The earlier Tauten trial and totality issues retain their historical conclusions. This RFC has no foundation dependency on the session design; the implementation depends on acceptance of their combined contracts. Record actual proof boundaries, host assumptions, source changes, and delivery decisions here as work lands.
