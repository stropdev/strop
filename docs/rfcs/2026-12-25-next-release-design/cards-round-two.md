# C. Cards: round two and the architecture issues

Part of [the next release design](../2026-12-25-next-release-design.md). Round one, and how to read a card, are in [cards-round-one.md](cards-round-one.md).

## Epic #1051

Tracks round two. Nothing to build. Its RFC arrives with pull request #1068, which must merge before the issues link to the mocks on `main`.

## #1052 Switching buffers keeps your place

- **Build:** [A4](shared.md#a4-a-remembered-position-per-buffer-and-pane) in full. Scope: per pane first, then the last pane that showed the buffer.
- **Where:** `crates/strop-engine/src/editor/document/mod.rs:475` (`switch_to`), `crates/strop-engine/src/editor/panes/mod.rs` (`Pane`), `crates/strop-engine/src/editor/jumps.rs` (`JumpRecord`, `map_navigation_records`, `jump_record`, `jump_to`), `crates/strop-engine/src/session.rs` (`capture`, `BufferState`), `crates/strop-engine/src/editor/ex/listing.rs:81`.
- **Witness (from the issue):** `strop a.txt` (100 lines), `60G`, `:e b.txt`, `Ctrl-^`: the cursor must be at 60:1.
- **Edge cases:** a file that got shorter (clamp); a reload from disk; two panes on one buffer keep separate places; closing a pane keeps the document's `last_view`; a terminal buffer keeps its own rule (`restore_terminal_view`); a folder view keeps `remember_directory_view`; `:e +N`, a search hit, a jump and LSP navigation still win; a multi-cursor selection is restored whole (`extras`).
- **Tests:** conformance scenarios for `Ctrl-^`, `:b`, `:bn`, `:bp`, `:e`, `Space b`, `Space f`; two panes; a shorter file; a reload; the `SEEN-1` property test in the engine; the Neovim comparison for `Ctrl-^` and `:b` (`crates/strop/tests/differential/`): Neovim restores the line, so the comparison should now agree where it was an accepted divergence (check `divergences.rs`).
- **Docs:** `docs/editor.md` (buffers), [session.md](../../specs/session.md) if the session contract names what is stored per buffer. **Decision log:** "A buffer returns to the place its pane left it; else to the place its last pane left it".
- **Tape:** bump. **Mock:** none of its own; `open-1`'s `:95` column depends on it. **Needs:** nothing: **start it on day one in the second lane.** **Blocks:** #1054, "Last here" of #451. **Family:** `E-core`, `E-edit`, files (before #500 pull request 3, which moves session persistence).
- **Issue vs code:** the issue guesses `:ls` prints `line 0` "for the same reason". The code prints it on purpose for a buffer no window shows (a comment cites Vim). After this change such a buffer has a record, so the line is real.

## #1053 Staging a file that still has conflict markers

- **Build:** the staging rule of [A8](shared.md#a8-conflicts-parsing-and-the-staging-rule): `scan`, `StatusEntry.marker_line`, `Step::StageMarked`, the refusal of `cc`.
- **Where:** *new* `crates/strop-git/src/conflict.rs`, `crates/strop-git/src/status.rs` (`StatusEntry`), `crates/strop-git-io/src/status.rs`, `crates/strop-engine/src/editor/git_work/keys.rs` (`decide`, `stage`, `Step`), `crates/strop-paint/src/rows/status.rs` (`StatusView`: the row says `1 conflict`).
- **Messages (from `conflict-1`):** `src/ledger.rs still has a conflict at line 31, so it is not staged` and, as the notice's second line, `s again stages it as it is`.
- **Edge cases:** only files Git lists as unmerged are checked, so a Markdown file with a `=======` heading is never refused; a resolved file (no markers) stages on the first `s`; several rows in a visual selection: stage the clean ones, refuse and name the first marked one; "stage all" follows the same rule; a file deleted on one side has no text to scan and stages as today; a binary file is not scanned; the override applies to the row it was asked for, not to the next row.
- **Tests:** unit tests of `scan` (two-way, diff3, several, malformed, a lone `=======`) and of `decide` (refusal, override, another key drops the step, selection, `cc`); a flow test with a real repository where #1024 put them (`crates/strop-server/tests/git_flows/`); the issue's witness ends with `git show HEAD:c.txt` free of markers unless overridden.
- **Docs:** `docs/git.md`. **Decision log:** "Status refuses to stage an unmerged file with markers once; `cc` is refused while Conflicts is not empty".
- **Tape:** bump (a recorded `s` on such a row now refuses). **Mock:** `conflict-1` (shared with #1056). **Needs:** #532 Git (pull request #1024). **Family:** Git.

## #1054 One list for what is open

- **Build:** on [A2](shared.md#a2-list-layout-a-pure-function-of-content-and-size), [A3](shared.md#a3-one-row-model-for-files-buffers-terminals-and-places), [A4](shared.md#a4-a-remembered-position-per-buffer-and-pane).
  - `Space f` gains every open buffer: open files first, marked `open`; then unnamed buffers and terminals; then the project. Open files outside the project and open ignored files are included. Enter on the empty query goes to the previous **file**, never a terminal.
  - `Space b` is the same list filtered to what is open. The bar rests on the previous buffer, whatever it is; the current one is last and marked `here`.
  - Each open row shows the line it will land on and `●` when unsaved.
  - `Ctrl-X` closes the marked buffer and keeps the list open. It refuses where `:bd` refuses and names the buffer.
  - When nothing open matches, Enter looks in all files with the same query.
- **Where:** `crates/strop-engine/src/editor/picker/open.rs` (`open_picker`, `file_priors`, `resting_row`), `picker/keys.rs` (`Key::CtrlD | Key::CtrlX => {}` outside search), `picker/accept.rs`, `picker/sources.rs`, `crates/strop-picker/src/lib.rs` (`Listing`, `Kind`, `Item`, `Payload::Buffer`), the `:bd` refusal in `crates/strop-engine/src/editor/ex/`.
- **One list, two entries:** implement one source that yields open rows then project rows, and a flag "open only". Do not keep two builders. `Kind::Buffers` and `Kind::Files` may stay as kinds for the title and the key row.
- **Edge cases:** rows that are not files match by name only; a remote project has no such rows yet (say nothing, show none); an open terminal named `sh` ranks above files matching `sh` (intended); `Ctrl-X` on the row marked `here` closes the current buffer and the list stays; `Ctrl-X` on unsaved text refuses with a notice (`docs/search.md has unsaved changes, so it stays open` with the hint `enter open it, then :w`); on a running program it refuses and names it; after a close the bar stays on the same index; the count in the title (`7 open`, `1,139 + 2 open`).
- **Tests:** grid goldens at 140, 100, 80 and 48 columns; conformance scenarios for the previous file, the previous buffer, a terminal found by name, closing, both refusals, the fall-through to all files.
- **Docs:** key tables, `docs/search.md`, `docs/editor.md`. **Decision log:** "`Space f` lists what is open first; `Space b` is the same list with only what is open; `Ctrl-X` closes a row".
- **Tape:** bump. **Mock:** `open-1` to `open-7`. `open-alt` is the refused alternative: do not build it. **Needs:** #1038, #1039, #1052. **Family:** picker.

## #1055 Jump list

- **Build:** the jump rows of [A3](shared.md#a3-one-row-model-for-files-buffers-terminals-and-places) with the single walk; `Ctrl-O` and `Ctrl-I` answer with a notice ([A10](shared.md#a10-typed-status-messages-with-key-hints), kind `Trail`): `2 back · open.rs:40 · 8 older` with hints `ctrl-i forward` and `space j list`; `:jumps` opens the list.
- **Where:** `crates/strop-engine/src/editor/picker/open.rs` (`open_jumps_picker`, `jump_items`, `jump_row`), `crates/strop-engine/src/editor/jumps.rs` (`JumpList { entries, position }`), the ex command table in `crates/strop-engine/src/editor/ex/table/`.
- **The bug's witness (from the issue):** `/word` Enter, `n`, `n`, `Ctrl-O` three times, `Ctrl-I`, `Space j`: the current place is listed twice. The cause is in `jump_items`: it lists the selected stored entry and a synthetic live row.
- **Edge cases:** at the newest end there is no `ahead` row; at the oldest end the notice says `oldest`; a place in a closed file reopens it; the bar starts one back, as today; with a count (`3 Ctrl-O`) the notice shows the place reached; places on the same line as `here` are still separate entries if the list stores them (do not merge in the view: fix duplicates in the walk only).
- **Tests:** grid goldens at 100, 80 and 48 columns; `PLACE-1` and `PLACE-2`; a conformance scenario for the witness; the Neovim comparison for `Ctrl-O`/`Ctrl-I` stays green.
- **Docs:** `docs/vim-compat.md` (`:jumps` opens the list instead of printing), `docs/editor.md`.
- **Tape:** bump. **Mock:** `jumps-1` to `jumps-4`. `jumps-3` draws the old modeline: #1038 wins. **Needs:** #1038, #1039. **Family:** picker, `E-edit`.

## #1056 Merge conflicts: what is being merged, and ours, theirs or both

- **Build:** the rest of [A8](shared.md#a8-conflicts-parsing-and-the-staging-rule): `InProgress` on the status snapshot and its head line; the two grounds and the labels on marker lines; `Space a` actions; `]c` and `[c` over conflicts.
- **Where:** `crates/strop-git/src/conflict.rs` (from #1053), `crates/strop-git-io/src/status.rs` or its repository reader (the state files), `crates/strop-paint/src/rows/status.rs`, `crates/strop-engine/src/editor/actions/` (the action list), the hunk navigation in `crates/strop-engine/src/editor/git.rs`, `crates/strop-view/src/buffer/rows/`.
- **Words.** Merge: `Merging voided into main · 1 file to resolve`. Rebase: `Rebasing topic onto main · 1 file to resolve`. Cherry-pick: `Cherry-picking a1b2c3d onto main`. Revert: `Reverting a1b2c3d on main`. The marker lines are labelled from their own text (`<<<<<<< HEAD   ours: main`, `>>>>>>> voided   theirs`). For a rebase see decision F8.
- **Edge cases:** diff3 markers (the base part is removed by all three actions); several conflicts in one file (the action applies to the one under the cursor; the list title says `conflict 1 of 3`); a conflict whose markers the user half-edited is not a conflict any more and offers nothing; grounds must keep 4.5:1 for all inks (theme tests); the action is one undo step.
- **Tests:** unit tests for two-way and diff3, several conflicts, a rebase; a conformance scenario for each action followed by `u`; goldens of `conflict-1` and `conflict-2`.
- **Docs:** `docs/git.md`. **Tape:** bump.
- **Mock:** `conflict-1`, `conflict-2`. **Needs:** #1053, #1038 (the `ACTIONS` key row), #1039 (docked list). **Family:** Git, LSP actions.
- **`]c` and `[c`** walk hunks only today; #1056 has been corrected. One ordered walk over hunks and conflicts is part of this issue.

## #1057 Hunk preview under its line

- **Build:** [A5](shared.md#a5-a-card-under-a-line) with diff rows as the body. Title rule: `unstaged · hunk 1 of 3` and `+1`. Footer: `space g s stage   space g X discard   esc close`. Moving the cursor closes it. A long hunk is cut to the room there is, with `enter full view` leading to today's read-only buffer. After a discard the notice says `hunk discarded` with the hint `u brings it back`.
- **Where:** `crates/strop-engine/src/editor/git.rs`, `git_memory/mod.rs` (the preview's origin, lines 64 and 140), `dive.rs:115`, `strop_paint::Cards`, `crates/strop-view/src/` (the under-card drawing from #1043), `crates/strop-engine/src/editor/dispatch.rs` (a new `InputOwner::HunkCard` beside `HoverCard`, after it in the order).
- **Edge cases:** `Esc` closes it (today only `q` closes the buffer view); the card's keys act on the hunk it shows even if the gutter changed since; a staged hunk says `staged`; in Insert mode the card is not offered; overlay versus inserted rows: [difference 10](mocks.md#differences-between-mocks-and-accepted-text).
- **Tests:** goldens of `hunk-1` and of a long hunk; conformance scenarios for stage, discard then `u`, `Esc`, moving; `crates/strop/tests/git_hunks.rs`.
- **Docs:** `docs/git.md`. **Tape:** bump. **Mock:** `hunk-1`. **Needs:** #1043, #1058 (the lookup it relies on), #532 Git. **Family:** Git.

## #1058 "no hunk here" on a line with a change mark

- **Build:** the first press after a save must answer. The witness is in the issue: a file of the numbers 1 to 100, lines 18 and 32 changed on disk, then `32G`, `ox`, Escape, `:w`, `Space g p`.
- **Cause.** Run three times on a 0.83.0 build, with 0.2, 1 and 4 seconds between `:w` and the keys: the **first** `Space g p` says `no hunk here`, the **second** shows the right hunk. `hunk_under_cursor` (`crates/strop-engine/src/editor/git.rs:350`) calls `refresh_hunks`, then reads `hunk_snapshot`. When the key is out of date (here after the save), `refresh_hunks` starts a job and sets `hunk_snapshot = None` (line 114), so the lookup finds nothing. The runs fit this reading of the code; it was not traced in a debugger. The gutter and the lookup do **not** disagree about lines: both read `HunkSet`'s one `signs` map.
- **Design.** Two parts. (1) A hunk command (preview, stage, discard, unstage) that finds a job running for the current key waits for it as a pending request and answers when it lands; any other key drops the request. "No hunk here" is said only from a settled snapshot. (2) Find why the key is still out of date seconds after the save, and refresh then, so the marks on screen are current too.
- **Invariant.** `HUNK-1`: a hunk command never answers from an absent snapshot. On a line that shows a change mark, the first press finds the hunk.
- **Tests:** the witness as a flow test with a real repository, for all four commands, on the first press; a test that a key pressed while the job runs drops the request; a line without a change still says `no hunk here`.
- **Docs:** none. **Tape:** bump only if recorded sessions change (a refusal becomes a preview). **Needs:** #532 Git. **Blocks:** #1057. **Family:** Git. Related: #305, #240.

## #1059 `Space t`, `Space S` and `Space m x` from a read-only buffer

- **Build:** the gate at `crates/strop-engine/src/editor/normal.rs:153` (`if self.buf().readonly && !row.readonly`) refuses rows whose `readonly` flag is false. The three rows in `crates/strop-engine/src/keymap/bindings/leader.rs` do not edit the buffer: set the flag for them, then audit every row with `readonly: false`.
- **Rename the flag** while there: `readonly: true` reads as "this command is read-only" but is used as "allowed in a read-only buffer". Call it `edits_buffer` with the opposite sense, or keep the name and document it in `Binding`. Either way the audit is the work.
- **Tests:** a test that lists the commands refused in a read-only buffer, by id, as a pinned list: a new refused command is a visible change. A conformance scenario: `Space g g`, `Space t` opens a terminal.
- **Edge cases:** a command that edits *another* buffer (project replace) is allowed from a read-only one; a command that edits this buffer through a picker (`Space a` actions) is refused at apply time, not at open time.
- **Docs:** none. **Tape:** bump (a recorded refusal now acts). **Mock:** none. **Needs:** nothing; quick fix; second lane, early.

## #1060 Remote hosts: connect to what was typed

- **Build:** what the user typed is the first row: `Connect to ssh://build.example`. Pattern entries from the SSH config (`Host *`, `Host *.host`, negations) are not destinations. A rejected entry never becomes the title.
- **Where:** `crates/strop-engine/src/editor/remote/chooser.rs`, `crates/strop-workspace/src/addr/error.rs:54` (the text that became the title), the SSH config reader (`crates/strop-remote/src/hosts/mod.rs`: `HostSources`, `enumerate_hosts`, `HostCandidate::admissible`), `strop_picker::Kind::{RemoteHosts, RemoteAddress}`, `Payload::RemoteConnect`.
- **Design:** the reader returns `Vec<Result<Host, Rejected>>`. The list is built from the `Ok` values only. Rejected entries are counted and reachable through `:explain`, never shown as a title. A typed query that parses as a host or an `ssh://` address yields a synthetic first row with `Payload::RemoteConnect`. Enter takes the first row.
- **Edge cases:** a system include such as `/etc/ssh/ssh_config.d/20-systemd-ssh-proxy.conf` (the issue's machine); `Match` blocks; a typed name equal to a configured host shows one row, not two; an empty query shows only configured hosts; user and port in the typed text.
- **Tests:** unit tests with a config that holds patterns, a system include and a rejected host; a golden of `remote-1`; a conformance scenario: type a new host, Enter connects to it (with the stand-in host the remote tests use).
- **Docs:** `docs/remote.md`. **Tape:** bump if recorded. **Mock:** `remote-1`. **Needs:** #1038, #1039 for the drawing; the engine part can go earlier. **Family:** remote (`X-remote` is deleted later by #423: keep this change small).

## #1061 Splits: a copper bar on the active pane's title

- **Build:** the active pane's title gets `▌` in the accent, through `AccentRole::ActivePaneBar` ([A6](shared.md#a6-accent-roles-that-a-test-can-list)). Inactive panes do not draw a block cursor (a hollow or no caret).
- **Where:** `crates/strop-paint/src/pane.rs` (`PaneTitle`: add `active: bool` if `ActivePane` does not already carry it), the pane title drawing in `crates/strop-view/src/`, the caret drawing for inactive panes.
- **Edge cases:** one pane has no title and no bar; a terminal pane; the bar is a shape as well as a colour, so it shows on a terminal without colour; the GUI window draws the same cell.
- **Tests:** goldens of two and three panes; A6's grid test accounts for the bar.
- **Tape:** bump. **Mock:** `split-1` (its modeline is the old one: #1038 wins). **Needs:** #1036.

## #1062 Terminal: the way back is always shown

- **Build:** a key row ([A1](shared.md#a1-the-bottom-row-one-key-hint-surface)): chip `TERMINAL`, context `sh in tally`, the hint `ctrl-\ ctrl-n` `back to the editor keys` at rank 0, right `main*  3:3`. When narrow the context leaves before the keys.
- **Where:** `crates/strop-engine/src/editor/paint_view/status.rs` (`terminal_hints`, line 225, is replaced by the key row), `InputOwner::Terminal`.
- **Edge cases:** Normal mode on a terminal buffer shows the modeline with the short name, not the row; a terminal whose program set a title; 48 columns: chip and keys only.
- **Tests:** goldens at 100, 80 and 48 columns; the PTY journeys for leaving a terminal stay green.
- **Docs:** `docs/terminal.md` already says the status line shows the way out: now it is true; check its wording.
- **Tape:** bump. **Mock:** `terminal-1`. **Needs:** #1038. **Family:** `E-term`.

## #1063 Changed on disk: both ways out

- **Build:** a notice ([A10](shared.md#a10-typed-status-messages-with-key-hints)): `src/ledger.rs changed on disk; your edits are kept` with hints `:e! take the disk` and `:w! keep yours`. It comes back when `:w` is refused.
- **Where:** `crates/strop-engine/src/editor/notify/reconcile.rs:333` (today's text names only `:w!`), `crates/strop-engine/src/editor/io/save.rs` (the refusal of `:w`).
- **Edge cases:** the notice must survive the next unrelated message: keep the fact on the document (it exists as the state that makes `:w` refuse) and show the notice again on the next refused `:w`, and in `:explain`; a buffer without edits reloads silently as today (`reloaded — changed on disk`, line 463); a file deleted on disk has its own words.
- **Tests:** conformance scenarios: change on disk with edits, `:w` refused shows the notice again, `:e!` takes the disk, `:w!` keeps the buffer; a golden of `disk-1`.
- **Docs:** `docs/filesystem.md`. **Tape:** bump. **Mock:** `disk-1` (old modeline: #1038 wins). **Needs:** A10 slice a. **Family:** files.

## #1064 Folder view

- **Build:** a head line with the folder and the number of items; line numbers still count names only. A key row: `FOLDER  enter open   - up   o new   cw rename   dd trash   g. dotfiles`. A changed row says `new` or `was parse.rs` at the right. The message row is a notice: `2 changes waiting: 1 new, 1 rename` with hints `:w review them` and `:e! drop them`.
- **Where:** `crates/strop-engine/src/editor/directory/` (`mod.rs`, `filter.rs`, `jobs.rs`, `save.rs`), the directory row drawing in `crates/strop-view/src/`, `key_row` for the folder view.
- **Edge cases:** the head line is not a buffer line: it must not be editable, counted or yanked. Draw it as chrome above the pane's rows (the pane loses one row), not as text in the document. The `:w` review stays as it is. A row renamed twice shows the original name. The folder view is a Normal-mode buffer, so its key row replaces the modeline for as long as the view has focus. The mock shows no position on that row; follow the mock (`right` is set only for Insert and the terminal). A pending key or a count still shows, in place of the lowest-ranked hint.
- **Tests:** goldens of `folder-1`; the folder PTY tests (`crates/strop/tests/terminal_editor/folder.rs`); a conformance scenario: new, rename, the notice counts, `:e!` drops.
- **Docs:** `docs/filesystem.md`. **Tape:** bump. **Mock:** `folder-1`. **Needs:** #1038, A10 slice a. **Family:** files.

## #1065 `:s` with confirm

- **Build:** a key row for `InputOwner::SubstituteConfirm`: `CONFIRM  y yes   n no   a all the rest   l this and stop   q stop`. The message row is a notice of kind `Question`: `replace entries with rows?` and, at the right, `3 of 7`.
- **Where:** `crates/strop-engine/src/editor/ex/substitute/confirm.rs:94` (today's `replace with {} (y/n/a/q/l)?`).
- **The total must not make a large file wait.** Show the position alone (`3`) until the total is known. Count the remaining matches in bounded steps between keys, or stop counting above a limit and show `3 of 1000+`. Never scan the whole file before the first question.
- **Edge cases:** a pattern that matches empty; a replacement containing a line break (show it as `↵`); the keys stay the same as Vim's, so the Neovim comparison for `:s///c` stays green.
- **Tests:** goldens of `substitute-1`; a conformance scenario through all five keys; a test with a large file that the first question appears without a full scan (count the lines read).
- **Docs:** `docs/vim-compat.md` only if the wording is listed there. **Tape:** bump. **Mock:** `substitute-1`. **Needs:** #1038, A10 slice a.

## #1066 `]q` and `[q` after references and diagnostics

- **Build:** the same as #1040 for two more lists: Enter on a hit from references (`grr`) and from the diagnostics list sets the `]q` target to that list.
- **Where:** `crates/strop-engine/src/editor/picker/accept.rs`, `crates/strop-engine/src/editor/collections/quickfix.rs:65` (`nothing collected yet — Ctrl-O in search results, references or diagnostics collects them`).
- **Design:** one function `set_walk_list(kind, items, index)` used by search (#1040), references and diagnostics. The message at line 65 changes: it now appears only when no list was ever opened.
- **Edge cases:** diagnostics change while walking: walk the list as it was when opened, and skip places that no longer exist; a list from another project root.
- **Tests:** conformance scenarios for `grr` Enter `]q`, and `Space d` Enter `]q`.
- **Docs:** `docs/search.md`. **Tape:** bump. **Mock:** none. **Needs:** #1040.

## #1049 Undo tree: rows a person can read

- **Build:** one row per change: distance from here (`here`, `1 undo`, `2 undos`, `side branch`), the summary `History::tree_rows` already makes (`+ "text"`, `- "text"`), and the line. Below the list, a diff of what restoring the row would change ([A2](shared.md#a2-list-layout-a-pure-function-of-content-and-size): a list with a preview). Key row: `UNDO  enter restore   j k move   q close`. With #1067, the time sits beside the distance.
- **Where:** `crates/strop-engine/src/editor/undo.rs:23` (`open_undo_tree` drops the summary today), `crates/strop-core/src/history.rs` (`RevisionRow { index, parent, depth, summary, is_current, branches }`, `tree_rows`), `InputOwner::UndoBrowser`, the undo browser's drawing in `crates/strop-view/src/`.
- **Design:** `RevisionRow` gains `line: usize` (the first line the revision touched) and `distance: Distance { Here, Undos(n), Redos(n), Side }`, computed in `strop-core` from the tree. The diff is computed for the selected row only, between the current text and that revision's text, by walking the history without changing it; if the history cannot produce a revision's text without travelling, compute it on a clone of the rope (**unverified** which is cheaper; `EDIT-1` forbids changing the document's rope off the edit path, a clone is allowed).
- **Edge cases:** a revision that only moved the selection; a huge change (cut the summary at 40 cells, the diff at the room there is); the root row; line numbers refer to the text of that revision.
- **Tests:** goldens of `undo-1`; the acceptance cases under `crates/strop/tests/acceptance/undo-browser/`; a unit test of `distance` on a tree with a side branch.
- **Docs:** `docs/editor.md`, [history.md](../../specs/history.md) if it lists `RevisionRow`. **Tape:** bump. **Mock:** `undo-1`. **Needs:** #1038. Does not wait for #1067.

## #1067 Undo history stores when each change was made

- **Build:** [A9](shared.md#a9-wall-clock-time-on-revisions).
- **Where:** `crates/strop-core/src/history.rs` (`Revision`, `commit_pending`, `RevisionRow`), `crates/strop-engine/src/editor/transact.rs:503` (`close_step`), `crates/strop-engine/src/session.rs` (`HistoryState`, `FORMAT`), `tauten-persisted.lock`.
- **Display:** `2 undos · 10 min ago`. Relative time is computed from the action's tick (`tape.now()`), in a pure function `age(now, at) -> String` in `strop-core` or `strop-paint`: under a minute `just now`, minutes, hours, then a date. A time in the future (the clock went back) shows as `just now`.
- **Edge cases:** an old session file (no times: rows show distance only); a clock that goes back (order from the tree); a replay (same ticks, same times); revisions created by a history travel are not new revisions and get no new time; `undo_hash` must not cover `at`.
- **Tests:** the three the issue asks for: a replay gives the same times (`crates/strop/tests/tapes.rs`); an old session file loads (`crates/strop/tests/session.rs` or the engine's session tests, with a fixture written by the current format before the change); a clock that goes back. A unit test of `age`.
- **Docs:** [history.md](../../specs/history.md), [session.md](../../specs/session.md), [tape.md](../../specs/tape.md) (one line: "revision times come from the action's tick"). **Decision log:** "A revision stores the wall-clock second of its commit, from the action's tick; order never comes from it".
- **Tape:** bump. **Mock:** none (it adds text to `undo-1`'s rows). **Needs:** nothing for storage; #1049 for display. **Family:** `strop-core`, session (before #500 pull request 3).
- **Issue vs code:** the issue says the engine has no wall clock on the tape. It has: `Tick.unix_seconds` on every action. The "decide first" point about where the time comes from is settled by the code.

## Architecture issues

The design, slices, proofs and risks are in [architecture.md](architecture.md). These cards add only what a builder needs to start.

### #1030 Super, Hyper and Meta chords

[Design](architecture.md#1030-super-hyper-and-meta-chords). One pull request after #433. Files: `crates/strop-engine/src/editor/input/frontend.rs`, `crates/strop-core/src/frontend_input.rs`. Done when the table test, the PTY test with the issue's three byte sequences and the server-side bridge test pass, and the tape version is raised.

### #1032 Bridge colour and style codes

[Design](architecture.md#1032-one-definition-of-cell-colour-and-style-codes). Two pull requests. Files: *new* `crates/strop-bridge/src/cell.rs`, `crates/strop-server/src/frame_capture.rs`, `crates/strop-gui/src/paint.rs`, `.github/scripts/gui-lints.py`, [bridge.md](../../specs/bridge.md). Done when no raw mask is left in `strop-gui` and the pin test holds today's numbers. No tape change.

### #1033 Presentation boundary and one host-output loop

[Design](architecture.md#1033-the-terminal-frontend-under-the-presentation-rule). Slice 1 at once; slice 2 after #500 pull request 1. Files: *new* `crates/strop-server/src/host.rs`, `crates/strop/src/terminal.rs`, `crates/strop-server/src/ui_stdio/mod.rs`, `crates/strop/src/bin/strop-dev/bench.rs`, `Cargo.toml` (`presentation`). Done when a new `HostOutputs` field fails to compile in one place and `gate-levels.py` checks `strop-editor`.

### #481 Narrow `pub`

[Design](architecture.md#481-narrow-pub). Three small pull requests now (`strop-core-io`, `strop-picker-io`, the `strop` binary crate); the engine last.

### #499 Scheduler

[Design](architecture.md#499-one-scheduler-and-one-ticket-table). Two pull requests: the resolution queue, the watcher start. Close the issue naming the one clause #423 owns.

### #500 No ambient authority

[Design](architecture.md#500-no-ambient-authority-in-the-engine). Six pull requests in the order of [state.md](../../specs/state.md). Pull requests 3 and 6 endanger the release.

### #501 Split `Editor`

[Design](architecture.md#501-split-editor). Group 3 slice a early; everything else after the visible work of its family. The cut line is decision F1.

### #532 Service crates

[Design](architecture.md#532-service-model-and-io-crates). Git (pull request #1024) first; then LSP, picker, files, each after its family's visible work.

### #1029 Kani and loom (blocked)

Not built in this release. [Where its checks attach](architecture.md#where-1029s-checks-attach).
