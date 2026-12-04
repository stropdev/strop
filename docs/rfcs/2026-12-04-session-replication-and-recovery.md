---
rfc: "2026-12-04-session-replication-and-recovery"
title: "Session replication, speculative editing, and recovery"
status: "draft"
implementation: "not-started"
authors: ["tknawara"]
created: "2026-12-04"
updated: "2026-12-04"
issue: "https://github.com/stropdev/strop/issues/372"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: ["2026-12-04-persistent-editor-sessions"]
---

# Session replication, speculative editing, and recovery

## Problem and observable outcome

A persistent editor must distinguish edits visible on a client from edits accepted by the workspace authority, recoverable after a crash, and saved to a file. A socket acknowledgement cannot stand for all four. Otherwise reconnects can duplicate typing, a late save can clear the wrong dirty flag, and a disconnected client can overwrite newer work.

The [persistent-session architecture](2026-12-04-persistent-editor-sessions.md) places document authority beside the workspace. This RFC specifies its replication and recovery contract under [the umbrella epic](https://github.com/stropdev/strop/issues/371). Independently live views and later collaboration are coordinated with [collaborative editor sessions](2026-12-04-collaborative-editor-sessions.md).

The observable outcome is immediate ordinary typing over a deliberately injected 80 ms round trip, reconnect without duplicated accepted edits, preserved pending work, and explicit recovery after daemon failure. Detaching a frontend leaves the session running. Recovering documents after a daemon crash or host reboot is a separate, bounded guarantee; it does not resurrect terminated shells or language-server processes.

The [pinned remote documentation](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/remote.md) describes today's whole-file SSH path and its save-conflict limitations. This proposal does not claim that persistent remote authority or speculative replication already ships.

## Proof and test obligations

Verification follows the [verified foundation](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/rfcs/2026-11-09-verified-foundation.md): prove useful algebra over shipped Rust, test host behavior, and retain checks that protect observable outcomes. No parallel Lean implementation, decorative protocol model, or implementation-shaped test is evidence of correctness.

### Candidate kernel claims

Extract small production admission and transition decisions through Charon/Aeneas and state Lean theorems over that translation. The following names identify proposed obligations, not completed proofs:

| Candidate claim | Required property |
| --- | --- |
| `stale_grant_cannot_mutate` | A mismatched daemon incarnation or writer epoch cannot advance authoritative document state. |
| `operation_commits_at_most_once` | Replaying a retained admitted identity returns its recorded result without another transaction; expired identities are refused. |
| `forgotten_operation_is_not_new` | A sequence below the retained deduplication floor is refused, never admitted as unseen. |
| `confirmed_prefix_preserves_replica` | Under matching state/profile and identical admitted transitions, retiring an acknowledged pending prefix preserves the client's visible editing state. |
| `admission_preserves_bounds` | Accepted batches respect document boundaries, valid position units, sequence ordering, and negotiated resource limits. |
| `save_marker_names_snapshot` | Save completion updates only the marker associated with its immutable document and serialization snapshot. |

Each statement must identify its actual production caller, premises, integer bounds, and extraction coverage. The proof gate must check translation drift and audit assumptions. Calibrate each family with an intentional defect in the shipped decision: accept an old epoch, reapply a duplicate, ignore the retention floor, retire the wrong prefix, or clear dirty state for the current revision instead of the saved snapshot. The corresponding check must fail for the intended reason.

Durable storage is not proved by declaring filesystem writes atomic in Lean. Crash safety, process ownership, transport behavior, and scheduling remain host obligations unless a subsequent accepted design establishes a stronger correspondence.

### Behavioral and host tests

Generate and shrink histories containing edits, duplicate sends, lost acknowledgements, reconnects, takeover, compaction, saves, undo, and external changes. Compare observable documents, pending drafts, revision markers, and recoverability with independently stated laws. Exercise the production state machine; do not duplicate its branches in an oracle.

Inject failure before and after journal append, flush, checkpoint publication, acknowledgement, temporary-file flush, rename, directory synchronization, and save-completion recording. Restart the real daemon and replay its actual journal. Include truncated tails, disk exhaustion, denied writes, interrupted compaction, stale generations, and unsupported schema versions. Controlled race tests cover takeover versus admission, save versus typing, external replacement versus publication, and disconnect versus durable acknowledgement.

Preserve the existing Neovim oracle for declared compatible editing semantics. Local, speculative, and authoritative execution must agree on those cases. Preview must not mutate; preview and execution must identify the same operation and range under unchanged document, selection, and command preconditions. A stale preview must be recomputed or refused, never silently executed against another revision. Neovim is not an oracle for lease, network, or crash behavior.

Latency tests must inject delay and loss into the real client/daemon path. Measure local feedback and remote acceptance separately, including bounded-memory behavior when the connection stops making progress.

## Decision and alternatives

### Authority and identities

V1 uses one authoritative document store and one active writer grant per workspace, with multiple independently live views. A path is not a document identity: renames preserve `DocumentId`. A `WorkspaceId` names authority; durable `SessionId` values name saved sessions; `ViewId` values distinguish views. The host prevents two daemons from independently claiming the same workspace authority.

Every daemon start receives a new `DaemonIncarnation`. Writer grants include that incarnation and a monotonically advancing epoch within it. Restart invalidates previous grants. Admission and takeover run through one ordered authority; issuing a new grant fences old clients before accepting new mutations. Lease expiration uses the authority's clock, never a client's assertion of elapsed time.

Each durable client outbox has a unique `ClientJournalId` and monotonically increasing operation sequence. Resetting that sequence requires a new journal identity. Requests identify protocol version, workspace, session, incarnation, writer grant, operation identity, payload identity, expected document revisions, resolver revision, and semantic profile. Reusing an identity with different content is a protocol error. Gaps, stale grants, unsupported versions, and exceeded limits receive typed refusals.

Per-document revisions describe text histories. An authority commit sequence orders transactions, including operations spanning documents. Wire revisions and cached ranges are qualified by document and incarnation: a RAM-only revision lost on restart cannot alias recovered content. Frames, batches, subscriptions, unacknowledged operations, and retained history have explicit negotiated bounds. Full queues apply backpressure rather than growing without limit.

### Speculative replicas

A client retains confirmed document and resolver states plus an ordered pending transaction list. Its visible editing state is that base with the list applied. Predictable edits use the same pure editing and position-mapping code on client and authority without waiting for a round trip. Rendering, selection feedback, physical layout, and input-method preedit stay local. Preedit becomes a document transaction only when composition commits.

The authority owns confirmed edit-relevant resolver state; clients predict shadows through shared transitions. Each supported command family defines a bounded `ResolverSnapshot`, identified by view, document revision, resolver revision, and semantic profile/version. It includes required mode and pending grammar, active view/selections, relevant register and undo-group state, and configuration such as indentation. Prediction requires matching state, profile, and editor semantics; wire-version agreement alone is insufficient. Missing, oversized, stale, or unsupported required state causes explicit waiting or refusal of prediction. This exposes only the state needed for declared commands, not the entire engine. Confirmed text and resolver shadows reconcile together.

The authority validates expected revisions and applies transactions in order. Confirmation reconciles the result and retires the appropriate pending prefix. A mismatch is evidence requiring resynchronization or explicit conflict handling, not permission to replace the authoritative buffer with the client's text. Commands depending on unavailable text or remote services may wait; the UI must distinguish that wait from ordinary typing.

V1 initially replicates complete ordinary source documents within declared size limits. Large-file ranges are a later capability: every fetched range and index names its revision. Cache misses request bounded text and suspend commands requiring missing content; the client must not fabricate unseen bytes or use indexes from another revision. Cancellation and prefetch limits are part of admission.

A bounded outbox may permit continued disconnected editing as a local draft, visibly pending. Reaching its limit must preserve existing work and stop further speculative growth or provide an explicit draft export. It must not drop older operations. Client-crash recovery requires a local durable draft journal with a stated flush policy; remote durability cannot cover edits never transmitted.

### Acceptance, durability, and save barriers

| State | Promise |
| --- | --- |
| Client-visible | Applied locally; possibly absent from the authority. |
| Accepted | Incorporated into authoritative memory and assigned a revision. |
| Durable | Recoverable under the declared host storage and failure assumptions. |
| Saved | The named document snapshot was successfully published to its file under the declared save guarantees. |

The wire contract distinguishes accepted and durable progress. An implementation may send only durable acknowledgements initially. If it sends earlier acceptance, the client retains recoverable pending data until durable acknowledgement. Persistence failure must not be reported as durability.

A save request carries a barrier through a specified client operation and names the resulting immutable document revision. Its prerequisite transactions become durable before saving starts. Further typing may advance the current revision while that snapshot is written. The save marker retains the saved revision and serialization identity, including encoding and newline policy. Later edits remain dirty unless current serialized content equals the saved baseline; undo back to identical content may clear dirty state without pretending revisions are equal.

Per-document save publication is serialized. A late earlier save must not overwrite a later published save. Takeover must either fence an uncommitted save at publication or preserve its explicit position in the ordered save stream. A status message cannot claim that all current text is saved merely because an older save completed.

### Journal and recovery unit

An authoritative transaction's recoverable unit includes its operation identity and payload identity, resulting revisions, mutations, result, and undo metadata. Commit records distinguish complete units from interrupted tails. Deduplication state and document changes must become recoverable together; otherwise replay can either duplicate an edit or acknowledge an edit that disappeared.

Snapshots include the corresponding commit boundary, document states, undo retention, deduplication high-water marks and floors, and session metadata. Compaction publishes a recoverable checkpoint before deleting required history. The on-disk format is versioned; incompatible versions refuse mutation rather than guessing a migration.

Deduplication is bounded. A retry older than the retained floor receives `HistoryExpired` even when its payload appears plausible. The server does not infer that forgotten means unexecuted. The client must reconcile through a fresh snapshot and preserve uncertain pending work separately.

Undo targets authoritative transaction identities and follows the declared retained history. Reconnection must not create a second undo entry for a replayed operation. Locally cancelling an unsubmitted tentative edit and undoing a committed transaction are different transitions; pending dependent edits must remain coherent. History truncation is explicit and never advertised as unlimited undo.

### Filesystem publication and external mutation

Saving uses an immutable serialized snapshot and a host-specific publication contract. Where supported, write a temporary sibling, preserve required metadata, synchronize its contents, replace the target atomically, and synchronize the containing directory where required for rename durability. A successful rename alone does not establish survival of power loss.

The implementation must state and test separate Linux/WSL and any later Windows guarantees, including filesystem and mount assumptions. Network filesystems or storage that does not honor required synchronization cannot inherit stronger promises. Journal durability and file durability are distinct.

Record save intent and completion so recovery can determine whether publication happened. When a crash leaves uncertainty, reconcile the intended serialization, observed file identity, and baseline; do not blindly repeat an overwrite. Existing external-writer race limits must remain documented unless a host primitive closes them. Checking metadata and then renaming does not create an atomic compare-and-replace against an uncooperative external writer.

Filesystem notifications, formatter output, admitted LSP workspace edits, and reloads enter the same authority. Server-initiated `workspace/applyEdit` follows the admission decision owned by [#74](https://github.com/stropdev/strop/issues/74); this RFC does not enable it. In v1, remote-generated mutations are proposals accepted into the writer's ordered stream. A remotely clean buffer may still have client edits in flight, so a watcher cannot silently replace it. Preserve conflicts and require reconciliation before replacing either version.

### Reconnect and independent views

Reconnect negotiates compatibility, workspace identity, incarnation, writer ownership, and retained history. Replay deltas when the acknowledged base remains available; otherwise install an explicitly revisioned snapshot. Preserve outstanding operations while replacing the confirmed base. Replay only operations whose authority and revision preconditions still hold.

After takeover, a revoked client remains able to inspect its local draft but cannot automatically submit it as current truth. Reconciliation may produce a reviewed patch or separate draft. Whole-buffer overwrite is not a reconnect strategy, and v1 makes no promise to merge arbitrary concurrent writers.

Persist logical open documents, pane trees, anchors, and navigation state per session/view. Clients keep independent dimensions, font metrics, wrapping, focus, scroll position, and transient composition. Sharing document authority does not imply one shared cursor or pixel layout. View checkpoints may lag interaction without delaying text feedback.

Alternatives rejected for v1 are synchronous per-key remote execution, an unbounded optimistic queue, whole-buffer last-writer-wins recovery, and a second independent editing implementation. CRDT or OT-based multiwriter behavior requires its own RFC: conflict semantics, shared undo, selection ownership, and compatibility cannot be inferred from this single-writer protocol.

## Compatibility and delivery

The existing local engine and SSH path remain valid while the persistent-session capability is introduced explicitly. The [pinned workspace](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/Cargo.toml) supplies the starting crate boundaries; this RFC does not prescribe an additional distributed platform or revive retired protocol implementations.

First deliver one document through the real authority: local feedback, grant admission, durable commit, save barrier, undo, detach, reconnect, and crash recovery. Prove its bounded behavior under injected latency before expanding to workspace mutations, session layouts, and range-based replication. Documentation must identify which recovery promises are implemented at each stage.

Protocol compatibility, journal migration, and safe rollback are release decisions. An older client or daemon must fail visibly when a required capability is missing. Automatic deployment must not replace a running authority with an incompatible binary or reinterpret its journal. Bootstrap and process lifetime belong to the sibling architecture RFC.

Acceptance requires the production-kernel obligations, meaningful mutation calibration, Neovim/preview conformance where applicable, and actual host fault/race tests. A passing in-memory simulation alone does not authorize a crash-recovery claim. Scope may be reduced by deferring capabilities while retaining these contracts; silently weakening acknowledgement meanings is incompatible.

## Decision log and as-built notes

2026-12-04: Draft proposal; no implementation or new theorem claimed. Initial scope is one writer authority with independently live views, bounded speculation, and explicit recovery. Maintainer review must choose concrete resource limits, flush policies, undo retention, host durability profiles, and rollout order. Record implementation PRs, measured limits, supported failure guarantees, and deviations here as they land.
