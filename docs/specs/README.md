# Strop specifications

A **spec** is the current contract of one component: what it takes, what it returns, what always holds, how it refuses, and what checks each of those. It is one to three pages, has no history section, and is edited in the same pull request as the code it describes.

| Document | Says | Changes when |
|---|---|---|
| [RFC](../rfcs/README.md) | A decision and why it was made. Dated; the maintainer accepts it | A new decision replaces it |
| **Spec** (this directory) | What a component must do today so that the decisions hold: interface, rules, invariants, errors | The component changes |
| [Decision log](decisions.md) | One dated line per design choice, with its reason and a link | Append only |

An RFC is not edited to follow the code. A spec is. Git has the history and the decision log has the reasons.

Status: adopted on 2026-12-09 with the foundation plan ([RFC](../rfcs/2026-12-09-foundation-engine-server-presentation.md), epic [#458](https://github.com/stropdev/strop/issues/458)). The specs are the contracts that milestones "Foundation 2" to "Foundation 6" are built against.

## Documents

| Spec | Component | Issue |
|---|---|---|
| [edit.md](edit.md) | The one edit transaction: batches, revisions, origins, atomicity | #459 |
| [history.md](history.md) | The undo tree, steps, undo, redo and jump, what is persisted | #459 |
| [positions.md](positions.md) | Every holder of a position in a document and the rule it follows after an edit | #459 |
| [scheduler.md](scheduler.md) | Effects, tickets, the scheduler and its ports; what the tape gates | #460 |
| [state.md](state.md) | Every `Editor` field and `impl Editor` block with its owner; the pull requests of the split | #460 |
| [fs.md](fs.md) | The file port: one read, one store, the observation, the exceptions | #461 |
| [git-hunks.md](git-hunks.md) | First-press hunk lookup and gutter freshness | #1058 |
| [git-status.md](git-status.md) | Conflict markers, staging and commit in the status buffer | #1053 |
| [session.md](session.md) | `Request`, `HostOutputs`, `Session` and the one loop every driver runs; the view | #461 |
| [tape.md](tape.md) | What is recorded, the version rule, what replay guarantees | #461 |
| [accent.md](accent.md) | Accent roles, search matches and scrollbar contrast | #1036 |
| [bottom-row.md](bottom-row.md) | Modeline and input-owner key rows | #1038 |
| [completion-session.md](completion-session.md) | Trigger continuation and provider merging | #1042 |
| [completion-focus.md](completion-focus.md) | Suggested and chosen completions | #1042 |
| [key-cards.md](key-cards.md) | Grouped pending keys, short labels and layout | #1044 |
| [under-line.md](under-line.md) | Completion and hover card placement, preparation and layout | #1042, #1043 |
| [inline-diagnostics.md](inline-diagnostics.md) | Cursor-line diagnostic placement and echo fallback | #1043 |
| [unsaved.md](unsaved.md) | Leaving, switching and comparing recovery drafts | #1045 |
| [notices.md](notices.md) | Message text, hints and retained feedback | #501 |
| [list-layout.md](list-layout.md) | List, prompt and preview geometry | #1039, #1043 |
| [jump-trail.md](jump-trail.md) | Jump counts, destinations and reopening closed files | #1055 |
| [file-rows.md](file-rows.md) | Files/Buffers shared source, order, marks and close | #1039, #1054 |
| [list-actions.md](list-actions.md) | Opening in splits and leaving a list | #1039 |
| [search-continuation.md](search-continuation.md) | Project search in the file; walking search hits, references and diagnostics | #1040, #1066 |
| [review-rows.md](review-rows.md) | Replacement review rows and hunk navigation | #1041 |
| [replace-result.md](replace-result.md) | Project replacement return and undo | #1041 |
| [syntax.md](syntax.md) | Highlight capture precedence and semantic classes | #1037 |
| [wrap.md](wrap.md) | Soft line-wrap layout, `:set wrap`/`linebreak`/`breakindent`, and display-line motions | #1183 |
| [external-formatter.md](external-formatter.md) | External per-language formatters in `languages.toml` and shared 3s formatting deadline | #1106 |
| [user-keys.md](user-keys.md) | Declarative recursion-free `[keys.{normal,visual,insert}]` remapping and introspection | #80 |
| [excerpt-set.md](excerpt-set.md) | Unified editable multi-file `ExcerptSet` buffer, atomic cohort commit/undo, and `workspace/applyEdit` | #1180, #1194, #74, #85 |
| [wasm-grammars.md](wasm-grammars.md) | Static-musl pure-Rust Wasm grammar host (`wasmi`), zero WASI, 16 MiB memory & fuel caps | #1182 |
| [bridge.md](bridge.md) | Protocol 2: handshake, capabilities, frames, facts, the typed end, the wire log | #461 |

Language servers, the rest of Git and layout get a spec when those services are split (#532).

## Target and today

A spec describes the **target**: the component as the foundation plan leaves it. Where the code on `main` still differs, the spec says so in a sentence that starts with **today:** and gives `file:line`. The pull request that closes the gap deletes that sentence. When no "today:" is left, the spec describes `HEAD`.

This is what lets a spec be written before the migration and stay true after it. It also means a "today:" sentence is a work item: each one names the issue that removes it.

## Shape of a spec

Sections, in this order. A section that does not apply is left out.

1. **Purpose.** Two or three sentences.
2. **Code.** The crates and modules that implement it, target and today.
3. **Interface.** The types and functions other components may use, as Rust signatures. Names can change in implementation; the responsibilities and the invariants cannot without a spec change.
4. **Rules.** Behaviour that needs a table or a list: states, orders, policies.
5. **Invariants.** A table of what always holds. Each row has an ID, one sentence, and what holds it.
6. **Errors.** Every refusal, as a typed value.
7. **Migration.** The steps from today's code, each with `file:line` and the issue that takes it.
8. **Out of scope.**

Budget: about three pages. A longer spec describes a component that should be split.

## Invariants name their evidence

An invariant is one sentence that is either true of the code or a bug. Its ID is stable (`EDIT-3`, `HIST-2`). The last column says what holds it, strongest evidence first:

| Kind | Meaning | The column holds |
|---|---|---|
| `lean` | Proved in Lean over the Aeneas translation of the shipped function (`AGENTS.md`, "Verification") | The theorem's name in `proofs/`, or `planned #N` |
| `tla` | An invariant TLC checks over a small model, with a mutant configuration that must fail | `models/FILE.tla:Name`, or `planned #N` |
| `type` | A violation does not compile | The type or signature that makes it so |
| `test` | Checked on examples: unit, property, differential, golden or end to end | The test's path and name, or `planned #N` |
| `gate` | A tauten rule or a CI script | The rule ID or script |

Every invariant names an existing check, or a planned one by issue number. An invariant with nothing in that column is not accepted. When the planned check lands, its pull request replaces `planned #N` with the name.

A statement a proof issue will prove is written here first, in words a user can read, so that the Lean theorem is stated against an agreed sentence. `AGENTS.md`'s survival rule applies to specs too: a sentence nothing checks and nothing plans to check is deleted.

Nothing checks this directory mechanically yet. Until a script does, review holds the rules above.

## Changing a component

1. **Spec.** Change the interface, the rules or the invariants here first. A new design choice gets a line in [decisions.md](decisions.md). A change to something an accepted RFC fixes needs the maintainer and an RFC amendment, not a spec edit.
2. **Proof.** For a decision that should be proved: move it into `strop-kernel`, state the theorem, add the claim and its mutant (`AGENTS.md`, "Verification").
3. **Code and tests.** Implement it, add the tests the invariants name, and delete the "today:" sentences the change makes false.

A pull request that changes behaviour and no spec is incomplete. A pull request that changes only a spec is a proposal and says so.

## The RFCs

The 123 files in `docs/rfcs/` stay as the record of how decisions were reached. Read a spec to learn what a component must do; read an RFC to learn why. They move behind an archive index once the specs are accepted (decision F17 in the log); that move is not part of setting this directory up.
