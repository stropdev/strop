---
rfc: 2026-12-04-native-gui-session-client
title: An optional native GUI for persistent editor sessions
status: draft
implementation: not-started
authors: ["tknawara"]
created: 2026-12-04
updated: 2026-12-05
issue: "https://github.com/stropdev/strop/issues/373"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: ["2026-12-05-proof-first-session-foundation", "2026-12-04-persistent-editor-sessions", "2026-12-04-session-replication-and-recovery"]
---

# RFC: An optional native GUI for persistent editor sessions

## Proof and test obligations

The [proof-first session foundation](2026-12-05-proof-first-session-foundation.md) governs this frontend. Its production Rust-to-Lean proofs, focused TLC fault schedules and Tauten boundary enforcement are prerequisites for the shared editing path. The foundation work is tracked by [#387](https://github.com/stropdev/strop/issues/387), [#388](https://github.com/stropdev/strop/issues/388) and [#389](https://github.com/stropdev/strop/issues/389); this RFC adds the graphical boundary, not another proof programme. A rendering prototype may proceed in parallel, but production editing may not bypass an unproved core through a toolkit editor or an embedded legacy engine.

The GUI's proof obligations begin at the actual input lowering functions. The production adapter must turn captured native input into the closed command vocabulary consumed by the shared reducer. A stale document, view, pane, composition owner or layout context must be rejected or explicitly re-resolved. A committed text event must produce one admitted operation, not both a key-derived edit and a text-derived edit. Cancelled composition must leave editing state unchanged. Accepted production editing requires [#387's proved concrete text-store foundation](https://github.com/stropdev/strop/issues/387), including its actual lowering, read, splice and undo correspondence. Equality of an intermediate command record is insufficient. Opaque stores such as Ropey are exploration-only and cannot qualify the foundation or production cutover; store indexes may be optimized only through the foundation's required refinement.

Position conversion must preserve the declared logical boundary across native UTF-16 ranges and Strop's UTF-8 text representation, refusing invalid or split encoded characters. Grapheme selection and bidirectional hit testing must respect the rendered surface while retaining the declared logical motion semantics. These claims depend on specified native callbacks and shaped geometry. Lean does not establish Windows event delivery, correct shaping or accessible presentation; those remain named host assumptions with native tests. Mutation calibration must break a captured-context check, duplicate a text commit or accept an invalid conversion and cause the corresponding claim to fail.

Frontend equivalence means that an admitted logical command over the same declared state has the same text, modal-state, register, undo and preview effects in TUI and GUI. It does not equate mouse coordinates across surfaces. Conformance traces must pass through the real adapter, codec, IPC dispatcher and reducer, rather than invoke a convenient in-process engine directly. Neovim differential cases continue to check Strop's declared Vim behavior. Source, help, search, directory, diagnostic and task-output editing surfaces remain real buffers with navigation, selection and source identity.

Native Windows qualification exercises composition start, update, commit and cancellation; dead keys, AltGr, repeat, focus transfer and clipboard replacement; UTF-16 surrogate pairs, combining marks, emoji sequences, tabs and mixed-direction text. Late composition must not insert into a newly focused buffer or become Normal-mode commands. Accessibility tests inspect roles, names, text, selections and actions, followed by real Narrator journeys. Rendering checks cover 100%, 125%, 150% and 200% scaling, movement between monitors with different scales, fallback fonts, optional ligatures and light and dark palettes.

Input-to-render never crosses an `await`. Deterministic tests stall host effects and transport progress while available local rendering and eligible predicted transitions continue within their limits. Missing command prerequisites and exhausted outbox capacity cause a visible suspended action without losing pending work or freezing the event loop. Stale responses cannot overwrite newer state. Input latency, frame times, long-line behavior, memory and idle CPU are measured under comparable load on the same machine. The previous release is a performance baseline only; timing distributions are reported measurements, not CI timing gates.

## Problem and observable outcome

Strop should offer a quiet graphical place to edit code, read a problem, run examples and inspect results. The terminal remains a first-class frontend and a primary home for Strop. The GUI adds precise typography, flexible spacing, native input and accessible presentation to the same editing semantics. Agent orchestration remains a separate application concern.

The first supported slice is a native Windows window attached to a persistent Strop authority in WSL. A user opens source, edits, previews and executes a change, copies text through the Windows clipboard, runs a small task and closes the window. Reattachment to the live authority restores accepted session state. After authority restart, recovery guarantees only the declared durable prefix; locally pending work follows the [replication and recovery contract](2026-12-04-session-replication-and-recovery.md). The window does not own the session's lifetime. [Issue #373](https://github.com/stropdev/strop/issues/373) belongs to the [session and frontend epic](https://github.com/stropdev/strop/issues/371).

The earlier source exposes adapter boundaries the rewrite must address. Its [input contract][strop-input] distinguishes committed text but has no IME preedit variant, its [dispatcher][strop-dispatch] feeds text through character keys, its [hit testing][strop-hit] uses terminal cell rectangles and its [clipboard integration][strop-clipboard] includes OSC52 and Linux providers. These are historical findings, not requirements to preserve those interfaces. Historical [#156](https://github.com/stropdev/strop/issues/156) and [#157](https://github.com/stropdev/strop/issues/157) remain superseded planning records, not implementation to revive. LeetCode submission, a new harness and simultaneous delivery on every desktop platform are outside this slice.

## Decision and alternatives

### One reducer and one client path

The GUI is a client of the [persistent-session architecture](2026-12-04-persistent-editor-sessions.md). One closed, pure production Rust command/state reducer supplies the authority and eligible client prediction. Its explicit prepare, admit and commit contract is shared by preview and execution; the GUI cannot substitute toolkit mutations, hidden callbacks or another modal grammar. Authoritative admission and commit belong to the host. Prediction runs only the permitted pure transitions and never publishes an authoritative acknowledgment or executes an effect.

Every frontend, including the TUI and scripts, uses the same codec and dispatcher over actual IPC. Local, WSL and SSH connections differ in bootstrap and byte transport, not editing semantics or service placement. There is no production in-process fallback. The initial Windows-to-WSL transport does not require an SSH server inside the distribution. The native client uses the Windows MSVC toolchain and SDK; the authority runs beside the workspace in WSL.

Only the authority dispatches workspace effects: filesystem access, saves, language servers and tools. There is no client LSP. Syntax derived from an available replica and presentation layout can be local. Native clipboard and window adapters handle explicitly targeted, admitted frontend effects; speculative transitions do not trigger them. Host results return as revisioned inputs to the same decision pipeline and cannot overwrite newer edits merely because an asynchronous job finished.

### Semantic state and local presentation

The host owns accepted documents and edit-relevant view context. A `ViewId` identifies a logical editing context containing panes, and a `PaneId` identifies one pane. Mode, pending grammar, selections, registers, macros, repeat/search state and other command prerequisites are view-owned shared state under the sibling contracts. Returning to the same view restores that context; a different view has independent interaction state. Edit-relevant context commits atomically with its text effect. Cosmetic view checkpoints may lag under their declared policy.

The client owns shaped rows, scroll presentation, monitor placement, device scale, preedit and rendering caches. Its semantic model names documents, revisions, source ranges, anchors, annotations, roles and logical panes. It associates rendered hit regions with those identities and a local layout generation. Pointer input lowers to a checked logical command or an explicitly local view action. GPUI entities, pixel rectangles, glyph indexes and terminal cell grids are not protocol types. Visible-line motions use validated logical positions derived from the displayed layout rather than pretending terminal rows describe graphical wrapping.

Prediction requires exact equality of client and authority semantic profiles. It starts from identified confirmed document and resolver state plus the bounded pending-operation tail. Pipelined operations use the protocol's confirmed-token or causal-predecessor base references; the GUI never guesses future commit IDs. Profile equality covers semantic versions and interpretation policies, not executable files, OS builds or architecture hashes. Effective configuration is separately replicated and versioned. Replicated modal context and outstanding work have declared bounds. Large macros and other potentially unbounded work proceed through the shared reducer's explicit bounded continuations; the GUI cannot run an unrestricted private macro interpreter.

Hydration prioritizes a complete active ordinary source document within declared limits together with its required resolver context. An incomplete viewport can paint as provisional content, but it does not authorize arbitrary motions or editing against missing text. Remaining documents and nonessential history may load later. Eligible local feedback uses known state immediately; a command that needs missing context or a remote result waits visibly. The local outbox remains bounded and recoverable. Accepted, durable and saved status retain the separate meanings specified by the recovery contract.

The shared client core owns absent/staging/available document states. A tail event updates an absent document's authoritative version and invalidates incompatible staged bytes. Activating it requires complete coherent bytes and a bounded catch-up tail; late optional chunks cannot restore an old version. The GUI paints this state but supplies no separate hydration or reconciliation algorithm.

### GPUI with a custom code surface

The proposed first client uses GPUI and a custom `Element` for its code surface, with small ordinary controls around it. This commits the qualification work to one path. [GPUI documents][gpui-readme] pre-1.0 APIs with frequent changes and Windows integration; its [examples][gpui-examples] identify DirectX 11 rendering. Pin a compatible revision and lockfile before implementation, isolate it in the GUI package and record the adopted pin. A real editing slice must establish text input, large-buffer rendering and accessible interaction before expanding the interface.

GPUI Kit may supply small controls only when it demonstrably reduces the maintained dependency and adapter burden. Its [`gpui_base::text::editor_host`][kit-architecture] can host externally owned editor state, but it is not the selected code-surface implementation or a turnkey Vim editor. Changing that decision requires showing that the replacement preserves the same reducer and input boundaries and improves the measured implementation. Strop does not adopt another buffer, selection or undo authority to obtain a widget.

[GPUI is Apache-2.0][gpui-license]; [Zed application source is primarily GPL-3.0-or-later][zed-license] with separately marked components. Reusing GPUI does not license arbitrary Zed editor code as Apache. GPUI Kit is a separate Longbridge project. Copying implementation needs its own license review.

Embedding the terminal frontend would retain cell-grid constraints. A webview or another native framework is a fallback only for a demonstrated blocker in the selected slice. Replacing the semantic core to make a widget convenient is outside this design. The first workspace can simply present source, a problem statement and results with restrained chrome, readable colors and keyboard-accessible controls. Temper can integrate separately; it is not a dependency of this client.

### Native input remains explicit

Physical keys, committed text and composition are separate inputs. Use the platform bridge illustrated by [GPUI's input example][gpui-input], including native UTF-16 ranges, then lower through the verified boundary. Preedit is transient and tied to its originating view, pane and context. A commit becomes one operation through prepare/admit/commit. Menus and native clipboard commands enter the same command path. The [AccessKit support exposed by GPUI][gpui-examples] provides a bridge; Strop still supplies and tests the editor's accessible semantics.

## Compatibility and delivery

This is an authorized clean rewrite. There is no legacy CLI, wire or session-format compatibility requirement and no embedded production escape hatch. Preserve user files and recovery data. Refuse an unsupported format before changing it rather than silently migrating or discarding it. The earlier release is a performance baseline only, not an alternate production backend.

The TUI remains a complete supported frontend of the rewritten system. GUI dependencies stay out of its artifact. Rendering experiments may run alongside foundation work, while any production editing slice depends on the proof-first reducer, protocol and host boundaries. Maintainer acceptance is required before their implementation; publication or merging of a draft is not acceptance. Delivery means a real Windows-to-WSL journey through edit, preview, undo, save, task output, native input, reconnect and declared restart recovery, with measured performance and honest host limitations. Scheduling belongs in the tracking issues rather than an implementation checklist here.

Public Windows packaging is a later outcome. Ordinary desktop development does not require buying a signing certificate. [Microsoft's guidance][windows-signing] distinguishes Store MSIX re-signing from publisher-signed MSI/EXE distribution. [Azure Artifact Signing eligibility][azure-signing], checked on 4 December 2026, includes UK organizations but limits individual Public Trust applicants to the US and Canada; it is not an assured option for a UK individual maintainer. An eligible CA or [SignPath Foundation][signpath] may be considered under its actual requirements. [SmartScreen reputation][smartscreen] is not guaranteed by a valid or EV signature. Recheck those policies when choosing distribution; they do not block the editor qualification slice.

## Decision log and as-built notes

2026-12-04: Initial draft proposed an optional native client for persistent sessions. No implementation or native qualification was recorded.

2026-12-05: Reworked around the proof-first clean rewrite: one production reducer, explicit prepare/admit/commit, one IPC path and server-owned workspace effects. Selected GPUI with a custom code surface as the proposed qualification path. Added bounded modal-state hydration and prediction requirements. The RFC remains draft and implementation remains not-started; no proof, accepted toolkit pin or successful Windows qualification is claimed.

[strop-input]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-core/src/frontend_input.rs
[strop-dispatch]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/input/frontend.rs
[strop-hit]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/mouse/hit.rs
[strop-clipboard]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/registers/clipboard.rs
[gpui-readme]: https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md
[gpui-examples]: https://gpui.rs/examples/
[kit-architecture]: https://github.com/longbridge/gpui-kit/blob/main/docs/ARCHITECTURE.md
[gpui-license]: https://github.com/zed-industries/zed/blob/main/crates/gpui/Cargo.toml
[zed-license]: https://github.com/zed-industries/zed/blob/main/README.md
[gpui-input]: https://github.com/zed-industries/zed/blob/main/crates/gpui/examples/input.rs
[windows-signing]: https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options
[azure-signing]: https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart
[smartscreen]: https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation
[signpath]: https://signpath.org/terms
