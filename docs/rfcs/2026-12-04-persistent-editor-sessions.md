---
rfc: "2026-12-04-persistent-editor-sessions"
title: "Persistent editor sessions with local, WSL and SSH clients"
status: "draft"
implementation: "not-started"
authors: ["tknawara"]
created: "2026-12-04"
updated: "2026-12-04"
issue: "https://github.com/stropdev/strop/issues/371"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Persistent editor sessions with local, WSL and SSH clients

## Problem and observable outcome

Strop should let a person return to an editing session from either its terminal
frontend or a native GUI. Closing a window, losing SSH or putting a laptop to sleep
should detach that frontend while the workspace session continues on its host.
Open documents, unsaved edits, undo, logical panes and running language servers
belong to that session. The GUI provides a quiet space for deliberate editing and
practice; agent orchestration remains the responsibility of external harnesses.

This is a proposed change to session ownership, not a description of today's
remote mode. At the reviewed baseline,
[`2c5447a`](https://github.com/stropdev/strop/commit/2c5447a43a6c3cbb5ac97c85de7192171be118e4)
(v0.80.0), the [SSH implementation](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/remote.md)
keeps the editor local, uses SFTP for files and SSH commands for tools, and installs
nothing on the host. Its connection lifecycle is not a persistent remote editor.
The existing [headless command](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/scripting.md)
runs a finite script against the real editor, disables session persistence and
shuts down its terminals when the script finishes. It is not a session daemon.

There are useful foundations. [Engine extraction](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/lib.rs)
already separates editing orchestration from the terminal frontend. Existing
[project restoration](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/editor.md#sessions)
restores local files and some navigation/history, but excludes splits, marks,
registers, SSH files, terminals and unnamed buffers. Separate
[draft recovery](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/recovery/mod.rs)
preserves eligible unsaved text up to the last completed durable checkpoint.
Neither currently implements the requested complete session lifetime.

The observable outcome is one editing session that a user can detach from and
reattach to through a local socket, WSL or SSH, using either frontend. Authoritative
edit admission, LSP, Git, search and terminal processes execute beside the workspace.
Permitted speculative editing uses the same pure implementation on the client,
with compatible resolver state and explicit limits. Local use
also crosses actual IPC; there is no separate embedded production route whose
different behavior disguises protocol defects. Supported crash recovery is stated
separately from uninterrupted survival of a client disconnect.

## Proof and test obligations

These obligations precede the design because a visually convincing reconnect is
insufficient evidence that edits, ownership and saves are correct. The
[production-kernel discipline](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/AGENTS.md)
applies: move decisions into shipped Rust, translate that code through
Charon/Aeneas, state Lean claims over the translation and calibrate each claim
with a mutant of the production decision. Do not create a handwritten protocol
model and present its proof as proof of the implementation.

The following are candidate claim names, not assertions that these functions or
proofs already exist. The replication RFC owns their precise state and premises.

| Candidate production claim | Observable guarantee | Required counterexample mutation |
| --- | --- | --- |
| `session_admission_rejects_stale_writer` | An obsolete writer epoch or session incarnation cannot authorize a mutation. | Remove the epoch/incarnation comparison from production admission. |
| `document_admission_preserves_revision` | A positional edit is admitted only against its stated document revision or an explicitly supported transformation. | Admit a stale revision without transformation. |
| `receipt_replay_does_not_reapply` | Retrying an identified operation within retained receipt history cannot apply it twice. | Let a known operation pass into application again. |
| `durable_ack_requires_committed_prefix` | A durability acknowledgement cannot exceed the storage-confirmed operation prefix. | Advance the durable watermark from receipt or application instead of storage completion. |
| `detach_preserves_session_ownership` | Detaching a frontend cannot become a request to terminate its session or owned services. | Route detach through the stop transition. |

The receipt claim requires explicit retention and unknown-outcome behavior; it is
not an unbounded exactly-once promise. Frame admission, bounds and identity
decisions should join the kernel only where production actually calls them.
Host effects need their own tests: proofs cannot establish that a filesystem
flush completed, an SSH tunnel survived or an operating-system process detached.

Behavioral verification must drive the real engine through the production
session API. Run representative and generated Vim sequences through both the
existing Neovim differential oracle and the new client route, comparing text,
selections, registers, undo and modified state. Preserve the preview/execute
resolver contract. Files, search results, Git views, help and terminal inspection
remain real buffers with the existing motions and actions, not frontend-only
widgets with different editing rules.

Real host journeys must cover bootstrap, attach, detach, reconnect, save conflicts,
pending LSP replies, partial frames, stale views, interrupted saves and server
termination. A dropped client must not kill a terminal or LSP owned by a live
session. Restart tests must distinguish recovered editor state from restarted
processes. Storage fault injection checks the actual persistence adapter and
the advertised acknowledgement level. Tests must cross real local IPC, a real
SSH server and the Windows-to-WSL bridge where that bridge is claimed supported.

Performance is an adoption decision informed by measurements. Compare the
candidate with the current embedded baseline at approximately p90, on the same
machine under the same load: input-to-visible-update, local open/save, large
buffers, search under typing and idle resource use. Also measure delayed and
interrupted remote connections. Publish methodology and regressions. Timing
budgets are measurements, not blocking CI gates; correctness checks still block.

## Decision and alternatives

### One engine library, an independently owned session runtime, two clients

Keep `strop-engine` as reusable editing logic. A session runtime owns an engine
instance, its event loop, services, durable state and client attachments. TUI and
GUI clients render semantic views and send admitted actions. The runtime is not
a renamed terminal renderer, and extracting it does not make it an agent harness.

One authoritative document store exists per workspace. Named sessions and views
may preserve different arrangements without creating another document authority.
Workspace identity
includes its host/user context and resolved root; a PID, transport connection or
displayed path alone is insufficient. Concurrent discovery/creation must converge
on one mutation authority, using host-owned locking and checked identity. This
does not eliminate external file writers: the existing changed-on-disk refusal
and explicit override behavior remain necessary.

Initially, one attached client holds mutation authority. Reader attachments may
observe only the capabilities the protocol grants. Writer transfer is explicit
and invalidates the previous writer's epoch. A second window does not silently
become a second independent editor for the same session. Simultaneous
collaborative editing requires the separate
[collaboration proposal](2026-12-04-collaborative-editor-sessions.md); attach alone
does not provide its concurrency semantics.

The session runtime owns documents, their revisions, undo and restorable logical
tab/pane trees scoped to named sessions/views. Each attachment has an explicit
view identity for focus, cursor/selection and
viewport state. Commands that depend on a view name it; one client's resize must
not rewrite another client's geometry. Restorable view intent can persist with
the session, while terminal cells, GUI pixels, shaping and hit testing remain
presentation concerns. Existing [issue #47](https://github.com/stropdev/strop/issues/47)
continues to own current tab/split restoration; this epic integrates that work
instead of creating a competing persistence schema.

The current boundary still contains
[cell geometry](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop/src/render/mod.rs)
and [cell-based mouse reports](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-core/src/frontend_input.rs).
The proposal therefore requires a semantic presentation boundary, not simply
serialization of today's terminal frame. Preserve intentional Vim display-column
semantics while separating them from toolkit layout. Frontend caches are derived
views, never a second authoritative document or independently connected LSP model.

### Same session semantics, transport-specific startup

Local clients connect to an actual local IPC endpoint. A WSL adapter selects a
distribution/user and reaches the same runtime there. An SSH adapter uses the
user's SSH authentication and reaches that runtime on the remote host. Discovery,
compatible artifact installation and transport establishment vary; document,
action, reconnect and lifetime semantics do not.

Bootstrap installs a compatible, verified backend into a per-user location when
needed, then discovers or creates the requested session. Installation, session
identity and an attachment's lifetime are separate. Concurrent installers,
interrupted transfers, incompatible clients and missing platform artifacts must
produce deterministic outcomes without disturbing a running session. Protocol
errors never trigger an unrequested upgrade or kill-and-replace of active work.

The runtime must survive the connecting SSH or WSL bridge. An owned host service
or equivalent correctly detached process holds that lifetime; retaining a child
only until its stdio pipe closes is not persistence. Service execution remains
the current straightforward local execution inside that host: filesystem calls,
LSP processes, Git, search and PTYs beside the files. No second SFTP implementation
is needed inside an engine editing its own host's workspace.

A later adapter may enter an existing container and connect to the same session
service. This does not restore container provisioning, image building or a
devcontainer management product. Linux/WSL x86_64 is the initial engine envelope.
A native Windows GUI does not imply a native Windows server, other host
architectures or supported container adapters already exist.

### Disconnect survival and crash durability are different contracts

A client disconnect leaves the live session and its services intact. An explicit
stop request closes the session using its dirty-document and running-process
policy. A socket EOF cannot stand for both actions.

A runtime crash or host reboot loses in-memory processes. Recovery reconstructs
the committed editor state and restarts eligible services; it cannot resurrect an
arbitrary running terminal command or promise that a language server's process
memory survived. Define received, applied and durable operation watermarks and
show pending/disconnected state honestly. The
[replication and recovery RFC](2026-12-04-session-replication-and-recovery.md)
owns replay, deduplication, checkpoints, unknown outcomes and acknowledgement
guarantees. Saving a project file and durably retaining an unsaved draft remain
distinct actions.

The finite `strop headless SCRIPT` contract remains useful. Route it through the
session API using an isolated ephemeral session, with persistence disabled and
owned resources shut down at script completion. It must not attach implicitly
to a person's live session. Pure in-process engine tests remain appropriate;
they do not replace integration tests of the real local IPC production path.

### Strongest alternative: keep the embedded editor and current SSH mode

The present architecture has fewer processes, no local IPC round trip and no
remote backend installation/version negotiation. It is already shipped and
tested. A GUI could be added without making persistent sessions the default,
and ordinary terminal users may gain little from another runtime process.

The proposed architecture earns its extra machinery only if it supplies valuable
detach/reattach, shared frontend semantics and remote workspace ownership while
remaining responsive and understandable locally. Network-authoritative edits
also introduce latency; a nonblocking client event loop does not remove RTT.
Measured results may require changing the design or retaining today's default
while the session route remains experimental. This RFC proposes that evaluation;
it does not declare the conclusion in advance.

## Compatibility and delivery

Develop the session API and runtime as an explicit experimental route before
default migration. Keep the existing TUI editing behavior and finite headless
CLI contract. The GUI work follows the
[native client RFC](2026-12-04-native-gui-session-client.md), consuming the same
protocol rather than defining another backend.

The current no-install SSH route remains supported until the session replacement
demonstrates the existing user journeys and an acceptable installation/connection
experience. Replacing it requires an explicit accepted migration decision and
updated documentation. Do not silently convert a file-opening command into a
remote installation, or retain two permanent implementations without a clear
product reason. Record comparison evidence before choosing the default.

Execution locality does not automatically enlarge supported operations. Existing
issues retain ownership of their outcomes:
[remote finder-open history #83](https://github.com/stropdev/strop/issues/83)
decides its project identity and persistence without polluting local ranking;
[remote Git write scope #88](https://github.com/stropdev/strop/issues/88)
decides status/stage/commit/branch ownership and refusal rules independently of
existing remote history reads; and
[server-initiated `workspace/applyEdit` #74](https://github.com/stropdev/strop/issues/74)
decides support and reviewed admission without bypassing revision checks.
[Tab/split restoration #47](https://github.com/stropdev/strop/issues/47) continues
to define its session format and missing-file behavior. Integrate their accepted
outcomes into this architecture; placing services on a remote host must not
silently mark those decisions resolved or expand their scope.

The [November worker removal](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/rfcs/2026-11-10-one-editor.md)
removed a remote service/deployment platform, while the
[GUI retirement](https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/docs/rfcs/2026-11-09-verified-foundation.md)
removed an unshipped frontend and unused protocol. Those decisions remain
historically accurate. A resident complete editor has a different purpose from
the old remote worker, but that distinction does not justify restoring its
entire implementation. This draft supersedes neither decision automatically.

Issues own implementation tasks, sizing, release picks and acceptance evidence.
Acceptance of this design should identify the exact decisions amended and the
supported migration scope. Publishing or merging this draft does not constitute
maintainer acceptance. External harnesses continue to own agent scheduling
and orchestration; a session API can expose precise editing operations without
making an agent panel central to either frontend.

## Decision log and as-built notes

- **2026-12-04 — Draft:** records the requested persistent-session direction and
  the current v0.80.0 baseline. No runtime, protocol, GUI or deployment support is
  claimed delivered by this document.
- **2026-12-04 — Required evaluation:** local production use crosses real IPC;
  compare it with the embedded baseline before default adoption. Timing results
  inform that decision and do not become flaky CI timing gates.
- **2026-12-04 — Scope boundary:** one mutation authority initially; collaboration,
  additional server platforms and entry into existing containers require their
  own implemented and tested capabilities.
