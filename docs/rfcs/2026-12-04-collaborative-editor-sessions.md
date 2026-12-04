---
rfc: 2026-12-04-collaborative-editor-sessions
title: Collaborative editing across TUI and GUI sessions
status: draft
implementation: not-started
authors: ["tknawara"]
created: 2026-12-04
updated: 2026-12-04
issue: "https://github.com/stropdev/strop/issues/374"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on:
  - 2026-12-04-persistent-editor-sessions
  - 2026-12-04-session-replication-and-recovery
---

# RFC: Collaborative editing across TUI and GUI sessions

## Problem and observable outcome

[Issue #374](https://github.com/stropdev/strop/issues/374) preserves a future extension of [the persistent-session epic](https://github.com/stropdev/strop/issues/371): two people on different machines edit a shared workspace, one in Strop's TUI and one in its native GUI. They see each other's edits while retaining their preferred rendering, keyboard workflow, cursor, viewport and pane arrangement. A session owner can grant and revoke access without requiring collaborators to share a host account.

The initial [session architecture](2026-12-04-persistent-editor-sessions.md) proposes one active writer and additional views. That is already useful for switching interfaces and reviewing a session. This RFC distinguishes that product from simultaneous editing. A second connection to an ordered stream does not resolve what two overlapping edits mean, whose change an undo targets, or whether a disconnected participant may replay old edits after permission has changed.

This is an exploratory design record, not a commitment to deliver multiplayer editing with the first server or GUI release. It preserves the goal and decisions that would make it reviewable later. It does not choose a transformation algorithm, CRDT library, public relay, account service, voice chat, arbitrary offline collaboration or a new agent harness. The single-writer system must remain a complete useful product if this proposal is deferred.

There is established prior art. [Kakoune describes a server editing session with multiple attached clients](https://kakoune.org/why-kakoune/why-kakoune.html). [Neovim provides an external UI protocol](https://neovim.io/doc/user/api-ui-events.html). [Zed supports concurrent project editing with visible participant cursors](https://zed.dev/docs/collaboration/overview). These are relevant precedents, not evidence that their semantics are identical to this proposal. Strop's intended result is a coherent shared editing contract across its own terminal and graphical interfaces, not a claim to have invented client/server editors.

## Proof and test obligations

No concurrent-editing kernel exists by virtue of this RFC. The algorithm decision must first specify its state, admitted operations, history-retention limits and host assumptions. Only then can the maintainer accept precise claims over the Rust implementation extracted through the repository's Charon/Aeneas-to-Lean pipeline. A handwritten model that is merely similar to the shipped resolver is insufficient.

Candidate obligations are:

| Decision | Required claim once defined | Calibration mutation |
|---|---|---|
| Admission and actor rights | An operation with a revoked actor epoch or insufficient capability leaves authoritative document state unchanged. | Omit the epoch or capability predicate. |
| Ordering and replay | Replaying a retained operation returns its recorded result without a second text effect. Operations older than the history floor are refused, not treated as new. | Advance text while retaining the previous deduplication watermark, or admit an expired operation as unseen. |
| Revision transformation | Transforming an admitted edit against a retained history prefix produces valid ranges and the declared result, or explicitly refuses it. | Leave an offset unchanged across an insertion before its range. |
| Replica agreement | Replicas that have integrated the same authoritative committed prefix and have no pending local operations have equal document state. | Drop or reorder one operation without detecting the sequence gap. |
| Stable anchors | A surviving anchor resolves according to documented insertion affinity and deletion policy, independently of viewport geometry. | Reverse the equal-position insertion tie-break or leave a deleted anchor dangling. |
| Selective undo | An actor's undo compensates for the selected transaction according to the chosen overlap rule, preserving other actors' changes where the contract requires it. | Restore an old whole-buffer snapshot over another actor's insertion. |
| Multi-document changes | An in-memory document transaction is admitted against the declared revisions for every affected document, or leaves all of them unchanged. This does not claim atomic publication of multiple filesystem paths. | Validate only the first document. |

Replica agreement is not by itself a proof of intention preservation or usable undo. Those terms need concrete definitions and counterexamples for the chosen algorithm. If a CRDT is selected, its actual implementation, compaction rules and integration boundary need an appropriate proof and test argument; naming the algorithm is not evidence.

Host tests cover authentication, stream framing, revocation during reconnect, bounded queues, durable replay, process failure and filesystem behavior. Deterministic schedules exercise simultaneous insertion at one position, deletion overlapping insertion, undo after another participant edits the range, multi-buffer rename, formatter results based on an old revision, duplicated messages and a client reconnecting beyond the history floor. A real TUI/GUI journey must show distinct cursors and layouts while both display the same committed documents. Existing Neovim comparisons remain the oracle for the matching single-user Vim behaviors; Neovim is not an oracle for an unspecified multiplayer undo policy.

Preview remains a read-only resolution against identified state. An edit may execute the same result only while its revision and relevant preconditions still hold. Otherwise the operation must be re-resolved or refused visibly; a preview over revision A cannot authorize overwriting revision B. Ordinary locally resolvable typing and view feedback do not wait for a network round trip. Commands requiring missing content or remote computation may wait explicitly; bounded queues preserve existing pending work when progress stops. The client event loop must remain responsive. Histories, collaboration panels and conflicts remain real buffers where they are editing surfaces.

## Decision and alternatives

### Preserve a boundary, not an unfinished collaboration engine

The initial protocol should distinguish session, document, actor, client attachment and view identity where these are needed for ownership, retry and writer handoff today. It should carry explicit revisions and typed mutation admission. It should not add unused collaboration subsystems, generic event buses or speculative extension hooks solely to accommodate this RFC.

A participant is not a socket. One person may reconnect through another attachment or switch from TUI to GUI. A participant may have several views with different geometry. The future authentication design must decide which attachments represent the same actor; possession of an old client identifier is not sufficient authorization.

| Shared session state | Participant or view state | Frontend and device state |
|---|---|---|
| Documents, committed edits, document identity, workspace services | Cursor/selections, navigation history, preferred pane layout, presence, undo ownership | Fonts, shaping, pixels or terminal cells, native focus, IME preedit, local clipboard |
| Transaction history and retained transform information | Private command entry and input mode unless explicitly shared | Window placement and display scale |
| Saved-file watermarks and applicable diagnostics | Optional follow-another-view mode | Rendering caches and speculative working replica |

The exact scope of registers, macros, marks and command history requires a decision before concurrent editing ships. Initial single-writer session state must not silently become a globally shared clipboard or a shared modal-input stream. View following is explicit and reversible; independent views are the ordinary case. Remote selections are anchored in document state, not another client's pixel or cell coordinates.

### Choose concurrency semantics before choosing a library

Three alternatives remain open:

1. **Single writer with handoff.** Keep one mutation authority lease and allow observers. This has the smallest correctness surface, supports TUI/GUI switching, and may satisfy much of the demand. It does not permit two people to type simultaneously.
2. **Central authority with revisioned transformations.** The workspace server establishes order. A client submits an operation with its base revision, and a defined transformation maps it over intervening commits or refuses an unsupported conflict. Central authority simplifies admission, but stale ranges, insert ties, deletes, selections and selective undo still need an explicit algorithm.
3. **CRDT-backed editing.** Choose a suitable operation/data model for concurrent replicas, including identifier growth, deletion metadata, compaction, actor lifecycle, undo and protocol upgrades. This can support broader offline scenarios, but those guarantees must be designed rather than inferred from the acronym. Server-side authorization and filesystem writes still need an authority.

Doing nothing beyond single-writer attachment is the strongest baseline. The decision must be justified by concrete collaborative editing traces, implementation complexity, memory growth, measured latency and the repository's proof obligations. It must not be driven by an assumption that a later feature needs a distributed database from the first release.

An initial concurrent release could require all writers to remain connected to one authority and retain only a bounded transform history. A disconnected client may keep a recoverable local draft without acquiring permission to merge it automatically. Arbitrary long-lived offline branches would be a further decision with their own reconciliation interface and storage limits.

### Undo, services and external changes

Each committed mutation records its actor and undo grouping. The product must decide whether undo means a participant's most recent eligible edit, an explicit shared history action, or another declared rule. A transaction that now overlaps another person's work may require a compensating edit, conflict presentation or refusal. Whole-document rollback over other people's changes is not an acceptable hidden fallback.

Language-server workspace edits, formatting, harness proposals and external disk changes enter the same mutation authority with provenance and revision preconditions. They are not trusted concurrent writers merely because they run on the host. [Issue #74](https://github.com/stropdev/strop/issues/74) remains the owner of deciding server-initiated `workspace/applyEdit` admission. File rename, multi-buffer edits and save barriers need a coherent workspace transaction contract; independent per-file success must not be described as an atomic project edit.

Only the session authority publishes editor-managed saves. Tasks, terminals and other host processes may modify files; those changes follow the external-change and reconciliation contract. An edit's visibility, durability and saved-file status keep the distinct meanings defined by the [replication RFC](2026-12-04-session-replication-and-recovery.md). The UI may show that another participant has unsaved or pending work without pretending that a matching rendered buffer is already on disk.

### Identity and capabilities

The first remote session can rely on its owner's local permissions and SSH access. Inviting another person introduces a different boundary. A future design must bind an authenticated principal to session capabilities and preserve revocation across reconnect and retry. Editing a buffer, reading workspace files and running a terminal or task are separate permissions; sharing editing access must not accidentally grant arbitrary host execution.

The design need not start with a public listening service or cloud relay. A trusted tunnel or explicit invitation transport may be adequate, but the selected mechanism must describe how identity reaches the session and how the host owner reviews access. Presence and cursor events should not leak private command text or the device clipboard. Limits must prevent one slow attachment from stalling other clients or growing history without bound.

## Compatibility and delivery

This proposal depends on the persistent-session and replication decisions; a complete mixed-interface delivery also depends on the [native GUI client](2026-12-04-native-gui-session-client.md). It is deliberately outside their initial single-writer slice. No currently supported command gains multiplayer behavior, and no previous RFC is superseded by a draft.

Protocol negotiation must distinguish observing, writer handoff and concurrent editing. A single-writer client may attach only in a compatible mode; it must not interpret a multiwriter history as though it owns every edit. A format migration must preserve existing unsaved work and undo or explain an explicit unsupported transition before modifying it. Unknown capabilities should produce an actionable refusal, not a silently degraded authority rule.

Before implementation acceptance, the chosen alternative must define overlapping-edit behavior, per-actor undo, permission scope, replay and compaction bounds, and a deterministic mixed TUI/GUI witness. Delivery is an end-to-end outcome: two authorized people can make concurrent edits, reconnect under the advertised limits, undo according to the stated policy and save without silent overwrite. Visualizing a second cursor alone does not complete it.

Scheduling and any implementation breakdown belong to [#374](https://github.com/stropdev/strop/issues/374) and its future linked issues. Grooming may retain the design while deferring implementation indefinitely. If scope is cut, record which user workflow remains valuable, the missing prerequisite and the reason for deferral; do not erase the design rationale or turn an unscheduled idea into a release commitment.

## Decision log and as-built notes

- **2026-12-04 — Draft proposed.** Records the maintainer's requested future TUI/GUI collaboration direction and the unresolved concurrency decisions. Implementation has not started. Neither publication nor merging this draft constitutes maintainer acceptance.
