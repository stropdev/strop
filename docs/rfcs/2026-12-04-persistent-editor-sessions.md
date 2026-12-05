---
rfc: "2026-12-04-persistent-editor-sessions"
title: "One persistent editor architecture for local, WSL and SSH workspaces"
status: "draft"
implementation: "not-started"
authors: ["tknawara"]
created: "2026-12-04"
updated: "2026-12-05"
issue: "https://github.com/stropdev/strop/issues/391"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: ["2026-12-05-proof-first-session-foundation"]
---

# RFC: One persistent editor architecture for local, WSL and SSH workspaces

## Proof and test obligations

The production foundation is the first implementation deliverable. Define the
state, transitions and claims, implement the smallest production Rust reducer,
and prove its relevant decisions before connecting host effects or frontends.
This is not a plan to build the runtime first and add verification afterward.
The [proof-first foundation RFC](2026-12-05-proof-first-session-foundation.md)
([#386](https://github.com/stropdev/strop/issues/386)) owns the detailed proof
boundary, trust assumptions and schedule bridge for this architecture.

Lean proofs over Charon/Aeneas extraction of shipped Rust are the proof of
record. A theorem must name its production decision, preconditions, arithmetic
and representation bounds, and actual callers. Calibrate it with a source mutant
that violates the intended property. An admission predicate does not establish
system safety if another caller can mutate the document without admission.

| Production obligation | Required claim and calibration |
| --- | --- |
| Closed interaction transition | The proved command fragment satisfies declared text/interaction laws, including register selection and mode/undo boundaries; mutate the selected register or a mode transition. Determinism alone is not semantic correctness. |
| Text-store refinement | Production readers and splice/undo functions implement the specified byte sequence; mutate a piece offset, omit inserted bytes or restore the wrong removed bytes. Valid edit ranges alone do not establish this claim. |
| Mutation admission | Invalid ownership, stale incarnation/epoch/revision or invalid ranges leave authoritative state unchanged; omit each guard in a corresponding mutant. |
| Atomic transaction | Text, edit-relevant interaction state, undo metadata and operation result advance together; mutate publication to omit one component. |
| Retry and retained history | A retained operation cannot apply twice, and an identity below its history floor cannot become new; reapply a duplicate or bypass the floor. |
| Replica reconciliation | Retiring an acknowledged pending prefix preserves the visible result under the stated matching-state premises; retire the wrong prefix in calibration. |
| Durability and save ownership | Durable acknowledgements cannot exceed storage-confirmed state, and a save completion names its immutable snapshot; advance from receipt alone or clear newer dirty state. |
| Bounded execution and framing | Checked arithmetic, resource limits and continuation progress prevent unbounded work in one transition; remove the relevant limit or permit counter overflow. |

The authoritative text store is inside the extracted production proof boundary.
Prove actual chunk lookup, byte iteration/materialization, UTF-8 boundary handling,
replacement lowering and undo replay against the same byte-sequence semantics.
Accepted batches produce exactly the specified splices; refusals preserve the
committed state, and snapshots retain their original bytes. A proof of metadata
with an opaque chunk-to-bytes oracle does not satisfy this obligation. An opaque
Ropey mutation adapter is exploration-only: it cannot satisfy
[#387](https://github.com/stropdev/strop/issues/387) or authorize production cutover.
The declared toolchain, standard-primitive and host assumptions belong in the
foundation RFC; they do not excuse an unproved authoritative storage algorithm.
Existing [#282](https://github.com/stropdev/strop/issues/282) retains the totality,
premise and arithmetic-gap work.

Use focused TLA+ specifications and TLC exploration for ownership transfer,
message loss/duplication, acknowledgement loss, compaction and crash/save ordering.
Check concrete bounded schedules against the production transition system through
an explicit state projection. Model checks and trace conformance are not a proof
that arbitrary Rust executions refine the model; identify that limitation and
all fairness/storage assumptions. The user-directed proof programme permits this
focused model work without reviving the retired assurance inventory.

Use [#281](https://github.com/stropdev/strop/issues/281) for the Tauten adoption
decision: enforce pure-kernel, core and effect-edge dependencies and capability
boundaries where its actual checks apply. Tauten does not replace protocol proofs
or establish transitive effect safety merely through annotations. There is one
proof pipeline and one claim ownership scheme, not competing inventories.

Behavioral checks run the real shared reducer and protocol route. Neovim remains
the differential oracle for declared Vim semantics: text, modes, selections,
registers, repeat, undo and modified state. Preview and execution use the same
resolver and revision preconditions. Source, help, diagnostics, search, Git,
directory and task-output surfaces retain real-buffer behavior. Generated and
shrunk histories cover non-text events as well as mutations.

Host tests cover actual journal writes, flushes, checkpoint publication, save
rename, interrupted compaction, process ownership and restart. Exercise real
local IPC, SSH and Windows-to-WSL connections. Withhold replies to show ordinary
predicted input remains locally responsive; inspect accepted and durable progress
separately. Faults must not manufacture successful acknowledgements or silently
discard pending work. Every correctness/proof lane blocks; no unrun host lane
may be presented as qualified.

Measure approximately p90 input-to-visible-update, throughput, memory, startup,
idle CPU and large-buffer behavior on the same machine under the same load.
The previous embedded release is a comparison baseline used to find regressions,
not an alternative architecture to retain. Timing budgets remain measurements,
not flaky CI gates. Optimize the common path while preserving its contracts.

## Problem and observable outcome

The fixed goal is one persistent editor-session architecture. Local, WSL and SSH
workspaces use the same document, editing, LSP and service wiring. The TUI, GUI
and scripted client use the same codec and dispatcher. The owner authorizes a
clean rewrite and does not require backward compatibility with the old runtime,
wire formats or session schemas.

[Architecture decision #391](https://github.com/stropdev/strop/issues/391) owns
this RFC's disposition. [Epic #371](https://github.com/stropdev/strop/issues/371)
tracks delivery and stays open until its implementation outcomes land. Design
acceptance and epic closure are separate gates.

At the reviewed [v0.80.0 baseline](https://github.com/stropdev/strop/commit/2c5447a43a6c3cbb5ac97c85de7192171be118e4),
[SSH editing](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/remote.md)
keeps the editor local, reads and saves through SFTP, and invokes remote tools
through SSH. The [headless command](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/scripting.md)
is a finite script driver, not a persistent daemon. Existing engine extraction
and draft recovery supply useful implementation knowledge, not a finished
session protocol or justification for retaining parallel service paths.

The outcome is a workspace session that survives a client disconnect. A person
can leave the terminal, attach the native GUI, and continue the same authoritative
documents and editing context. LSP, Git, search, tasks and terminals remain on
the workspace host. Crash recovery reconstructs the declared durable state;
it is distinct from keeping a live process running while a frontend is absent.
The GUI provides a quiet editing space; external harnesses continue to own agent
orchestration.

## Decision and alternatives

### One workspace authority, explicit identities and logical views

Run one serialized authority process per canonical workspace in the host's user
and filesystem namespace. Host-side discovery and locking converge concurrent
starts and transport aliases on that authority. A socket path or PID is a
locator, not proof of ownership. The process owns one document store, an ordered
mutation actor and one host effect broker. It continues independently of the
client or bridge that started it.

`WorkspaceId` identifies the host-resolved workspace. `SessionId` identifies its
durable session. `DaemonIncarnation` changes on restart. `ViewId` identifies a
logical editing context containing tabs/panes, with `PaneId` naming a pane.
`AttachmentId` identifies a transient connection. `DocumentId` survives a rename;
a path is its current binding. Writer epochs fence obsolete authority. These
identities cannot be substituted for one another.

A logical view owns its modal/grammar state, registers, macros/repeat/search
state and pane selections. Reattaching to that view restores its context;
another view has independent interaction state over the same documents. Pixel
or cell dimensions, shaping caches, monitor placement and IME preedit belong to
the frontend. Edit-relevant context commits with text; cosmetic view checkpoints
may lag without changing the meaning of a durable edit.

Initially one attachment holds the workspace mutation grant. Read-capable views
may navigate independently but cannot mutate shared documents without that grant.
Handoff is ordered and fences the former writer before accepting new mutations.
The [collaboration RFC](2026-12-04-collaborative-editor-sessions.md) separately
defines future concurrent-writer behavior; another attachment does not provide
automatic merging or shared undo.

### A closed deterministic reducer shared with prediction

The core transition is an owned, typed operation conceptually shaped as
`step(state, event) -> transition/effects`. Its complete inputs include relevant
documents, interaction context and an exact semantic profile. Physical keyboard
decoding, committed text and revision-qualified pointer actions become semantic
events; process handles, handler closures, GPUI entities and terminal grids do
not cross this boundary.

The closed state includes pending counts/operators, modes, selections, registers,
macros, repeat information, undo grouping, search/find state and semantic
configuration. Non-text events are sequenced because they change later edit
interpretation. Profile changes are explicit state transitions that invalidate
or sequence affected predictions. Protocol agreement alone cannot authorize
different command semantics.

Authority and predictor execute the same Rust transitions. The client maintains
a confirmed base plus a bounded pending tail and predicts only supported commands
whose required state is available. It cannot dispatch predicted host effects.
The authority validates the named base and applies the same semantics. A mismatch
requires reconciliation, never a whole-buffer overwrite of authoritative text.
The [replication RFC](2026-12-04-session-replication-and-recovery.md) owns that
confirmed/pending and acknowledgement contract.

Pipelined commands name either a confirmed semantic token or an earlier stable
operation whose complete required post-state read set the authority can resolve.
They never guess future commit IDs or silently run against current state after
a predecessor fails. Absent documents retain authoritative version metadata;
stale staged bytes cannot become available after a tail change. Activation needs
a complete coherent hydration and bounded catch-up tail before commands use it.

Initially hydrate complete active ordinary source documents within declared
limits. Missing text, stale state or unsupported prediction produces explicit
suspension; it never fabricates bytes or invokes another grammar. Commands
requiring host services wait explicitly while the event loop remains responsive.
Large-document range replication is a later capability of the same protocol.

Total termination is insufficient for responsiveness. Each invocation has bounded
work; large counts, macro expansion and other long computations use checked fuel,
continuations or revision-bound background results. Cancellation and stale-result
admission remain part of the transition model. Do not turn a pure function into
an uninterruptible event-loop stall.

### A proved byte store and measured index refinement

The baseline [`Buffer`](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-core/src/buffer.rs)
owns a Ropey rope. Its [mutation adapter](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-core/src/buffer/mutation.rs)
captures removed bytes, converts byte offsets to character offsets, and calls
Ropey's remove/insert operations. The current [extraction script](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/proofs/extract.sh)
extracts the dependency-free kernel, not that store. Existing geometry proofs
therefore provide useful foundations, not a proof of these applied bytes.

The first authoritative representation uses bounded immutable UTF-8 chunks and
ordered piece descriptors naming checked chunk ranges. Chunk bytes belong to the
proved state; a live chunk identity cannot be rebound to different contents.
Use a flat descriptor sequence first to establish a small, tractable refinement.
Production import, readers, boundary checks, piece splitting, splice construction
and inverse edits share that extracted implementation. Reuse existing proved
algorithms where their premises match; do not replace them with handwritten
models or treat a reference-store theorem as proof of a different implementation.

Preparation constructs replacement descriptors and inverse payloads against an
immutable base. Bound inserted bytes, descriptor work, scans and preparation
allocation, using continuations where needed. Chunk size alone does not bound an
event's work. Recheck admission before publishing the complete transaction; no
continuation exposes partial text or history. Exhausted limits produce typed
refusal without changing committed state.

With `p` pieces, the first representation can require `O(p)` metadata work per
edit even though unchanged text bytes are shared. Measure fragmentation, large
files and sustained edits before making broad production performance claims.
If the qualified workloads require a faster index, prove its lookup, splitting,
concatenation and balancing refine the same byte semantics before production
use. This is optimization of the one architecture, not an embedded fallback or
permission to ship an opaque store. Ropey may serve as an exploration comparison
or disposable derived cache; it cannot supply authoritative editing decisions.

### Explicit transactions and one effect/LSP pipeline

Replace implicit mutation publication with prepare/admit/commit. Current
[`DocumentEdit`](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/transact/capability.rs)
provides `DerefMut` and synchronizes on `Drop`; that mechanism is not the new
authority boundary. Production callers receive no mutable authoritative buffer
outside the commit gateway. Cleanup can abandon preparation, not silently publish
an edit. Typing, paste, undo, redo, reload, collections, formatting and admitted
LSP edits all use the same path.

A committed unit includes checked document changes, resulting revisions,
edit-relevant interaction state, undo metadata, operation identity/result and
effect intents. The authority alone dispatches workspace effects through the
broker. Services perform work asynchronously and return typed, stamped events;
they cannot call back with unrestricted mutable engine access. Native clipboard
and window integrations are explicit frontend adapters for targeted admitted
effects or local presentation, never a speculative workspace-effect route.

Remove separate local/remote configuration discovery, file access and LSP spawning.
For example, the existing [remote LSP path](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/lsp/remote.rs)
disappears: the authority always reads its host's project settings and starts its
host's tools. One LSP lifecycle owns each configured server and its document
version mapping. Reattachment does not reissue `didOpen` or spawn another server.
Committed document changes drive one ordered stream for LSP, syntax and views.

Service requests carry an input barrier so completion, hover, formatting and save
observe the intended preceding edits. Replies name server incarnation, document
identity and revision. Watchers, formatter results and LSP changes enter as
proposals or stamped completions through the same admission rules. A remotely
clean buffer does not authorize replacing client edits still in flight.

Effects have identities and explicit pending/completed/unknown outcomes. A
non-idempotent dispatch requires a durable intent and attempt fence before its
one-use dispatch permission reaches the OS. The two records may share a flush.
Recovery of a fence without a durable result is unknown even if launch never
happened; it does not permit automatic replay. Edit deduplication is not
exactly-once execution of arbitrary external work. Save publication uses immutable snapshots and a per-document
ordered save stream; late completion cannot clear newer dirty state or overwrite
a later save. Atomic in-memory multi-document changes do not imply atomic
multi-file filesystem publication.

### One codec, bounded transport and independent lifetime

Every production client, including local TUI and isolated scripts, traverses the
same codec and dispatcher over actual IPC. Local clients use a host socket. WSL
and SSH bootstrap compatible backend artifacts and establish thin byte-stream
bridges to the authority. No SSH server is required inside WSL. Adapters carry
bytes and lifecycle/error information; they contain no document or service logic.

Start with one reliable full-duplex stream, bounded frames and logical traffic
classes. Cumulative byte credits are scoped to a stream incarnation, monotonic,
overflow-checked and charged against encoded bytes. Reserve bounded control
capacity and schedule classes fairly. Coalesce replaceable views, never drop
user operations. A slow observer cannot stall the writer or create unbounded
history. Control reservation cannot overtake bytes already in a TCP/SSH stream;
bounded frames limit, but do not eliminate, head-of-line delay.

Use immutable text snapshots and deltas rather than whole-rope copies per key or
frame. Group commit amortizes storage flushes while shared prediction supplies
immediate feedback. Optimize this common path; do not add an embedded shortcut,
second local protocol or shared-memory bypass to conceal overhead.

Require exact agreement on the new wire and semantic profile. A mismatch receives
a typed refusal, not negotiated legacy behavior. Bootstrap cannot replace a live
authority or reinterpret its journal with an incompatible executable. Matching
profiles describe shared semantics, not equality of platform-specific binary
hashes.

### Retry, detach and recovery

An operation's stable identity is `(ClientJournalId, sequence)` with a stable
payload identity. Reconnect or grant renewal replaces its authorization envelope,
not its operation identity. Outcome lookup is distinct from mutation admission.
Known operations return their retained result; expired history receives a typed
refusal. Unknown is never treated as proof that an operation did not execute.
Journal identities are authority-issued session-bound generations. Durable
issuance and retirement floors plus a bounded ordered registration table prevent
an expired journal from registering again as new, without unlimited tombstones.

Disconnect detaches a view attachment and leaves the authority, LSP and terminals
running. Explicit stop follows the session's dirty-document and process policy.
No socket EOF or bridge destructor stands for both actions. A runtime crash or
host reboot is different: recover the durable transaction prefix and restart
eligible services. Arbitrary running processes and unflushed local typing are
not promised to survive.

Received, accepted, durable and saved states have distinct meanings. Required
document, interaction, undo and receipt state recover together. Pending client
work remains recoverable under its declared local journal policy until the
authority's durability acknowledgement permits retirement. Saving a file is a
separate barrier and publication operation, not a synonym for retaining an
unsaved draft.

## Compatibility and delivery

The new runtime is the only production path. At cutover delete the embedded TUI
authority and SFTP/remote-service routing, including separate remote LSP logic.
In-process reducer invocation remains useful for proofs and tests only. Preserve
user document files; unsupported historical sessions or journals are refused
without reinterpretation or modification. Migrating old state formats is not a
prerequisite, and no compatibility maintenance is scheduled.

Implement the [proved reducer #387](https://github.com/stropdev/strop/issues/387),
[pure protocol/recovery machine #388](https://github.com/stropdev/strop/issues/388) and
[codec/flow control #389](https://github.com/stropdev/strop/issues/389) under the
foundation contract. The dependency order is closed state/effect definitions and
model exploration, extracted text-store and production reducer proofs,
proved pure protocol/recovery transitions and schedule conformance, codec and
transport adapters, then a minimal
actual-IPC authority with journal/save fault tests. Shared prediction and TUI/script
integration follow, then unified services and real WSL/SSH qualification. Native
rendering work may proceed once view contracts are fixed; the
[GUI client](2026-12-04-native-gui-session-client.md) integrates through the same
qualified client core. Issues own detailed tasks and scheduling.

The first isolated script client imports explicit inputs into a fresh temporary
canonical workspace, runs the same authority binary over the same IPC and journal
machinery, exports explicit outputs and stops its owned resources. A new SessionId
inside the live document store is not isolation. Default execution does not write
back into the live workspace. A later live-workspace script/harness must use that
workspace's existing authority and admission gateway. Concurrent live-editor and
script checks must establish this editor-protocol namespace boundary and absence
of implicit write-back. A temporary workspace does not sandbox arbitrary external
processes running as the same OS user; those remain external filesystem writers
under the effect/change-detection contract. This is not a second engine
mode. Initial authority support is Linux/WSL x86_64; the initial
native GUI is Windows. Native Windows authority, additional architectures,
existing-container adapters and concurrent collaboration remain separately
qualified extensions of these boundaries.

Existing [#47](https://github.com/stropdev/strop/issues/47) owns layout restoration,
[#83](https://github.com/stropdev/strop/issues/83) finder-history ownership,
[#88](https://github.com/stropdev/strop/issues/88) remote Git effect scope and
[#74](https://github.com/stropdev/strop/issues/74) server-initiated `workspace/applyEdit`.
Resolve and integrate those outcomes into the unified model; do not preserve
transport-specific implementations or claim unresolved capabilities delivered.
The former GUI and worker removals remain historical records. This draft records
the requested replacement direction; proof, implementation and release claims
remain tied to actual delivered work.

## Decision log and as-built notes

- **2026-12-04 — Initial draft:** proposed persistent sessions and a native client;
  no implementation was claimed.
- **2026-12-05 — Direction fixed after first review:** one runtime and service path,
  clean rewrite, real local IPC, shared closed reducer/prediction and explicit
  transaction/effect ownership. Removed adoption opt-outs and legacy compatibility.
- **2026-12-05 — Proof-first delivery:** foundations precede host integration;
  source-extracted Lean claims, focused model schedules, boundary enforcement and
  real host tests have distinct responsibilities. Performance measurements guide
  optimization without creating a second architecture.
- **2026-12-05 — Text-store boundary fixed:** immutable chunks and a proved piece
  sequence establish actual byte semantics first; optimized indexes must refine
  those semantics. An opaque authoritative Ropey adapter is exploration-only.
- **2026-12-05 — Independent second review:** tightened causal pipelining, partial
  hydration, journal retirement and durable effect attempts. Assigned protocol
  transitions before their adapters, separated decision #391 from epic #371,
  and defined script isolation as a separate temporary canonical workspace.
- **As built:** implementation remains not-started. Record actual PRs, proved
  claims, host qualification and measured limits when those outcomes exist.
