# Decision log

One dated line per decision, with its reason and a link. Append only: a line is never edited to say something else; a later line supersedes it and says so. The reasoning behind a product decision is in its RFC; the reasoning behind a design choice inside a component is the line itself.

Two series. **F** lines are the decisions of the [foundation RFC](../rfcs/2026-12-09-foundation-engine-server-presentation.md), with the numbers the RFC and the milestone issues already use. **D** lines are design choices made while writing the specs.

## Foundation RFC decisions

All taken by the maintainer on 2026-12-09 (RFC, "Decisions").

- **F1** (2026-12-09) Migrate: keep the tree, the leaf crates and the kernel, and rebuild the `Editor` shell of `strop-engine` in place, one family at a time. Checked with measurements at #534. [RFC D1](../rfcs/2026-12-09-foundation-engine-server-presentation.md#d1-migrate-and-rebuild-the-editor-shell-in-place)
- **F2** (2026-12-09) Crate names: `strop-engine` stays the reducer; `strop-view` and `strop-server` are added. #478, #479
- **F3** (2026-12-09) Every service crate is split into a model crate (`core`) and an I/O crate (`edge`, layer `server`) from the start; the engine reaches a service through a port. #532
- **F4** (2026-12-09) The terminal runs in process on the same `Session` the pipe serialises; the conformance suite runs the scenarios over the pipe. #479, #486
- **F5** (2026-12-09) The server's output contract is painted cells plus a closed list of typed facts; `View` stays inside the server process. #502, #533
- **F6** (2026-12-09) A small TLA+ model of the ticket protocol is written after #499. #517
- **F7** (2026-12-09) The tape is a debugging artifact for the current version only; other versions are refused with a clear message; a golden tape per semantic version. #518
- **F8** (2026-12-09) Ropey is trusted, and checked by a differential test against the proved `Vec<u8>` semantics. #510
- **F9** (2026-12-09) Overflow checks are on in release builds, after measuring. #474
- **F10** (2026-12-09) Bridge compatibility: the editor accepts protocol N and N-1 for at least one release cycle. #444, #523
- **F11** (2026-12-09) The proofs check uses tauten's public image and is a required, path-filtered CI check. #507
- **F12** (2026-12-09) The blocking tauten families are structure, authority, concurrency, globals, output, unsafe, stubs, exceptions, panics, dropped errors and wildcard arms; arithmetic, indexing and docs are ratcheted outside the kernel. #475, #521
- **F13** (2026-12-09) Mutation policy: tauten#126's defaults; the engine's nightly budget is set after #530 measures it. #522
- **F14** (2026-12-09) The debloat cuts, each as recommended in its issue. #465 to #471
- **F15** (2026-12-09) During the foundation, bugs and work already in flight continue; new feature issues wait.
- **F16** (2026-12-09) One observation for tests and harnesses; the external edit interface (#384) stays closed until someone needs it. #484
- **F17** (2026-12-09) The RFCs are archived behind an index once the specs exist. #459
- **F18** (2026-12-09) Versioning stays on 0.x through the foundation; 1.0 is decided when "Foundation 6" passes.

## Spec decisions

- **D-001** (2026-12-09) Specs live in `docs/specs/`, one current contract per component, beside the RFCs. Reason: 123 RFCs record how decisions were reached and none says what must be true of a component today. Rejected: component specs as RFCs (a dated record is never current); doc comments only (no place for a rule that spans crates). [README](README.md), #459
- **D-002** (2026-12-09) A spec describes the target and marks each gap with a "today:" sentence that names `file:line` and the issue that closes it. Reason: the specs are written before the migration and must stay true after it. [README](README.md#target-and-today)
- **D-003** (2026-12-09) Every invariant names an existing check, or a planned one by issue number; a sentence with neither is not accepted. Reason: `AGENTS.md`'s survival rule, applied to prose. [README](README.md#invariants-name-their-evidence)
- **D-004** (2026-12-09) The edit entry is `transact(doc, base, change, origin)`. The RFC wrote `transact(doc, base_revision, replacements, step, origin)`; two refinements: `change` is a batch of replacements, a whole-text snapshot or a history move, so that reload, the terminal projection, undo and redo use the same entry; and the step is carried by the origins that record history, so "recorded without a step" and "a step on an edit that is not recorded" do not compile. Rejected: three entry functions sharing a tail (the goal of #497 is one). [edit.md](edit.md#interface)
- **D-005** (2026-12-09) An edit and the remap of every position holder are one call: `transact` runs the registry before it returns. Reason: today the remap runs when a lease is dropped (`transact/capability.rs:57-61`), so code holding the lease sees new text with old positions. Rejected: keeping a lease whose `Drop` publishes. [edit.md](edit.md#rules)
- **D-006** (2026-12-09) A revision counts replacements, not transactions: a batch of n effective replacements advances the revision by n. Unchanged from today. Reason: each journal entry carries its own revision and its consumers check that revisions are consecutive (`symbols/scope.rs:227`); changing it would change every tape and language-server version for no gain. [edit.md](edit.md#rules)
- **D-007** (2026-12-09) `Origin` is a closed enum with one policy row per variant (`User`, `Service`, `History`, `Generated`, `Reload`). It replaces `ChangeOrigin`, the `UserEdit`/`SystemEdit` pair and the `undo_open` and `map_active` flags. "Replay" in #459's text is `History`: undo, redo and jump replay recorded edits. Tape replay runs the same handlers and has no origin of its own. [edit.md](edit.md#rules)
- **D-008** (2026-12-09) A whole-text replacement carries its position correspondence as data (`SnapshotMap`), not as a closure. Reason: the rules move to the kernel (#512) and Aeneas can't translate closures; three closures exist today and they are three cases of two rules. [edit.md](edit.md#interface)
- **D-009** (2026-12-09) The selections of the pane that issued a command are remapped like every other holder; the command then places its cursors from positions it computed before the edit or from the `EditMap`. Replaces `map_active = false` (`transact/capability.rs:68`). Reason: one rule, and no holder the registry skips. [positions.md](positions.md#rules)
- **D-010** (2026-12-09) A `Step` is a value that names an open undo group. It is not `Clone`, and closing it consumes it. Inside one event it is scoped by a closure; a session that spans events (Insert, `:s///c`) owns its step in state. Steps on one document join, and the outermost close commits. Rejected: a guard that borrows the editor and closes on `Drop` (an Insert session's step outlives every borrow); paired calls (25 hand-paired sites today). [history.md](history.md#interface), #496
- **D-011** (2026-12-09) Position rules are a closed list of kinds held as data, with the affinity in the kind. Reason: #512 moves each rule to the kernel, and a new holder then picks a rule instead of writing one. [positions.md](positions.md#rules)
- **D-012** (2026-12-09) The last Visual area and the last insert position are line marks (the row follows inserted and deleted lines, the column is kept), not byte anchors. This is what the fix for #454 shipped and what Neovim does; #454's text said "the same rules as marks". [positions.md](positions.md#holders)
- **D-013** (2026-12-09) A cache derived from the text is keyed by revision and dropped or rebuilt; it is not a position holder and is listed as such. Reason: remapping a cache is work whose only effect is to delay a rebuild. [positions.md](positions.md#derived-state)
