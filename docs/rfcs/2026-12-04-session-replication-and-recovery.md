---
rfc: "2026-12-04-session-replication-and-recovery"
title: "One bounded session protocol for commands, replication and recovery"
status: "draft"
implementation: "not-started"
authors: ["tknawara"]
created: "2026-12-04"
updated: "2026-12-05"
issue: "https://github.com/stropdev/strop/issues/372"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: ["2026-12-05-proof-first-session-foundation", "2026-12-04-persistent-editor-sessions"]
---

# RFC: One bounded session protocol for commands, replication and recovery

## Proof and test obligations

The [proof-first foundation](2026-12-05-proof-first-session-foundation.md) is a prerequisite to implementation. These are proposed obligations, not completed proofs. The proof of record is Lean over production Rust extracted by the pinned Charon/Aeneas pipeline. Admitted public transitions require totality or established premises, matching arithmetic semantics, an axiom/extraction audit and semantic calibration mutants. A handwritten network model does not prove the shipped parser or reducer.

| Production obligation | Required property | Calibration defect |
|---|---|---|
| Framing and typed decoding | Bounded input consumes exactly its declared bytes or returns a typed error; arithmetic cannot overflow; encoding/decoding preserves admitted messages. | Allocate before checking length; accept a truncated field or split UTF-8 boundary. |
| Closed command transition | Matching document/resolver state, profile and command satisfy the declared command laws; prediction executes no host effect. | Omit a register/configuration update or dispatch an effect from prediction. |
| Authority and operation identity | A current grant is required for a new mutation; a retained identity has at most one committed semantic result; expired operation or journal identities cannot become new. | Ignore incarnation, change a retained payload, or discard an issuance/retirement floor. |
| Causal base resolution | A pipelined predecessor resolves to the complete required document/view/configuration read set, with no guessed commit identity or substitution of current state. | Bind a dependent command to the wrong predecessor or ignore an intervening configuration change. |
| Snapshot and partial replica | A complete required checkpoint and contiguous tail produce the corresponding authoritative projection; absent/staging/available documents obey version coherence. | Install old optional bytes after a tail change, apply twice, or miss a change across checkpoint creation. |
| Budget and credit conservation | Allocation/send requires a reservation; completion, cancellation and reset release ownership once; counters cannot wrap. | Double-release on cancel/finish or accept an old generation's credit. |
| Durable recovery | Durable acknowledgement implies recoverable text, edit-relevant resolver/undo state, operation identity and result together under declared storage assumptions. | Acknowledge before synchronization or persist text without replay identity. |
| Save publication | Completion identifies the immutable serialization actually published; later edits cannot become falsely saved. | Set the saved marker to the current revision on an older callback. |
| Service freshness | A result belongs to the right authority, service incarnation, request and document policy; input barriers are respected. | Send an LSP request before preceding edits or accept a replaced server's result. |
| Non-idempotent dispatch | Only a durable attempt fence can produce one dispatch permission; recovery without a durable result is uncertain and cannot replay automatically. | Dispatch before fence synchronization or issue permission twice on a duplicate completion. |
| Bounded progress | Reducer turns and scheduling rounds have stated work bounds; eligible streams progress under declared fairness and transport assumptions. | Run an entire unbounded macro in one turn or starve eligible traffic. |

The mutation claim includes the actual text-store application and refinement to sequence semantics. Valid edit intervals alone do not prove the applied bytes. The first authoritative store uses bounded immutable UTF-8 chunks and ordered piece descriptors, with actual production chunk lookup, readers, splice lowering and undo inside the extraction/proof boundary. An opaque Ropey or equivalent mutation adapter is exploration-only and cannot satisfy the foundation or authorize production cutover. Pure-function determinism alone does not prove correct editor behavior.

One small TLA+/TLC model explores authority, snapshots, credits, loss, retries, takeover, crash and compaction. Report finite configurations and fairness. Project real reducer/effect traces into model actions and replay counterexamples against production. This correspondence is tested, not a claimed Rust-to-TLA refinement theorem. Code safety and reachable-state invariants are proved over extracted Rust transitions.

Safety must tolerate arbitrary delay and disconnect within the failure model. Eventual acknowledgement requires retained authorization, a sufficiently stable authority, eventual transport/storage progress and fair scheduling. Draining a queue additionally requires quiescence or bounded arrivals. Logical progress does not establish millisecond latency.

Host qualification drives the actual codec, storage adapter and bridges: fragmented/oversized frames, stalled readers, snapshot cancellation, repeated credits, truncated journals, failed synchronization, takeover during save, lost replies and restart. Recover from surviving bytes, never pre-crash objects. Fuzz real edge decoders; generate and shrink command/failure histories. Use Loom only for actual custom synchronization. Neovim remains the oracle for declared matching Vim behavior.

## Problem and observable outcome

[Issue #372](https://github.com/stropdev/strop/issues/372) defines the single wire/state contract under [epic #371](https://github.com/stropdev/strop/issues/371). Local TUI, Windows GUI through WSL, SSH clients and isolated script clients must reach the same command interpreter, transaction boundary and host-side LSP path. Bootstrap and transport differ; editing semantics do not.

Supported editing should respond locally while bulk history streams. Detach should preserve a live session; recovery should preserve the declared durable state. A complete client buffer must never authorize overwriting newer work. The 2026-12-05 revision permits a clean rewrite: legacy CLI, wire and journal compatibility are not requirements. Remove the SFTP/local-editor route and embedded production bypass at cutover. Leave unsupported recovery formats and user files intact.

### Rex and the earlier multiplexer work

The relevant product is [Rex from Superlogical](https://mitchellh.com/writing/superlogical). Its [official API reference](https://www.superlogical.com/rex/docs/reference/api) documents snapshot/event sequence fencing, closure after an event backlog exceeds 8 MiB, separate structural view revisions, and one-use tickets for block-data connections. These are useful precedents. The public documentation inspected on 2026-12-05 did not establish a complete current framing, credit or terminal-replay specification. The detailed rules below are Strop's proposal.

Earlier Roamux brainstorming contributes bounded buffering, application flow control, checkpoints and independently scheduled history. An editor additionally needs semantic transactions, modal state and undo. PTY bytes or a screen cannot replace that checkpoint. Rex's [program resume protocol](https://www.superlogical.com/rex/docs/build/program-resume) supplies restart hints; it is separate from durable editor transactions and arbitrary process-memory recovery.

## Decision and alternatives

### One codec and reliable transport contract

Choose one reliable, ordered, full-duplex byte stream initially. Local Unix sockets, WSL stdio bridges and SSH stdio bridges deliver the same frames to the same dispatcher. Transport failure never falls back to local filesystem access or another LSP implementation. QUIC, public listeners and HTTP services are unnecessary for the first slice.

Start with a fixed magic preface and bounded Hello. Thereafter use a 24-byte little-endian frame header:

| Field | Bytes | Meaning |
|---|---|---|
| payload_len | 4 | Payload bytes only; checked before reservation/allocation. |
| kind | 2 | Closed message tag in the negotiated schema. |
| flags | 2 | Defined bits only; unsupported required behavior is refused. |
| stream_id | 4 | Logical stream; zero is connection control. |
| generation | 4 | Stream reset generation qualified by attachment identity. |
| frame_seq | 8 | Contiguous sequence within stream/generation. |

Use explicit typed encoders/decoders over bounded slices: fixed-width scalars and bounded length-prefixed fields, without recursive generic object graphs. Ordinary commands fit one frame. Large snapshots, paste data and transaction payloads use reserved immutable staged objects; only a complete sealed object can enter an admitted command. Partial staging never changes a document. This is one small codec, not a new schema framework.

The initial profile proposes a 64 KiB payload cap and 16 KiB bulk chunks. They are finite starting constants, not measured optimums. Before codec acceptance, the profile must also fix finite aggregate limits for control/live queues, outboxes, stages, decoded containers, documents and undo. Account for representation overhead and simultaneous checkpoints; serialized length alone does not bound heap usage. Exhaustion causes the class-specific refusal, backpressure or resynchronization.

Invalid tags, lengths, encodings, ranges or frame sequences fail the affected connection/stream under a declared reset rule. Never scan arbitrary corrupted bytes for a new frame. Counters stop explicitly before overflow. Compression and shared-memory bypasses are deferred unless measurement justifies their additional proof boundary.

### Version and identity domains

Hello exchanges schema ID, semantic-profile ID and limits. V1 requires exact supported schema/profile equality, not identical executable hashes across operating systems. The profile identifies command semantics, position rules and shared interpretation algorithms. Effective configuration has its own revision; matching software does not imply matching indentation.

| Identity | Purpose |
|---|---|
| WorkspaceId | Host/user-bound authority over a canonical workspace, enforced by discovery and locking. |
| SessionId, ViewId | Durable named sessions and independent logical views sharing one document store. |
| DaemonIncarnation | Fresh per process start; invalidates old effects and grants. |
| AttachmentId | One connection; qualifies streams, generations and credit counters. |
| WriterGrant | Current incarnation and writer epoch; one mutating client initially. |
| ClientJournalId, op_seq | Session-bound authority-issued journal generation and monotonic operation number; resetting the number requires a newly issued generation. |
| DocumentId, CommitId | Stable document identity and immutable version; rename retains identity. |
| ServiceInstanceId, RequestId | Host service incarnation and particular effect/request lifecycle. |

CommitId must never alias lost volatile state: use origin incarnation plus a monotonic commit counter. Recovered durable versions retain their original IDs; new commits use the new incarnation. Document/resolver versions, layout revision, event position and frame sequence are distinct domains.

A stable operation body contains its command/proposal, semantic profile and expected document/semantic preconditions. OpId and payload identity survive reconnect. The separate renewable authorization envelope contains attachment, incarnation and grant. Grant renewal must not change the identity of previously submitted work.

Authenticated OutcomeQuery(OpId) reads a retained result without mutation. Readmission requires a current grant and valid stable preconditions. An ID reused with another body is an error. Below-floor identities return HistoryExpired; forgetting a result never makes an operation new. Outcome discovery and executing an operation are separate actions.

Journal registration is bounded too. Persist a per-session issued-generation high-water mark, a contiguous retired-generation floor and a bounded ordered table between them. Return a registration only after its issuance is durable. Active entries retain operation receipt/floor state; out-of-order retired entries keep their slots until the floor can advance. Persist retirement and the new floor before pruning. A full table backpressures issuance or explicitly expires an older registration under the declared draft/recovery policy. Counter exhaustion is a typed refusal, never wraparound.

A generation above the issued high-water mark was never issued; one at/below the retired floor is expired; a retired table entry is also expired. An active journal with a below-operation-floor identity differs from an active operation with an unknown outcome. A missing entry within the issued, non-retired range is invalid/unknown and refused, never registered as new. Repeated issuance requests use a bounded request token within their attachment scope; a retained duplicate returns the same registration. Lost replies/reconnections may consume slots, but cannot bypass the cap or resurrect a retired generation. A client must retain its issued identity or accept explicit recovery into a new journal, not relabel an old retry as new work.

### Stable causal bases for pipelined commands

Use `BaseRef = Confirmed(StateToken) | After(OpId)` in the immutable operation body. A confirmed token identifies an authority-issued semantic read-set projection. `After` names an earlier operation in the same journal's causal chain, never a forward reference or a cycle. The authority resolves it from the predecessor's retained post-state receipt, including every document, logical view/resolver and configuration version required by the dependent command. Admission rechecks those relevant versions against current state. It does not interpret `After` as permission to run on whatever state happens to be current.

For V1, the confirmed token fixes a bounded prediction context: an identified set of document/view/configuration components and their expected versions. Reducer preparation/admission enforces that every operation's actual reads and writes stay within that context, including dynamic register, macro, undo and configuration dependencies; a client declaration alone is insufficient. Validate the entire expected context at admission and again at commit after any yielded preparation, then derive its successor projection only from that admitted transition. A command needing another component must reconcile and obtain a fresh confirmed context first. It cannot borrow a document's newly discovered authoritative version from A's result when the client predicted B against older bytes. This conservative rule covers a change before A as well as between A and B, without adding a per-field dependency language. It may reject a chain because an included component changed even when the immediate command did not use it; measure that explicit false-conflict tradeoff. Contexts, projections and their retention count against the same finite budgets.

For example, two keystrokes sent before either reply use `A: Confirmed(T)` and `B: After(A)`. The client predicts both through the shared reducer. The authority allocates actual commit identities and returns the mapping; neither client guesswork nor rewriting B's submitted body is required. A mode-only predecessor works the same way. If a required unrelated document changed between A and B, B receives a stale-base outcome.

The predictor/authority equivalence claim compares semantic results up to the explicit mapping from speculative labels to authority-assigned identities. It does not require a client to manufacture a future CommitId.

Bound the pending causal chain and the retained post-state projections needed to resolve it. An unresolved predecessor waits only within declared budgets. A failed, expired or unavailable predecessor explicitly refuses/suspends its dependent edit and service tail; no dependent request runs against an alternative base. Grant loss prevents new mutation admission. Missing required bytes or host-dependent results suspend prediction until a fresh coherent token can be obtained. A new proposal after refusal gets a new identity; already submitted bodies remain stable across grant renewal.

### Closed commands and explicit commits

The pure reducer has a closed command/event schema and the complete edit-relevant state: documents/revisions, per-view mode/selections, pending operators/counts, registers, repeat/macros, undo grouping, search state and semantic configuration. Non-text transitions are sequenced too; leaving Insert mode cannot be an untracked local action.

Preparation returns an explicit transition plan: read preconditions, text/semantic deltas, undo metadata, result and effect descriptions. Admission checks authorization, revisions, bounds and reservations. Commit publishes the semantic transaction atomically in memory. Frontends and services cannot acquire mutable documents or publish changes from a destructor.

Authority and predictor call the same reducer. Prediction applies supported pure transitions to a shadow and never executes filesystem, LSP, process or durable-storage effects. A host-dependent command creates an explicit pending request while the UI loop remains responsive. Only the authority dispatches eligible host effects and feeds typed completions into the same reducer.

Each turn has bounded work. Large counts, macros, searches and multi-document preparation use explicit continuations or revision-bound jobs. A continuation carries and revalidates semantic preconditions. Preparation can be chunked; an advertised atomic transaction cannot become partially visible edits. Ordinary supported typing does not await a round trip.

Start the store with a safe flat sequence of piece descriptors to establish actual byte semantics quickly. Unchanged text stays shared, but an edit may still require O(p) metadata work for p pieces. Charge and stage that work under the same budget. A balanced index, compaction or faster reader must prove refinement to the established chunk/piece denotation before becoming authoritative. The first representation is a proof target, not a claim of final performance; representative long-edit and large-file workloads determine the required optimization before production qualification.

### Traffic classes and credit ownership

| Class | Examples | Rule |
|---|---|---|
| Control | Credits, cancellation, refusal, resync, grants and acknowledgements | Reliable; bounded reserved capacity independent of bulk credit. |
| Interactive semantics | Commands/results, active-document commits, required resolver changes | Reliable; no silent dropping or command-changing coalescing. |
| Bulk state | Checkpoints, inactive documents, history, staged payloads | Reliable within a transfer generation; cancellable/restartable. |
| Presentation hints | Hover, superseded decorations, optional presence | Replaceable complete values under a declared key; no mutation authority. |
| Terminal content | PTY output and terminal checkpoints | Ordered within an incarnation; bounded retention with explicit reset, never arbitrary byte loss. |

Each data stream has cumulative receiver-consumed counters scoped to attachment/stream/generation. Count encoded header plus payload bytes consistently. Accept only monotonic consumed counters no greater than sent bytes; duplicates are harmless. The send limit is checked consumed + negotiated_window. Reserve before enqueue. Reset explicitly discards the old generation's credits/queues; a stale credit cannot free another generation's reservation.

Credit means the receiver released a flow-control reservation. It does not mean an edit was accepted, durable or saved. Transfer ownership explicitly between decoder, dispatcher, staging and semantic model under their separate budgets. Cancellation and completion must have one release owner.

Use a work-conserving byte-deficit scheduler across eligible interactive/bulk streams, with a bounded urgent-control burst and reserved control capacity. The profile specifies fixed positive quanta and maximum frames per turn, covered by scheduling claims. Control flooding is limited; an eligible bulk stream must progress while the transport does. Focus can adjust weight without changing semantic ordering. Bound outstanding transport bytes as well as application queues.

This addresses application-level backlog. It cannot let control overtake bytes already sent through TCP/SSH or eliminate retransmission stalls. Measure those limitations. A future transport may offer independent physical streams without changing session semantics.

Detach a slow observer with ResyncRequired when its bounded live tail expires; it cannot pin all history. The writer has a bounded pending/durability window too. Exhaustion stops further growth or preserves an explicit draft. Never silently discard accepted edits.

### Atomic attachment and progressive hydration

Attach selects session/view and requests a checkpoint plus subscription. The authority establishes one immutable semantic cut and retains the ordered tail after it. SnapshotBegin declares cut, generation, manifest, document/resolver versions and budgets. Chunks identify object/offset/size; SnapshotEnd seals the required object set. Old-generation chunks cannot complete a new checkpoint.

Install only after required objects and semantic consistency checks succeed. Apply the subsequent contiguous tail exactly once. Events arriving before installation consume the catch-up budget. Gaps, expired tails or overflow require a fresh snapshot, never skipped semantic changes. Incomplete staging cannot replace a valid replica.

Prioritize the active ordinary source document and required resolver/configuration state, then other open buffers and history. A viewport may paint earlier. V1 arbitrary speculative editing requires the complete active document, needed register/undo state and caught-up semantic checkpoint within declared limits. A visible page alone cannot authorize a whole-buffer motion. Range-based large-document replication is a later proved capability.

Each confirmed document replica is `Absent(latest_version)`, `Staging(cut, version, generation)` or `Available(version, bytes)`; the speculative overlay remains separately derived from that confirmed base. Applying the global tail to an absent document advances its authoritative version metadata; it does not pretend to apply a byte delta. A relevant tail change invalidates incompatible staged optional bytes. Thus a client can advance its global event cursor without claiming all documents are materialized. Every available document and edit-relevant resolver field in the confirmed base must match the projection at that cursor.

Activation of an absent document requests complete bytes at an identified semantic cut and a bounded contiguous catch-up tail. Install only when the hydrated bytes and required read-set versions agree with the client's current coherent projection; do not roll back other documents or install an old cut's bytes after skipping their changes. If the tail expires, staging is cancelled/restarted or a fresh semantic checkpoint is required. Old-version/generation chunks cannot promote a document to available. A multi-document command remains unavailable until its entire required read set is coherent. V1 chooses this metadata-plus-rehydrate policy rather than retaining unlimited deltas for absent buffers.

A command's declared read set determines whether additional documents or register content are needed. Required undo state is part of hydration; optional history presentation can stream later. Writer handoff fences the old grant and establishes the new semantic boundary before mutation resumes.

### Prediction and reconnect

A client holds a confirmed semantic base, bounded pending operation list and speculative state produced by the shared reducer. Matching confirmations retire a prefix without duplicating work. Reconcile text, mode, selections, registers and other edit-relevant state together. Missing/stale command state prevents prediction; schema/profile mismatch prevents attachment.

Maintain a separate recoverable outbox until durable acknowledgement or the declared local durable-draft policy permits retirement. Retiring accepted operations from the speculative list does not erase their recovery bytes. Remote persistence cannot protect edits never transmitted; unflushed local keystrokes are not promised to survive client power loss.

Reconnect authenticates, queries outcomes, identifies authority/history, obtains an appropriate grant and installs checkpoint/tail. Known outcomes do not execute again. Unknown operations can be admitted only while their stable preconditions hold. A RAM-only base lost in a crash is not invented. Revocation, expired history or mismatched state preserves pending work as a draft or reviewable patch. V1 does not merge arbitrary offline branches or replace server text with a full client buffer.

Undo names transactions and group boundaries. Cancelling unsent work, compensating accepted pending work and undoing committed work are distinct transitions. Retry cannot create a second undo entry. Retention is finite. The [collaboration RFC](2026-12-04-collaborative-editor-sessions.md) must establish multiwriter transformation and selective undo before adding concurrent writers.

### Acceptance, durability and saves

| State | Promise |
|---|---|
| Visible | Applied locally, possibly absent from the authority. |
| Accepted | Incorporated into authoritative memory with an identified semantic result. |
| Durable | Recoverable under declared storage/failure assumptions. |
| Saved | The identified serialization was published under the save contract. |

The recoverable unit contains stable operation identity/body, text delta, edit-relevant resolver/configuration state, undo metadata, result and required effect intent. Necessary semantic state cannot use the looser cosmetic-view checkpoint policy. Window placement and cosmetic scroll can lag; state needed to interpret the next edit must recover consistently with text.

Append complete bounded journal units and advance the durable prefix only after required synchronization. Group commit is permitted; acceptance and durability remain separate messages. Compaction publishes a recoverable checkpoint, replay floors and boundary before deleting old log segments. Reserve journal/pending capacity before changing memory. Storage failure never produces a durable acknowledgement.

Save carries an input barrier and selects an immutable document/serialization snapshot. Prerequisite transactions become durable before publication. Serialize saves per document. Write a temporary sibling, apply metadata policy, synchronize, replace atomically where supported and synchronize the directory where required. Record intent/completion so restart can reconcile uncertain publication. Rename alone does not promise power-loss durability; check-then-rename is not atomic comparison against an external writer.

The saved marker identifies the published serialization. Later edits remain dirty unless equality with the saved baseline follows from the text-store contract. An old callback cannot mark the current revision saved. Takeover fences an unpublished save or preserves its ordered place. Terminals, tasks and external editors may still change files; only editor-managed saves follow this publication route.

### One LSP path and explicit external effects

The workspace host owns LSP roots, configuration, processes and document-version mapping. Use one discovery/spawn/synchronization implementation. Frontend reattachment neither reopens every LSP document nor creates another service connection. Local and remote differ only in the host running this broker.

A request following speculative typing includes after_op plus document/selection context. Resolve the barrier using the same retained causal read-set rules above. The authority waits asynchronously for admission and LSP synchronization to the required version, then sends it; a failed/expired predecessor explicitly fails the dependent service request. Response envelopes preserve request identity, service incarnation and captured document/revision policy. A late result cannot borrow the current revision on arrival.

Unversioned LSP notifications are not exact-revision evidence. State their weaker presentation/invalidation policy; they cannot authorize exact-revision edits. Formatter output, reloads, collections, admitted LSP edits and harness proposals use the same prepare/admit/commit gateway. [#74](https://github.com/stropdev/strop/issues/74) retains the product decision about admitting server-initiated workspace edits.

Effects have an instance/request identity and retry class. Retry derived reads under fresh preconditions. For non-idempotent shell/task effects the sequence is `IntentDurable -> AttemptFenceDurable -> dispatch -> ResultDurable`. Intent and fence may share a durable unit/flush. The production transition consumes an eligible dispatch permission once, only after the host confirms fence synchronization; duplicate persistence completions or requests cannot produce another permission. No OS dispatch may occur before that fence.

After restart, a recovered fence without a durable terminal result is `OutcomeUnknown`, even when the crash happened before actual launch. An intent without a fence means never dispatched only under the stated host ordering contract. Unknown attempts are reconciled or explicitly abandoned; they are never automatically replayed. This is a conditional at-most-once dispatch discipline that permits zero launches, not exactly-once external execution. Saves retain their separate publication/reconciliation protocol. Restart does not restore arbitrary process memory.

## Compatibility and delivery

The new runtime is the sole production path. No legacy wire reader, old-journal shim, SFTP mode or embedded production bypass remains for compatibility. Exact supported schema/profile matching refuses incompatible clients clearly while preserving active work and persisted data. Install new binaries side by side; never replace a live authority behind its clients. Upgrading stored work needs a deliberately supported export/import or coordinated stop; unsupported migration is not invented.

Accept the foundation [#386](https://github.com/stropdev/strop/issues/386), architecture decision [#391](https://github.com/stropdev/strop/issues/391) and this protocol before implementation completion. The delivery epic #371 is not a design-acceptance dependency. The proved text/command reducer is [#387](https://github.com/stropdev/strop/issues/387). [#388](https://github.com/stropdev/strop/issues/388) then implements and proves the pure protocol/recovery transitions: journal/grant lifecycle, causal bases, partial replicas, credits, durable prefix, saves and effect fences, alongside the focused model and concrete trace harness. These are production modules with typed host completions, not a handwritten stand-in for future code.

[#389](https://github.com/stropdev/strop/issues/389) supplies the bounded codec and transport driver over those transitions; [#377](https://github.com/stropdev/strop/issues/377) supplies actual journal/save adapters and their host qualification. Build one real-IPC source-document session, shared prediction and one service/LSP path before broadening interfaces and hosts. Later adapter qualification cannot be claimed complete by an earlier abstract-host trace. Scheduling and task breakdown remain in issues.

The previous release is an optimization baseline, not an alternative architecture chosen after disappointing measurements. Measure visible feedback separately from acceptance/durability, plus allocation, encoding, hydration, large text, concurrent history and peak memory. Optimize representations/scheduling while retaining proof contracts. Wall-clock latency is measured; bounded memory/work is proved where production accounting supports it.

## Decision log and as-built notes

- **2026-12-04 — Initial draft:** single-writer replication and recovery proposal.
- **2026-12-05 — Maintainer-requested revision:** clean rewrite and one local/WSL/SSH path are fixed goals. First-review feedback adds closed modal state, explicit commits/effects, bounded turns, stable operation identity across grants, one LSP lifecycle and honest external-effect outcomes.
- **2026-12-05 — Independent second review:** specify causal predecessor bases, durable effect attempt fences, absent/staging/available replica invariants and bounded durable journal registration/retirement. Assign pure protocol/recovery transitions to #388 before codec/host adapters; separate architecture acceptance #391 from delivery epic #371.
- **2026-12-05 — Evidence boundary:** Rex claims are limited to official documented behavior. The framing, credits and editor checkpoints here are Strop proposals. No theorem, model run, codec, runtime qualification or benchmark is claimed completed.
