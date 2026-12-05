---
rfc: 2026-12-04-collaborative-editor-sessions
title: Collaborative editing across TUI and GUI sessions
status: draft
implementation: not-started
authors: ["tknawara"]
created: 2026-12-04
updated: 2026-12-05
issue: "https://github.com/stropdev/strop/issues/374"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on:
  - 2026-12-05-proof-first-session-foundation
  - 2026-12-04-persistent-editor-sessions
  - 2026-12-04-session-replication-and-recovery
---

# RFC: Collaborative editing across TUI and GUI sessions

## Proof and test obligations

The [proof-first session foundation](2026-12-05-proof-first-session-foundation.md) is normative. Its one closed production Rust reducer, explicit prepare/admit/commit pipeline, production Lean proofs, focused TLC schedules and Tauten boundary enforcement also govern any future concurrent editing. The initial foundations are [#387](https://github.com/stropdev/strop/issues/387), [#388](https://github.com/stropdev/strop/issues/388) and [#389](https://github.com/stropdev/strop/issues/389). Collaboration does not create an alternate local or remote engine, bypass the real codec/IPC dispatcher, or replace the production proof with an unrelated mathematical editor.

The single-writer proof does not establish multiwriter correctness. Before concurrent implementation, an accepted amendment must define operations, actor and view identity, ordering or merge rules, bounded retained history, compaction and undo. It must state new claims over the production Rust that implements those decisions. Required outcomes include refusal of unauthorized or expired operations without text change; one committed effect for a retained operation identity; agreement of documents after integrating the same authoritative prefix without pending work; valid anchor/range interpretation; and the stated undo and overlap behavior. Agreement of document bytes does not imply equality of independent views or preservation of every participant's intention. Those are separate contracts.

Production collaboration requires [#387's proved concrete text-store foundation](https://github.com/stropdev/strop/issues/387), including actual lowering, read, splice and undo correspondence. Opaque stores such as Ropey are exploration-only and cannot qualify the foundation or production cutover; later index optimizations require the foundation's refinement. Multi-document admission must cover every affected document before a commit changes any of them. This does not establish atomic publication of several filesystem paths. A CRDT, transformation library or new merge routine, if later selected, becomes part of this proof boundary; its name or an external theorem cannot establish correctness of Strop's integration and compaction. Precise calibration mutations and counterexamples belong beside the resulting production claims under the foundation's audit discipline.

Focused TLC schedules should cover the new combinations of actors, overlapping edits, lease or permission changes, reconnect and retention exhaustion. The bridge must replay representative schedules through the actual codec and dispatcher; passing such traces is conformance evidence, not a refinement proof. Host tests cover authentication, real transport and persistence faults and effect dispatch. The native GUI's shaping, input and accessibility assumptions remain those of its [own RFC](2026-12-04-native-gui-session-client.md). This proposal adds no competing catalogue of formal tools.

A decisive witness uses an actual TUI and GUI with separate views: both edit an overlapping region, receive the committed result, reconnect within the declared bounds and undo according to the chosen policy without silently erasing another person's work. The same witness includes an old formatter result and a revoked actor's pending operation. Neovim comparisons remain relevant to matching single-user Vim behavior; they are not an oracle for a new multiplayer undo policy. Input-to-render remains free of `await`; missing semantic context or a blocked operation suspends that action visibly while available presentation continues.

## Problem and observable outcome

[Issue #374](https://github.com/stropdev/strop/issues/374) preserves a future extension of [the persistent-session epic](https://github.com/stropdev/strop/issues/371): two people edit one workspace from different machines, one through Strop's TUI and the other through its native GUI. Each retains their own cursor, modal context, viewport and pane arrangement while seeing shared document changes. The session owner can grant and revoke access without sharing their host account.

The [initial architecture](2026-12-04-persistent-editor-sessions.md) has one active writer and additional views. It is a complete useful product for interface switching and observation. Simultaneous editing adds semantic decisions: what overlapping edits mean, which transaction an undo targets, and whether old pending work remains admissible after identity or permissions change. Adding another socket does not decide those questions.

This RFC is a future design record, not a commitment to ship collaboration with the first daemon or GUI. It does not select a CRDT, operational-transformation library, public relay, account service, arbitrary offline merging or a new agent harness. The delivery target is a declared shared editing contract, with independent personal interaction, rather than merely displaying a second cursor.

There is relevant prior art: [Kakoune's multi-client server sessions](https://kakoune.org/why-kakoune/why-kakoune.html), [Neovim's external UI protocol](https://neovim.io/doc/user/api-ui-events.html) and [Zed's concurrent project editing](https://zed.dev/docs/collaboration/overview). They establish useful precedents without implying identical ownership, undo or recovery semantics. Strop's own choices remain subject to the production foundation above.

## Decision and alternatives

### Extend one closed semantic system

The same pure reducer is compiled into the authority and eligible client predictors. Future collaboration extends its explicit command, state and result vocabulary and the same prepare/admit/commit pipeline. It does not add an opaque merge callback, a client-specific command interpreter or a separate multiplayer service that can mutate buffers around admission. All participants and scripts use the same codec and dispatcher over actual IPC. Local, WSL and SSH remain bootstrap and byte-transport adapters.

A session is the durable shared workspace context. A `ViewId` identifies a logical editing context and its panes; a `PaneId` identifies one pane. Attachments are transient connections. An authenticated actor can own more than one view and can reconnect through another attachment. An old attachment or actor identifier is not itself authority to edit. The future identity design must bind these relationships explicitly to current capabilities and revocation state.

| Shared authoritative state | View-owned semantic state | Frontend-local presentation |
|---|---|---|
| Documents, document identity and committed changes | Selections, mode and pending grammar | Shaping, pixels or cells and rendering caches |
| Retained transaction/transform history and durability boundaries | Registers, macros, repeat/search context and command prerequisites | Native focus, IME preedit and device clipboard |
| Workspace services and saved-file watermarks | Logical pane arrangement and navigation context | Window placement, scale and scroll presentation |

This preserves the initial architecture's view ownership. A second person does not inherit another view's registers, incomplete command or clipboard merely by joining the session. Edit-relevant view changes commit with their document effect. A participant can explicitly follow another view, but independent interaction is normal. Remote cursors refer to semantic anchors and revisions, never a foreign pixel rectangle or terminal cell.

Prediction requires exact equality with the negotiated semantic profile for that view and command, plus its required document and resolver state. It does not require identical OS executables. Modal state, queued work and transaction history have declared bounds. Macros and other lengthy commands use the shared reducer's bounded continuations, with explicit rules for intervening edits and renewed admission. There is no unrestricted client macro evaluator or second grammar for operating during a disconnect.

Hydration follows the same protocol as single-writer editing: the active ordinary document is complete within declared limits, and the necessary resolver context is present before arbitrary editing. A partial viewport may paint but cannot invent missing text. Commands needing absent state wait visibly. Presence and cosmetic view updates may have replaceable delivery semantics; admitted editing operations retain their ordered recovery contract. One slow participant must not grow queues without bound or block everyone else's control traffic.

### Select concurrent semantics when the outcome warrants them

Single-writer handoff remains the baseline. Observers can inspect the workspace and a new writer can take over through the declared lease contract. This deliberately provides no simultaneous typing and avoids imposing unused concurrency machinery on the first release.

For simultaneous writers, one option is a central authority that orders revisioned edits and applies a specified transformation over retained history, refusing unsupported conflicts. Another is an operation/data model with CRDT semantics, including identity growth, deletion metadata, compaction and undo. This RFC selects neither. The decision must be supported by concrete overlap traces, memory bounds, measured latency and the ability to prove the actual integration. Server authorization and workspace effects remain necessary under either choice.

An initial collaborative release may require writers to remain connected to one authority and admit edits only within a bounded history window. A disconnected client can preserve a local draft without acquiring a right to merge it automatically. Once a required history prefix has been compacted, the authority must return the declared recovery or reconciliation outcome, rather than interpreting an old operation as a fresh edit. Longer-lived offline branches would require a separate decision with explicit merge behavior and storage limits.

Preview is preparation against identified state. Execution may reuse it only while the reducer's preconditions hold; otherwise the shared pipeline re-resolves or refuses visibly. A preview made before another actor's edit cannot authorize overwriting that edit. This preserves the shared resolver guarantee while acknowledging that the authoritative state can change before admission.

### Undo and host effects

A future contract must define whether undo selects an actor's most recent eligible transaction, a view's action or an explicit shared history entry. Its overlap rule must state how compensation preserves or conflicts with later edits. Restoring an old whole-document snapshot over another participant's work is not an implicit fallback. The history must record the ownership and grouping required by the selected rule, and compaction must state which undo guarantees remain available.

Only the authority dispatches workspace effects and runs language servers, filesystem operations and tools. There is no client LSP and no separate local service path. Formatting, server-initiated workspace edits, harness proposals and external disk changes enter the same closed decision pipeline with provenance and revision preconditions. A host process is not exempt from admission because it runs beside the authority. Native client effects, such as a clipboard change, are explicitly targeted and admitted; prediction cannot execute them.

A shared document commit and a filesystem save are different events. Multi-document editing does not establish a cross-file disk transaction, and an external tool can modify files outside the editor's save path. Results follow the common reconciliation policy. Accepted, durable and saved states retain the [recovery RFC's](2026-12-04-session-replication-and-recovery.md) distinct meanings. If an external effect may have happened but its result was lost, recovery reports the unknown outcome rather than inventing success or blindly replaying a potentially non-idempotent action. Reopening the session does not promise arbitrary process resurrection.

### Identity and capabilities

A tunnel to the owner's session is adequate for the initial personal product; inviting another person introduces a new authorization boundary. The future design must bind an authenticated principal to capabilities and carry revocation through reconnect, deduplication and pending-work recovery. Reading documents, editing them and executing host tasks are separate powers. Presence must not expose another view's private command text or local clipboard.

The selected mechanism may use a trusted tunnel or explicit invitations without requiring a public relay. Whatever the transport, the same authority enforces the same decisions. The design must state how the host owner grants access, how a client learns that access ended, and what remains recoverable locally after revocation. A recoverable draft does not override changed permission.

## Compatibility and delivery

This future work builds on the authorized clean rewrite. There is no legacy CLI, wire or session-format compatibility requirement, and there is no embedded production fallback. Preserve user files and recovery data; refuse unsupported formats before altering them instead of silently migrating or discarding them. The previous release is a performance baseline, not an alternate collaboration backend.

Protocol negotiation must distinguish observing, writer handoff and concurrent editing and require the exact semantic profile for the selected behavior. An incompatible client is refused with an actionable explanation; it must not interpret a multiwriter history as though it owns every edit. This requirement does not obligate the rewrite to emulate an earlier wire protocol.

The proof-first, session and replication decisions are prerequisites. An end-to-end mixed-interface delivery also requires the [native GUI](2026-12-04-native-gui-session-client.md). Before implementation acceptance, an amendment must select the concurrency semantics and define overlap, undo, authorization, replay and compaction outcomes with the witness described above. Publication or merging of this draft does not constitute maintainer acceptance or a claim that concurrent proofs exist.

The first server and GUI must ship as useful single-writer products even if collaboration stays deferred. Scheduling belongs to [#374](https://github.com/stropdev/strop/issues/374) and future linked work. Deferral should preserve the rationale and identify the missing decision or demand; it should not turn an exploratory record into a release promise.

## Decision log and as-built notes

2026-12-04: Initial future collaboration draft recorded concurrent TUI/GUI editing and unresolved merge, identity and undo decisions. Implementation had not started.

2026-12-05: Reworked to depend on the proof-first clean rewrite and the same closed reducer, prepare/admit/commit pipeline, codec and real IPC used by every frontend. Clarified view-owned modal state, bounded prediction and continuation requirements, server-only workspace effects and unknown-effect recovery. No concurrency algorithm or CRDT was selected. The RFC remains draft and implementation remains not-started.
