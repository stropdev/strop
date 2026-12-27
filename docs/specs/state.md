# The `Editor` state split

## Purpose

`Editor` has 104 fields (`crates/strop-engine/src/editor/mod.rs:158-353`) and 150 `impl Editor` blocks in 139 files. It is the reducer's state, the scheduler's handles and the painter's caches at once, so every module reaches every other through it. This spec gives each field one owner and each `impl Editor` block one group, and lists the pull requests that move them. It is the plan for #499, #500 and #501.

The table is the content of this spec, so it is longer than the three-page budget.

## Owners

| Owner | Holds | Lives in | May use |
|---|---|---|---|
| **engine** | What a command reads and writes, and what a replay must reproduce: documents, panes, modes, registers, the ticket table | `strop-engine`, in `Editor` and its sub-states | no thread, clock, file or channel |
| **view** | What only painting reads: prepared rows, caches, flash and fade deadlines | `strop-engine::ViewState`, written by `Engine::view` | the same; never read by a command |
| **server** | What does work outside: ports, cancel handles, channels, the tape, the clock | `strop-server`, in `Scheduler` and `Session` | everything; never read by a command |

```rust
// strop-engine, after #501
pub struct Engine { state: Editor, view: ViewState }       // Editor: reducer state only
pub(crate) struct Ctx<'a> {                                // what a feature module gets instead of &mut Editor
    pub docs: &'a mut Documents, pub panes: &'a mut Panes,
    pub tickets: &'a mut Tickets, pub effects: &'a mut Vec<Effect>,
    pub status: &'a mut Status, pub calls: &'a mut dyn Calls,
    pub config: &'a Config, pub tick: Tick,
}
```

## The event lane (amendment, #501 PR 6)

`Editor.app_tx` (an `EventSender`) is now `Editor.lane: Option<Arc<dyn Lane>>`. The server implements `Lane` over its app lane (`strop_server::lane::AppLane`). `Calls` stays reserved for the tape port, the next family to move.

- **A wake is a post to the lane.** A worker (the completion mailbox, fs-notify) can post without the reducer. `ResumeInput` is also a coalescible post, but the [continuation](scheduler.md#rules) it wakes is a ticketed effect (D-072). `Lane` carries `post`, `post_blocking` and `take_refusals`.
- **`Ctx` lands with its first group.** `Documents`, `Panes`, `Tickets` and `Status` do not exist as types yet, and an unused `Ctx` would be dead code. The struct above is the target shape; it is added by the first pull request that moves a group onto it.
- **`Lane` lives in `editor::events`.** A top-level module for it joined the module cycle (ratchet 39 to 40), so it sits beside the channel it wraps.

## Rules

**One owner.** A field with two kinds of content is split: the table names the part that leaves.

**A ticket slot is reducer state.** A field that remembers "I asked for this" (`Load<K>`, `Option<Ticket<K>>`, a map of requests) stays in the engine as a `TicketId` in its feature's sub-state; the key becomes the ticket's scope ([scheduler.md](scheduler.md)). The cancel handle and the channel go to the server.

**The viewport is reducer state.** A pane's first visible line and horizontal origin, and the height of the text area, are read and written by commands (`H`, `M`, `L`, `Ctrl-E`, `Ctrl-D`, `zt`, the jump list, the mouse): `view_top` is used in 25 production files. They are persisted in the session and a replay must reproduce them. They stay in the engine. This narrows the RFC, which listed `view_top`, `hscroll` and `view_rows` as presentation state.

**A feature module does not name `Editor`.** After its group has moved, a module's functions are methods of its own sub-state and take `Ctx`. Only the core group (`E-core`) and the dispatcher name `Editor`. This is what breaks the module cycle; moving fields without it does not.

**No second live interface.** A group moves in one pull request: its fields, its `impl` blocks and every call site. There is never an old and a new way to reach the same state.

**The reducer stays in `strop-engine`** (decision F2). Nothing is rebuilt in a second crate.

**After every pull request** of #499, #500 and #501: the engine tests, the Neovim comparison and the goldens are unchanged; a tape recorded before it replays or is refused by its version; the ratchets of #476 (fields of `Editor`, `impl Editor` blocks, the largest module cycle) do not rise.

## The field table

Line numbers are in `editor/mod.rs` at `51adeb18`. A group is defined in the next section.

| Field | Line | Owner | Group | Why |
|---|---|---|---|---|
| `docs` | 162 | engine | `E-core` | the documents; the connection lease inside a remote source goes with #423 |
| `mode` | 192 | engine | `E-core` | |
| `cmdline` | 193 | engine | `E-core` | the prompt and its history |
| `walker` | 197 | engine | `E-core` | the key parser's state |
| `should_quit` | 216 | engine | `E-core` | reported in `HostOutputs` (#526) |
| `view_rows` | 226 | engine | `E-core` | the viewport: read by `H`, `L`, `Ctrl-D` |
| `focus_epoch` | 180 | engine | `E-core` | orders focus changes |
| `generation` | 280 | engine | `E-core` | counts changes of the document list |
| `worker_ids` | 177 | engine | `E-core` | becomes the ticket table's counter |
| `finishing` | 181 | engine | `E-core` | "shutdown has begun": part of the ticket table |
| `cwd` | 248 | engine | `E-core` | the server supplies the initial directory to `Editor::new_in`; replay takes it from the seed |
| `workspaces` | 250 | engine | `E-core` | |
| `mru` | 259 | engine | `E-core` | |
| `panes` | 319 | engine | `E-core` | document, selections, jump list, viewport |
| `active_pane` | 320 | engine | `E-core` | becomes a stable pane identifier |
| `tabs` | 324 | engine | `E-core` | |
| `config` | 328 | engine | `E-core` | `Config` data; `strop_server::config::load` reads the user file at startup (D-076) |
| `session_policy` | 331 | engine | `E-core` | |
| `message` | 214 | engine | `E-status` | becomes a typed `Status`; written at about 610 sites in 116 files |
| `feedback` | 215 | engine | `E-status` | includes the current typed [notice](notices.md) (group 3a) |
| `undo_browser` | 199 | engine | `E-edit` | |
| `selecting` | 207 | engine | `E-edit` | occurrence session, planted cursor |
| `marks` | 210 | engine | `E-edit` | a position holder ([positions.md](positions.md)) |
| `last_visual` | 218 | engine | `E-edit` | a position holder |
| `last_insert_pos` | 220 | engine | `E-edit` | a position holder |
| `change_idx` | 223 | engine | `E-edit` | the `g;` walk |
| `snippet` | 176 | engine | `E-insert` | |
| `block_insert_state` | 238 | engine | `E-insert` | |
| `insert_keys` | 341 | engine | `E-insert` | |
| `recording_insert` | 342 | engine | `E-insert` | |
| `insert_replay` | 343 | engine | `E-insert` | |
| `last_insert_replay` | 344 | engine | `E-insert` | |
| `insert_count` | 347 | engine | `E-insert` | |
| `insert_open` | 348 | engine | `E-insert` | |
| `last_find` | 201 | engine | `E-repeat` | |
| `last_search` | 204 | engine | `E-repeat` | |
| `registers` | 208 | engine | `E-repeat` | |
| `recording` | 228 | engine | `E-repeat` | |
| `macros` | 234 | engine | `E-repeat` | |
| `last_macro` | 236 | engine | `E-repeat` | |
| `macro_depth` | 240 | engine | `E-repeat` | |
| `dot` | 337 | engine | `E-repeat` | |
| `picker` | 241 | engine | `E-picker` | server: the stream receiver, the workers, the inventory. view: suggestions, query highlights, status rows |
| `retained_search` | 242 | engine | `E-picker` | the same split |
| `preview_loads` | 268 | engine | `E-picker` | ticket slots |
| `completion` | 173 | engine | `E-completion` | server: the worker, its mailbox, the source lease |
| `git` | 263 | engine | `E-git` | the repository's context; no handle |
| `git_view` | 183 | engine | `E-git` | |
| `git_discovery` | 184 | engine | `E-git` | ticket slot |
| `hunk_load` | 185 | engine | `E-git` | ticket slot |
| `hunk_snapshot` | 186 | engine | `E-git` | |
| `log_requests` | 187 | engine | `E-git` | ticket slots |
| `card_request` | 188 | engine | `E-git` | ticket slot |
| `dive_requests` | 189 | engine | `E-git` | ticket slots |
| `git_work` | 191 | engine | `E-git` | server: the gutter worker |
| `blame_card` | 274 | engine | `E-git` | an overlay a command opens and closes |
| `blame_gutters` | 276 | engine | `E-git` | its `request` is a ticket slot |
| `lsp_state` | 232 | engine | `E-lsp` | server: the attach transport and its channel |
| `lsp_servers` | 303 | engine | `E-lsp` | server: each client and its receiver |
| `diags` | 304 | engine | `E-lsp` | |
| `pending_diags` | 308 | engine | `E-lsp` | |
| `hover_card` | 309 | engine | `E-lsp` | original page and [prepared overlay](under-line.md); outstanding preparation belongs to `lsp_state` |
| `terminals` | 246 | engine | `E-term` | server: the channel and each pty client |
| `shell_focus` | 314 | engine | `E-term` | ticket slot |
| `shell_requests` | 315 | engine | `E-term` | ticket slots with their intent |
| `directories` | 166 | engine | `E-files` | server: the filter workers |
| `filesystem` | 167 | engine | `E-files` | server: the local namespace handle |
| `notify` | 170 | engine | `E-files` | the pending `notify.start` ticket and accepted identity stay; server: the actor and its per-launch queue with an attachable wake lane |
| `io` | 171 | engine | `E-files` | server: the channel; the open, save and session requests are ticket slots |
| `recovery` | 334 | engine | `E-files` | server: what is in flight and loading |
| `changes` | 252 | engine | `E-collect` | pending writes are ticket slots |
| `review` | 253 | engine | `E-collect` | |
| `collections` | 255 | engine | `E-collect` | position holders |
| `collection_build` | 257 | engine | `E-collect` | |
| `analysis` | 245 | engine | `E-analysis` | server: the channel and the worker |
| `resolution` | 247 | engine | `E-analysis` | server: the channel and the worker; the deferred-input queue and its one resume ticket stay |
| `presentation` | 213 | view | `V` | flash and fade deadlines; a command asks for a flash and never reads it |
| `previews` | 261 | view | `V` | cache of preview text |
| `preview_cache_order` | 272 | view | `V` | |
| `frame_stamp` | 290 | view | `V` | |
| `view_generation` | 293 | view | `V` | |
| `prepared` | 296 | view | `V` | the prepared view |
| `clipboard_write` | 283 | server | `S-host` | becomes `HostOutputs` (#526) |
| `frontend_effects` | 284 | server | `S-host` | becomes `HostOutputs` |
| `needs_repaint` | 286 | server | `S-host` | becomes `HostOutputs` |
| `frame_draw` | 352 | deleted | `S-host` | #480 |
| `trace_documents` | 163 | server | `S-core` | the trace's name for each document |
| `worker_handles` | 178 | server | `S-core` | the cancel handles |
| `tape` | 182 | server | `S-core` | |
| `app_tx` | 231 | server | `S-core` | the event sender |
| `admissions` | 298 | server | `S-core` | counters of what was launched |
| `picker_source` | 243 | server | `S-search` | a worker |
| `picker_ranking` | 244 | server | `S-search` | a channel; its retiring set becomes tickets |
| `preview_tx` | 266 | server | `S-search` | |
| `preview_rx` | 267 | server | `S-search` | |
| `preview_watchdog` | 270 | server | `S-search` | holds a wall-clock deadline |
| `git_tx` | 281 | server | `S-git` | |
| `git_rx` | 282 | server | `S-git` | |
| `shell_tx` | 312 | server | `S-shell` | |
| `shell_rx` | 313 | server | `S-shell` | |
| `clipboard` | 299 | server | `S-shell` | the reads in flight |
| `state_dir` | 330 | server | `S-files` | where the session and trust files are |
| `remote` | 165 | deleted | `X-remote` | #423 |
| `remote_completion` | 172 | deleted | `X-remote` | #423 |

76 fields stay in the engine, 6 go to the view, 19 to the server and 3 are deleted. Of the 76, 13 lose a named part to the server, and every ticket slot loses its cancel handle. `Editor` itself ends with the 18 fields of `E-core` and one field per sub-state.

## The groups

Every `impl Editor` block belongs to the group of its top-level module under `editor/`. Counted at `51adeb18` with `grep -rn '^impl \(super::\)\?Editor {'`, less the one block under `#[cfg(test)]`: 150 blocks, 139 files, 57 modules, 33.8k lines inside the blocks.

| Group | Sub-state | Modules (blocks) | Blocks | Lines |
|---|---|---|---|---|
| `E-core` | `Editor` | `mod` (1), `document` (3), `panes` (2), `normal` (5), `ex` (2), `cmdline` (1), `dispatch` (1), `input` (1), `view` (1), `help` (1), `explain` (2), `api` (1), `workspaces` (1), `indent` (1) | 23 | 4,818 |
| `E-edit` | `Places` | `transact` (1), `cursor` (1), `visual` (1), `jumps` (1), `undo` (2), `occurrence` (2), `structural_indent` (2) | 10 | 1,809 |
| `E-insert` | `InsertSession` | `insert` (2), `block` (1), `snippet` (1) | 4 | 1,076 |
| `E-repeat` | `Repeat` | `registers` (2), `macros` (1) | 3 | 693 |
| `E-status` | `Status` | `feedback` (2) | 2 | 372 |
| `E-picker` | `PickerState` | `picker` (12) | 12 | 2,854 |
| `E-completion` | `CompletionState` | `completion` (7) | 7 | 2,166 |
| `E-git` | `GitState` | `git` (2), `git_memory` (2), `git_work` (2), `blame` (1), `dive` (1), `permalink` (1) | 9 | 3,372 |
| `E-lsp` | `LspState` | `lsp` (11), `diagnostics` (2), `actions` (1) | 14 | 3,196 |
| `E-term` | `TerminalState` | `terminal` (7), `shell` (1) | 8 | 1,634 |
| `E-files` | `FileState` | `io` (7), `filesystem` (8), `directory` (3), `notify` (3), `recovery` (2) | 23 | 5,428 |
| `E-collect` | `CollectionState` | `collections` (9), `changes` (6) | 15 | 2,760 |
| `E-analysis` | `AnalysisState` | `analysis` (2), `resolution` (2), `matching` (1) | 5 | 1,400 |
| `V` | `ViewState` | `prepare` (3), `theme` (1) | 4 | 562 |
| `S-core` | `Scheduler`, `Session` | `events` (1), `trace` (2), `privacy` (1), `test_support` (1) | 5 | 850 |
| `X-remote` | deleted by #423 | `remote` (6) | 6 | 799 |

`S-host`, `S-search`, `S-git`, `S-shell` and `S-files` hold fields only; the code that uses them is the launch and delivery code inside the feature modules, which #499 converts family by family.

## The pull requests

**#499: the scheduler, built inside the engine.** A family's pull request converts its launches and calls to effects, deletes its channel pair and forwarder, and replaces its clauses of `async_pending`. The 81 gated rows today are 54 launches and 27 calls.

| # | Family | Gated rows | Fields that lose their handles |
|---|---|---|---|
| 1 | The `effect` module, the ticket table, `Scheduler` as a field, the loom campaign. No family converted | 0 (about 600 new lines) | `worker_ids`, `worker_handles` |
| 2 | Search and preview | 7 | `picker`, `retained_search`, `picker_source`, `picker_ranking`, `preview_tx`, `preview_rx`, `preview_loads`, `preview_watchdog` |
| 3 | Git (one helper gates all 14 launches) | 14 | `git_tx`, `git_rx`, `git_discovery`, `hunk_load`, `log_requests`, `card_request`, `dive_requests`, `git_work`, `blame_gutters` |
| 4 | Shell, clipboard read, native open, the interrupt | 5 | `shell_tx`, `shell_rx`, `shell_requests`, `clipboard` |
| 5 | Language servers, with the shutdown threads and the rename calls that have no gate today | 13 | `lsp_servers`, `lsp_state` |
| 6 | File reads, stores, file operations, session and recovery persistence, the watcher's reload | 13 | `io`, `notify`, `filesystem`, `directories`, `recovery` |
| 7 | The engine's workers: analysis, resolution, completion | 18 | `analysis`, `resolution`, `completion` |
| 8 | Terminals | 7 | `terminals` |
| 9 | Close: delete `forward` and the family arms of `connect_events`; `async_pending` is the table; `io_write_pending` is `Class::Write` | 1 | `app_tx` |

The three remaining rows are the remote families, deleted by #423 before this starts. Analysis, resolution, completion and terminals are not in #499's list of families; they are added here.

**#500: the engine's own authority.** The service call sites go through the ports of #532; this is what is left.

| # | What | Size |
|---|---|---|
| 1 | Done: `strop-server/src/config.rs` resolves the path, reads and parses TOML. `strop-engine` owns `Config`, its validation and the pure knob report; the CLI prints it. | One module in each crate |
| 2 | Done: [startup values](session.md#rules) come from `strop-server/src/startup.rs`. `HostEnv` supplies command answers and worker roots; recovery capture and age use `tape.now().unix_ms()`. | No change to the seed or the tick |
| 3 | Recovery store and session persistence become `Job::Persist` | `recovery/store.rs` 325, `recovery/surface.rs` 538, `session.rs` 475, `session/persistence.rs` 96 |
| 4 | Clipboard, the shell process, native open | `registers/clipboard.rs` 120, `shell/process.rs` 396, `io/native.rs` 269 |
| 5 | The local namespace and the watcher subscription, behind the file port | `namespace/local.rs` 227, `notify/subscribe.rs` 217 |
| 6 | The channel's thread side; then the engine's baseline entries are removed and it joins the clean list of #521 | `events/channel.rs` 606 |

**#501: the split.**

| # | Group | Size |
|---|---|---|
| 1 | The scheduler and every `S-` field move to `strop-server`; `Engine::apply` returns `Outputs` | 19 fields; `S-core`'s 5 blocks |
| 2 | `ViewState` (after the first half of #502) | 6 fields, 4 blocks, 562 lines |
| 3 | `Status` replaces `message`: about 610 write sites in 116 files, mechanical, in three pull requests by module family. Tests keep asserting the rendered text | 2 fields |
| 4 to 14 | One sub-state each, smallest first: `E-repeat`, `E-insert`, `E-analysis`, `E-term`, `E-edit`, `E-completion`, `E-collect`, `E-picker`, `E-lsp`, `E-git`, `E-files` | 3 to 23 blocks, 0.7k to 5.4k lines each (table above) |
| 15 | `E-core`: what is left. The modal order that is fixed today by position in `feed_insert`, `feed_picker` and `run_row` becomes one explicit dispatch | 23 blocks |

The checkpoint #534 comes before pull request 3.

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `STATE-1` | `Editor` holds no channel, thread handle, cancel handle, clock or tape | `gate`: tauten A001 and C001 report nothing for `strop-engine`, planned #500; a `grep` of `editor/mod.rs` for `mpsc`, `CancelHandle`, `Instant` and `Tape`, planned #501 |
| `STATE-2` | No command handler reads view state, and painting reads nothing but the `View` | `type`: `ViewState` is not reachable from `Ctx`, planned #501; `strop-view` takes `&View`, planned #502 |
| `STATE-3` | A feature module outside `E-core` does not name `Editor` | `gate`: the module-cycle ratchet of #476 at 12 or fewer, planned #501 |
| `STATE-4` | The largest module cycle in `strop-engine` has at most 12 modules (today 41) | `gate`: the ratchet of #476, planned #501 |
| `STATE-5` | Every field of `Editor` is in the table above with one owner | `test`: planned #476 (the ratchet script compares the struct with this table until the split is done) |
| `STATE-6` | Each pull request leaves the engine tests, the Neovim comparison, the goldens and tape replay unchanged | `gate`: the required CI checks |

## Migration

Order: #495 to #497 first (the edit path is `E-edit`'s contract and does not wait for the split); #498, #526 and #479 give the session its types; #499; #500 and #532 in parallel; #534; #501.

A sub-state pull request does three things: moves the fields into the sub-state (twelve of them exist already as `IoState`, `NotifyState`, `CompletionState` and so on); turns the module's `impl Editor` blocks into `impl` blocks of the sub-state that take `Ctx`; and replaces calls into other features with a call the dispatcher makes. Where moving a block as it is would keep the old shape (a method that reaches five features through `self`), the block is rewritten in that pull request.

The number in `STATE-4` is the size of `E-core` and `E-edit` together if every one of their modules stayed in one cycle, rounded down: the dispatcher, documents, panes, the prompt, the edit path. It is a ceiling, not an estimate.

## Out of scope

Behaviour changes. The names of the sub-states. Splitting `strop-engine` into more crates. The `View` type (#502, `session.md`). Proving the reducer.
