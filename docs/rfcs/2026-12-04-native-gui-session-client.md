---
rfc: 2026-12-04-native-gui-session-client
title: An optional native GUI for persistent editor sessions
status: draft
implementation: not-started
authors: ["tknawara"]
created: 2026-12-04
updated: 2026-12-04
issue: "https://github.com/stropdev/strop/issues/373"
milestone: "https://github.com/stropdev/strop/milestone/1"
supersedes: []
superseded_by: []
blocked_on: ["2026-12-04-persistent-editor-sessions", "2026-12-04-session-replication-and-recovery"]
---

# RFC: An optional native GUI for persistent editor sessions

## Problem and observable outcome

Strop should offer a quiet graphical place to edit code, read a problem, run examples and inspect results. The terminal remains a first-class frontend and a primary way to use Strop. The GUI adds precise typography, flexible spacing, native text input and accessible presentation while preserving Strop's modal grammar, real buffers and reliable transactions. Agent orchestration remains a separate application concern.

The first observable outcome is a native Windows window attached to a persistent Strop session in WSL. A user opens a source buffer, edits with existing keys, previews and executes a change, copies text through the Windows clipboard, runs a small test task, and closes the window. Reattaching to a still-running host recovers its accepted editing state under the [persistent-session contract](2026-12-04-persistent-editor-sessions.md). After runtime restart, recovery guarantees the declared durable prefix; retention and reconciliation of locally pending work follow the [replication and recovery contract](2026-12-04-session-replication-and-recovery.md). A window is a client of that session, not its lifetime owner. The [tracking issue](https://github.com/stropdev/strop/issues/373) belongs to the [session and frontend epic](https://github.com/stropdev/strop/issues/371).

There is useful existing separation, but no claim of a current ready-made GUI adapter. The [input contract][strop-input] has committed `Text`, keys, paste and cell-coordinate mouse reports, with no IME preedit variant. The [frontend dispatcher][strop-dispatch] feeds committed text through character keys. [Pointer hit testing][strop-hit] consumes `CellRect` geometry, and the [clipboard adapter][strop-clipboard] describes OSC52 writes and Linux clipboard providers. These are concrete boundaries to improve, not an invitation to send terminal cells to a graphical renderer.

The historical GUI and installation records, [#156](https://github.com/stropdev/strop/issues/156) and [#157](https://github.com/stropdev/strop/issues/157), are superseded records: their registry dispositions are respectively removed and not-started. They inform this proposal but do not establish current implementation. This RFC excludes a new agent harness, LeetCode scraping/submission, a second editing grammar, and simultaneous support for every desktop platform.

## Proof and test obligations

The obligations precede framework selection. Existing [engineering rules](../../AGENTS.md) apply: production decisions move into `strop-kernel` when a proof is warranted, Charon/Aeneas translates that shipped Rust, and Lean claims are audited and calibrated by mutations. A separate mathematical implementation that production never calls is insufficient.

Candidate pure decisions are admission of a text commit against its captured input owner and document revision; conversion and validation of protocol position boundaries; and admission of a pointer action against the document and layout snapshot actually shown. Their implementation RFC amendments must identify actual Rust functions before implementation. Required claims are: a stale action cannot target a different document; rejected or cancelled composition causes no durable edit; an admitted commit applies once through the shared transaction path; and valid position conversions preserve the specified boundary while invalid positions are refused. Mutants must remove the revision/owner check, duplicate a commit, or admit a split encoded character and thereby break the corresponding claim. Unicode shaping, OS delivery and display geometry remain explicit assumptions or host-tested behavior, not inferred Lean guarantees.

Frontend equivalence means the same admitted logical operation produces the same document changes, registers, undo and preview result in TUI and GUI. It does not mean the same physical mouse coordinate identifies a character on both surfaces. Neovim differential cases remain authoritative for Strop's declared grammar. Regression journeys cover real source, help, search, directory, diagnostic and task-output buffers; presentation must not replace them with widgets that lose navigation, selection or source identity.

Native Windows qualification must exercise composition start/update/commit/cancel, dead keys, AltGr, key repeat, focus changes and clipboard replacement. Fixtures include UTF-16 surrogate pairs, UTF-8 boundaries, combining marks, emoji sequences, tabs, Arabic and mixed-direction text. Grapheme-safe selection and bidirectional hit testing must match the rendered result without silently changing the logical motion contract. A late composition callback must not insert into a newly focused buffer or become Normal-mode commands.

Accessibility-tree tests verify names, roles, current text, selections, focus and actions. Real Narrator journeys verify that those semantics work through the platform bridge. Visual qualification uses 100%, 125%, 150% and 200% scaling, movement between two monitors with different scales, font fallback, optional ligatures and both light and dark palettes. GUI screenshots supplement existing TUI cell-grid snapshots; neither proves the other's rendering behavior.

Input-to-render never crosses an `await`. Deterministic tests hold service replies while ordinary typing within the negotiated outbox limits, scrolling cached text and painting continue; injected stale replies cannot move the caret or overwrite a newer snapshot. Exhausted limits preserve pending work and report the pause. Commands requiring uncached text or remote results may wait visibly. Measure input latency, frame times, idle CPU, memory and long-line behavior on the same Windows machine and load. Report distributions and regressions; wall-clock thresholds are measurements, not flaky CI gates. A pretty hello-world window does not qualify an editor.

## Decision and alternatives

### One session protocol, two presentations

Build an optional GUI client around the session protocol defined by the sibling RFCs. Its initial supported host is WSL; local-process and SSH connections should use the same semantic protocol as their transports become qualified. WSL startup uses the Windows/WSL process boundary, not a requirement to configure an SSH server inside the distro. The native window is built with the Windows MSVC toolchain and SDK; the Linux session host runs inside WSL.

The host owns accepted document state, transaction history, services and persisted logical workspace arrangement. Live accepted state survives frontend detachment; runtime-restart recovery is bounded by the declared durable prefix. The client owns immediate presentation, its permitted speculative replica, pending-operation recovery and native integration. Logical pane identities and buffer references can survive reattachment; pixel sizes, monitor placement, glyph caches and device-dependent line wrapping remain client concerns. This division follows the durability distinctions in the [replication RFC](2026-12-04-session-replication-and-recovery.md) rather than inventing another acknowledgement policy here.

The semantic view model names buffers, revisions, source-backed ranges, selection anchors, annotations, diagnostics, document roles and logical panes. V1 replicates complete ordinary source documents within the sibling RFC's size limits; rendering visits the visible viewport without copying an entire rope for each frame. Range-based replication is a later capability. A renderer associates shaped rows and hit regions with those identities and its own layout generation. Pointer input becomes a revision-checked document action or an explicitly local view action. GPUI entities, pixel rectangles, glyph indexes and Ratatui cell grids never become engine-protocol types.

Font-dependent motions need a precise bridge: commands such as visible-line navigation receive explicit logical positions from the currently displayed viewport. The host validates their identity and revision rather than assuming terminal row counts describe GUI wrapping. Stable anchors and rendering snapshots must use the replication RFC's position semantics; this RFC does not prescribe an unrelated anchor algorithm.

Preview and execution consume the same pure resolver against their explicitly identified document, selection and pending-operation state. The client executes shared pure editing code for permitted speculation; authoritative admission remains on the host. Speculation requires the sibling protocol's compatible resolver/configuration profile and relevant modal state; text replication alone is insufficient, and commands missing required state wait visibly. Local optimistic feedback must not claim durability before the acknowledgement that actually guarantees it. Service work posts events to the client loop, while typing and drawing use available state immediately. The client may compute derived syntax and layout from its replica; LSP processes, tool execution and filesystem authority remain on the workspace host. Host annotations carry revisions and cannot masquerade as current results after local changes. A disconnected state is visible and preserves the pending tail under the sibling policy. The GUI neither hides failed saves nor silently treats a local preview as a successful remote commit.

### GPUI is the leading candidate

[GPUI's current documentation][gpui-readme] describes a pre-1.0 Rust framework with frequent breaking changes and Win32/DirectWrite integration; its [examples][gpui-examples] identify DirectX 11 rendering on Windows. These facts justify a serious prototype, not a claim that Strop inherits a finished editor. Select and pin one compatible dependency revision with its lockfile, isolate toolkit dependencies in the GUI package, and record the adoption decision after a real editing slice.

Compare a custom GPUI `Element` for the code surface with GPUI Kit's [`gpui_base::text::editor_host` interface][kit-architecture]. The latter deliberately lets an external editor retain its document, commands, history and selection while reusing text shaping, wrapping and geometry. GPUI Kit [0.8.0 introduced this interface and 0.12.0 was published on 30 November 2026][kit-releases]. It remains an evaluation candidate: its block representation, virtualization and long-line cost must suit Strop. It is not a turnkey Vim editor. Reuse controls where they fit without adopting another authoritative buffer or undo system.

[GPUI's manifest][gpui-license] declares Apache-2.0. [Zed's application source][zed-license] is primarily GPL-3.0-or-later, with separately marked Apache components. Depending on GPUI does not authorize treating arbitrary Zed editor code as Apache-licensed; any copied implementation needs its own license review. GPUI Kit is a separate Longbridge project, not an official Zed component.

Doing nothing preserves the terminal experience but cannot provide the requested native text and layout control. Embedding the TUI in a window preserves its cell-grid constraints and does not establish a graphical editor. A webview or another Rust GUI framework remains a valid fallback if the native slice exposes a concrete blocker; replacing the existing editor engine merely to obtain a widget would undermine shared semantics. Framework choice is subordinate to the editing and session contracts.

### Native input and quiet composition

Physical keys, committed text and composition updates are different facts. Use the platform input bridge illustrated by [GPUI's input example][gpui-input], including UTF-16 ranges, with explicit conversion to Strop's positions. Keep preedit transient and tied to the originating view; commit through the existing transaction gateway with its captured context. Avoid reconstructing text from keyboard shortcuts or accidentally applying both a key event and its text commit. Native clipboard and menus invoke the same commands while preserving existing modal bindings.

The initial workspace can show a source buffer, a problem statement and a result buffer with restrained chrome, readable syntax colors and keyboard-accessible controls. Temper may later provide exercises and runners through an independent integration. This GUI decision does not require it. Fonts, spacing, contrast and optional motion are explicit presentation settings. [GPUI exposes AccessKit accessibility][gpui-examples], but Strop must provide meaningful semantics for its custom editor and verify the result with assistive technology.

## Compatibility and delivery

Existing terminal keys, files and Linux/WSL installation remain supported. GUI dependencies must not enter the default TUI artifact. The optional Windows client is a new distribution surface, requiring an explicit amendment to the current Linux-only release procedure before public release. This draft neither changes that procedure nor claims a Windows build has been tested.

Independently reviewable outcomes are a qualified semantic client boundary, the Windows-to-WSL editing slice, native input/accessibility quality, and public packaging. Their concrete work and scheduling belong in GitHub issues. Persistent-session and replication decisions must be accepted before their dependent implementation; merging this draft is not maintainer acceptance. A qualified slice demonstrates edit/preview/undo/save, native clipboard, task output, reconnection to live accepted state and restart recovery of the declared durable prefix, plus the native host checks above. Actual qualifications and limitations must be reported, including TUI regression results.

Code signing is not a prerequisite for compiling and testing an ordinary desktop executable. Start with development builds; machine-specific security policy may still affect execution. Public distribution is a separate outcome with a chosen package format, publisher identity, signature verification, update behavior and uninstall behavior. MSIX installation has signing/trust requirements that should not be confused with developing a plain executable.

[Microsoft's signing guidance][windows-signing] distinguishes Store MSIX re-signing from publisher-signed MSI/EXE distribution. For direct downloads, investigate an eligible CA or [SignPath Foundation][signpath] subject to its actual acceptance and release-policy requirements. [Azure Artifact Signing eligibility][azure-signing], checked on 4 December 2026, permits UK organizations but limits individual Public Trust applicants to the US and Canada; it cannot be promised as a UK individual maintainer's immediate option. Recheck eligibility when choosing a release channel. [SmartScreen guidance][smartscreen] explicitly says valid signatures, including EV, do not guarantee immediate reputation or absence of warnings. Development must not stall behind purchasing a certificate or promising a warning-free installer.

## Decision log and as-built notes

2026-12-04: Drafted for maintainer review as the optional native client of persistent Strop sessions. GPUI is the leading candidate; no toolkit adoption, implementation, native qualification or release-policy change is recorded. Historical GUI records remain historical and are not revived as current code. Acceptance must record the supported slice, selected rendering approach and concrete boundary/proof decisions. Later as-built notes must link actual implementation and qualification evidence and update `implementation` honestly.

[strop-input]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-core/src/frontend_input.rs
[strop-dispatch]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/input/frontend.rs
[strop-hit]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/mouse/hit.rs
[strop-clipboard]: https://github.com/stropdev/strop/blob/2c5447a43a6c3cbb5ac97c85de7192171be118e4/crates/strop-engine/src/editor/registers/clipboard.rs
[gpui-readme]: https://github.com/zed-industries/zed/blob/main/crates/gpui/README.md
[gpui-examples]: https://gpui.rs/examples/
[kit-architecture]: https://github.com/longbridge/gpui-kit/blob/main/docs/ARCHITECTURE.md
[kit-releases]: https://gpui-kit.com/releases/
[gpui-license]: https://github.com/zed-industries/zed/blob/main/crates/gpui/Cargo.toml
[zed-license]: https://github.com/zed-industries/zed/blob/main/README.md
[gpui-input]: https://github.com/zed-industries/zed/blob/main/crates/gpui/examples/input.rs
[windows-signing]: https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options
[azure-signing]: https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart
[smartscreen]: https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation
[signpath]: https://signpath.org/terms
