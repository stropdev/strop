# C. Cards: round one

Part of [the next release design](../2026-12-25-next-release-design.md). Round two and the architecture issues are in [cards-round-two.md](cards-round-two.md).

How to read a card:

- **Build** says what to make in terms of the [shared pieces](shared.md) (A1 to A10) and the [architecture slices](architecture.md).
- **Where** names the files and types. A path was checked to exist unless it says *new*.
- **Tests** name the harness. The harnesses are: grid goldens (`crates/strop-view/src/golden.rs`, files in `crates/strop-view/src/golden/`, updated with `STROP_UPDATE_GOLDEN=1`); conformance scenarios (`crates/strop/tests/conformance/scenarios/*.strop`); PTY journeys (`crates/strop/tests/terminal_editor/`); acceptance scripts (`crates/strop/tests/acceptance/<feature>/<case>.strop` with `.out`); golden tapes (`crates/strop/tests/tapes/`, `STROP_BLESS_TAPES=1`); theme tests (`crates/strop-core/src/theme/tests.rs`, `crates/strop-view/src/theme_tests.rs`, `crates/strop/tests/themes.rs`); the Neovim comparison (`crates/strop/tests/differential/`).
- **Tape** says whether the tape's semantic version rises. "Bump" means: raise it by one from what `main` has when the pull request is rebased for merging, and record the golden tapes again. Two open pull requests never share a number; the second to merge takes the next one.
- **Mock** rows are in the [mock table](mocks.md#the-table). Every visible card ends with the same step: capture the frames, run the comparison, attach the side-by-side pictures to the pull request.
- **Decision log:** each card that changes a contract names the line it adds. The next free number is D-052; take numbers in merge order.

## Epic #1034

Tracks round one. Nothing to build. Close it when every round-one card below is closed, and set `implementation: complete` in the round-one RFC's front matter with an as-built note. Do the same for #1051 and round two.

## #433 Caps Lock (pull request #1028)

- **Build:** nothing new. The fix is written: `KeyEvent::typed` in `crates/strop-core/src/frontend_input.rs`, lowering in `crates/strop-engine/src/editor/input/frontend.rs`, the decoder in `crates/strop-terminal-io/src/vt/input.rs`, all 21 golden tapes recorded again, `docs/your-terminal.md`. Semantic version 43.
- **To do:** on 2026-12-25 the pull request's `gate` and `test (unit-differential)` checks were red. Read the failing log first. One known flake is #1050 (the session stop race), but that is a different test; do not assume. Rebase, make it green, merge it **first**: #1030 and every tape-changing pull request stand on it.
- **Edge cases the issue lists:** Caps Lock with `a`, with Shift, with `1`, with `ä`, with Ctrl; the embedded terminal receives the original event.
- **Still owed by the issue:** a manual check in Windows Terminal and one kitty-protocol terminal, with the result in the pull request; and the Windows window (it takes committed text, so it probably works: pin it with a test).
- **Issue vs code:** the issue cites `crates/strop/src/terminal/decode.rs:291`; the decoder the pull request changes is in `strop-terminal-io`. Both files exist.
- **Done when:** merged, with the manual check recorded.

## #1050 `session stop --force` reply races the exit

- **Build:** the server sends the reply before it exits.
- **Where:** `crates/strop-server/src/ui_stdio/session_server/accept.rs` (`accept_control` spawns a detached thread per request at line 218; `control_request` writes the line), `mod.rs` (`Event::Control` at line 180 sends the answer through `reply`; `Control::Stop` at line 324 sets `host.quit`), `client.rs` (`stop`).
- **Design:** the control request carries a second channel, "written". The control thread sends on it after its `writeln!` and flush, or on error. When a control command made the editor quit, the main loop waits on it with a bound (250 ms) before it returns. A client that never reads cannot hold the exit longer than the bound.
- **Tests:** a unit test with a seam that delays the control thread's write (the module already uses `seam::Builder` for threads): fails before, passes after. A test with a client that connects, sends `stop --force` and never reads: the server exits within the bound. `crates/strop/tests/session.rs::stop_refuses_with_unsaved_buffers_and_force_works` stays.
- **Docs:** one line in [session.md](../../specs/session.md) under the control socket (D-049): "the reply is written before the process exits, within 250 ms".
- **Tape:** none. **Needs:** nothing. **Family:** server only; runs beside anything.
- **Done when:** the delayed-write test is deterministic and the flake does not recur in ten CI runs of the session test.

## #1035 Four themes from Wada plates

- **Build:** Copper = plate 263, Copper Light = plate 343, the green theme = plate 268, Carbide unchanged. Remove Hone, Kiln, Slate, Vellum, Paper and Paper Dark. Starting values: [palettes.md](../2026-12-24-flow-by-flow/palettes.md).
- **Where:** `crates/strop-core/src/theme.rs` (`ThemeId`, `ALL: [ThemeId; 9]` becomes 4, `from_name` at line 260), `crates/strop-core/src/theme/{copper,carbide}.rs`, *new* `theme/alder.rs` (or the name the maintainer picks: decision F2); delete `hone.rs`, `kiln.rs`, `slate.rs`, `vellum.rs`, `paper.rs`. `crates/strop-view/src/style.rs` (`Tokens::readable`). `crates/strop-gui/src/palette.rs` (`THEMES: [(&str, u32, u32); 9]`).
- **Ink rules:** strings, numbers, constants and inline code are leaf green in all three new palettes; amber only for warnings and pending keys. Copper's comments and line numbers are `#968f85`.
- **Edge cases:**
  - `#968f85` is 3.2:1 on a selection and on a bracket pair, 3.8:1 on the preview plane. Lift the ink on those planes through `Tokens::readable(ink, bg)`, not everywhere.
  - Plate 343's selection is 1.42:1 against the page; the existing test wants 1.45. Change the palette value, or change the test's floor on purpose with a line in the decision log. Do not loosen it silently.
  - A config that names a removed theme must start: `from_name` returns the default for the removed theme's lightness (Copper for a dark one, Copper Light for Vellum and Paper) and the editor says so once, as a notice. D-044 said "explicit theme names keep their meaning"; this replaces that sentence.
- **Goldens.** 230 golden files are painted in `hone` and 167 in `vellum`. They must move to Copper and Copper Light. Do it as **two commits in one pull request**: first only rename and re-record on the new themes with no other change, then nothing else. Review the grid diff by sampling each surface, not by blessing. This is the largest mechanical step of the release and it merges before any other redraw.
- **Tests:** `crates/strop-core/src/theme/tests.rs` covers every syntax ink and muted on base, card, cursor line, selection, pair and preview at 4.5:1 (this closes #453). `crates/strop-view/src/theme_tests.rs` and `crates/strop/tests/themes.rs` list four themes. An acceptance case under `crates/strop/tests/acceptance/themes/` for a config naming `hone`.
- **Docs:** `docs/editor.md` (the theme list and the contrast claim; "Carbide every colour 7:1" is 6.96 on the surface: correct it), `CHANGELOG.md`, `:theme`'s list.
- **Decision log:** D-052 "Four themes; a removed theme's name falls back to the default of its lightness, said once; the text floor is 4.5:1 on every plane, by lifting the ink per plane".
- **Tape:** bump (every painted cell changes).
- **Mock:** `code`, `palette-343`, `palette-268`. The text of `palette-343` wins over its picture: strings are green ([difference 2](mocks.md#differences-between-mocks-and-accepted-text)).
- **Needs:** nothing. **Blocks:** every redraw, #453, #994, #1031.

## #453 Theme contrast on every plane

- **Build:** nothing of its own. The floor is settled (4.5:1 for text on every plane) and the tests are part of #1035.
- **Done when:** #1035's pull request says `Closes #453`, the table from the review comment on #434 is run again for the four themes and shows no text below the floor, and `docs/editor.md` states the claim as tested.
- **Issue vs code:** the issue asks for seven themes; four remain.

## #994 The window's theme table checked against `strop-core`

- **Build:** a test in the main workspace that parses the `THEMES` table out of `crates/strop-gui/src/palette.rs` as text and compares each row with `strop_core::theme` (base and text of every `ThemeId`). It fails naming the theme on any difference, a missing theme or an extra one. It also checks `Palette::FALLBACK` against the default theme (that is #1031's test).
- **Where:** *new* test `crates/strop/tests/gui_palette.rs`, or a case in `crates/strop/tests/themes.rs`. `strop-gui` is its own Cargo workspace and cannot depend on `strop-core`, so the test reads the file.
- **Edge cases:** the parse must fail loudly if the table's shape changes (a count check: one row per `ThemeId::ALL`).
- **Tape:** none. **Needs:** #1035 (the table shrinks to four rows there). **Family:** GUI; beside anything.

## #1031 The window starts in the default theme; use or drop `accent` and `cursor`

- **Build:** `Palette::FALLBACK` becomes the new Copper. Decide the two unused fields: **recommendation:** remove `accent` from the bridge's theme fact, because the window draws cells and the accent is already in them; keep `cursor`, but send the theme's cursor colour, not the text colour (`crates/strop-server/src/ui_stdio/mod.rs:222-224`).
- **Where:** `crates/strop-gui/src/palette.rs`, `crates/strop-server/src/ui_stdio/mod.rs`, `crates/strop-bridge/src/lib.rs` (the theme fact), [bridge.md](../../specs/bridge.md).
- **Edge cases:** removing a field from a bridge fact is a protocol change. Check the bridge's version rule in [bridge.md](../../specs/bridge.md) before choosing; if removal costs a protocol version, keeping the field and drawing the caret with it is the cheaper answer (decision F10).
- **Tests:** #994's test covers the fallback. A bridge test that every theme field sent is read by the window (a list in the test, so an unused field is a visible choice).
- **Tape:** none unless the fact is recorded in frames (**unverified**). **Needs:** #1035, #994.

## #1036 Copper only for "you are here"

- **Build:** [A6](shared.md#a6-accent-roles-that-a-test-can-list) in full. Then the drawing changes: Normal chip without fill; position as copper text; matched letters bold instead of copper; folders, key hints, help keys, headings and branch names in secondary or text ink; search matches on the pair plane with the current one filled; pickers and cards without side borders and loose rules; the scrollbar a half cell (`▐`) in a near-guide ink.
- **Where:** `crates/strop-view/src/style.rs` (`Tokens`, `source_position`, `scrollbar_thumb`), the 23 view files that read `t.accent`, `crates/strop-view/src/statusline/chip.rs`, `crates/strop-view/src/card.rs`, `crates/strop-view/src/buffer/rows/overlays.rs` (search matches).
- **Edge cases:** the scrollbar must stay visible. `the_scrollbar_thumb_is_visible_on_every_theme` in `crates/strop-view/src/theme_tests.rs` asks 3:1 (#446). A near-guide ink will fail it. Either choose an ink that passes, or lower the rule on purpose with a decision-log line (decision F4). The current match must differ from the others without colour alone: fill versus plane.
- **Tests:** the two tests of A6; goldens of a search with several matches (`search` mock); the theme test for the thumb.
- **Docs:** `docs/editor.md` where it describes the modeline position block and match colours.
- **Decision log:** "The accent marks only where you are: the roles are `AccentRole::ALL`".
- **Tape:** bump. **Mock:** `search`, and every later frame. **Needs:** #1035. **Blocks:** #1061.

## #1037 Function names: precedence, then bold definitions

- **Build:** [A7](shared.md#a7-syntax-classes-and-tie-breaking). Two commits: the tie-break fix with its tests; then the definition classes and the bold.
- **Where:** `crates/strop-syntax/src/spans.rs` (`LayeredSpan`, `flatten`), `crates/strop-syntax/src/lib.rs` (`Class`, `Class::from_capture`, the push of captures near line 365), `crates/strop-syntax/queries/<lang>/highlights.scm`, `crates/strop-view/src/style.rs` (`Tokens::syntax`, `class`).
- **First step:** prove the cause. Write the failing test (Rust: `fn push` is `Function`, not `Variable`) before changing `flatten`. If the test passes without the change, the cause is elsewhere: stop and report.
- **Edge cases:** injected layers still lose to their host as today; a macro keeps its class; a method call (`ledger.total_cents()`) is a call, plain; a type definition (`struct Entry`) is bold, a type use is not; languages whose query has no definition capture get a strop-owned pattern in a separate file.
- **Tests:** the per-language table (20 languages) in `strop-syntax`; the tie regression; the highlight benchmark before and after in the pull request.
- **Goldens:** any golden that shows code with a function or type definition changes (bold). The milestone text lists #1037 as able to run beside the redraw queue. That holds for its first commit only if the function ink equals the variable ink in the theme the goldens use; the second commit redraws. **Treat it as a redraw**: it takes a slot in the queue, right after #1035.
- **Docs:** `docs/editor.md` (highlighting).
- **Tape:** bump (cells change). **Mock:** `function-names-343`, `code`. **Needs:** #1035 for the final inks.
- **Issue vs code:** the issue says "likely cause, not proved". The reading of `flatten` and of the Rust query supports it (A7); still unproved until the test.

## #1038 Modeline and the bottom row

- **Build:** [A1](shared.md#a1-the-bottom-row-one-key-hint-surface). The modeline: left `chip  folder/file ●  outer › inner`; right `pending · search count · diagnostics · LSP! · Spaces:N · rec · branch · line:col`. The percentage goes. `LSP?` goes from the row; the message and `:explain` keep the fact, including for an untrusted project. Visual shows the number of lines. A terminal shows `sh in tally`.
- **Where:** `crates/strop-paint/src/lib.rs` (`StatusLine`: drop `percent`, `hints`; `View.status` becomes `View.bottom`), *new* `crates/strop-paint/src/keyrow.rs`, `crates/strop-engine/src/editor/paint_view/status.rs` (the `LSP?` badge at lines 254 to 270), *new* `paint_view/keyrow.rs`, `crates/strop-view/src/statusline/{layout,chip,scope,services}.rs`, `crates/strop-view/src/picker/hints.rs` (deleted), `crates/strop-view/src/lib.rs` (`render` order).
- **Edge cases:** the nine states of `modeline-new-100`; at 48 columns only chip, name, pending keys, `LSP!` and position remain; a recording (`rec @q`) and a remote host (`ssh:buildbox`) keep their place; a name longer than the row is cut from its folder first; a key row at 100 columns with splits, `ctrl-x close` and filters needs short labels ([difference 8](mocks.md#differences-between-mocks-and-accepted-text)).
- **Tests:** grid goldens at 100, 80 and 48 columns for every state in the mock; `KEYROW-1` to `KEYROW-3`; `crates/strop-view/src/statusline/tests.rs` for the drop order.
- **Docs:** `docs/editor.md` (the status line), `docs/terminal.md`, the key tables where they describe a footer.
- **Decision log:** "The bottom row shows the keys of the surface that owns input; cards under a line keep one footer line".
- **Tape:** bump. **Mock:** `modeline-new-100`, `-80`, `-48`. **Needs:** #1035, #1036. **Blocks:** #1039, #1041, #1042, #1049, #1054, #1055, #1062, #1064, #1065, A10 slice a.
- **Issue vs mock:** `jumps-3`, `split-1` and `disk-1` still draw the old modeline; this card wins.

## #1039 Lists: whole paths, boxes that fit, splits, one way out

- **Build:** [A2](shared.md#a2-list-layout-a-pure-function-of-content-and-size) and the file rows of [A3](shared.md#a3-one-row-model-for-files-buffers-terminals-and-places). New keys in every list that opens a place: `Alt-V` opens in a split to the right, `Alt-S` below. `Ctrl-C` closes any list at once. `Esc` stays two-step; the row says `esc keys` while typing and `esc close` after. Files: the file on screen is not offered first; the last one is, marked `open · last`.
- **Where:** `crates/strop-paint/src/geometry.rs`, `crates/strop-engine/src/editor/prepare/geometry.rs`, `crates/strop-engine/src/editor/picker/keys.rs` (`feed_picker`: `Key::CtrlC` is a no-op today; `picker_alt_chord`; `Key::Alt(letter) => toggle_search_mode`), `picker/accept.rs`, `picker/open.rs` (`file_priors`), `crates/strop-view/src/picker/`, the key tables in `crates/strop-engine/src/keymap/`.
- **Edge cases:**
  - `Alt-V` and `Alt-S` must not be Alt toggles of the Search picker. The issue says neither letter is one today: confirm in `toggle_search_mode` before binding.
  - Legacy terminals send Alt as an Escape prefix. The lone-Escape rule (`docs/your-terminal.md`) decides; the PTY test covers both encodings.
  - A list kind that cannot open in a split (themes, actions) ignores the keys and does not show them (`KEYROW-1`).
  - At 130 columns exactly the preview is at the right.
  - The Search help lines use the full list area.
- **Tests:** grid goldens at 140, 100, 80 and 48 columns; the four `list_layout` unit tests; a PTY test for `Alt-V` and `Alt-S` in legacy and kitty encodings (`crates/strop/tests/terminal_editor/`); a conformance scenario for `Ctrl-C` and the two-step `Esc`.
- **Docs:** key tables, `docs/search.md`, `docs/editor.md`, `docs/vim-compat.md` if `Ctrl-C` in a list differs from Vim's command line.
- **Tape:** bump. **Mock:** `find-1` to `find-4`. **Needs:** #1038. **Blocks:** #1054, #1055, #1041. Related: #968.
- **Issue vs mock:** `find-1` to `find-3` say `esc close` in the first state; the text says `esc keys` first. The text wins.

## #1040 Project search carries on in the file

- **Build:** Enter on a hit makes the query the last search (`repeat.last_search`), so `n`, `N` and the highlight work. The result list becomes the target of `]q` and `[q` without collecting it first. The message is a notice ([A10](shared.md#a10-typed-status-messages-with-key-hints)): `hit 3 of 30` with the hint `]q next`.
- **Where:** `crates/strop-engine/src/editor/picker/accept.rs` and `search.rs`, `crates/strop-engine/src/editor/normal/search.rs` (`LastSearch { query, backward }`), `crates/strop-engine/src/editor/collections/quickfix.rs`.
- **The filtered query.** A query with filters or Boolean terms writes the search register only when it has **one positive literal or pattern term**: that term. Otherwise it writes nothing and the notice says `n needs one search term; ]q walks the hits`. This is the same "one target" decision #967 needs: put it in one function in `strop-picker` (`search_replacer` at `crates/strop-engine/src/editor/picker/mod.rs:307` already asks a close question) and use it for both.
- **Edge cases:** a regex query stays a regex for `n`; case rules follow the query's, not `ignorecase`; the list is replaced by the next search or collection; a hit in a file that changed since the search lands on the nearest match on that line, or the line.
- **Tests:** conformance scenarios: `n` after a hit, `]q` across files, a filtered query, a Boolean query that writes nothing.
- **Docs:** `docs/vim-compat.md` and `docs/search.md` (the search register has a new writer). **Decision log:** "Opening a project-search hit sets the last search and the `]q` list".
- **Tape:** bump (recorded sessions that press `n` after a hit end elsewhere). **Mock:** none. **Family:** picker, collections, `E-repeat`. **Blocks:** #1066.

## #1041 Find and replace

- **Build:** on [A1](shared.md#a1-the-bottom-row-one-key-hint-surface), [A2](shared.md#a2-list-layout-a-pure-function-of-content-and-size) and [A10](shared.md#a10-typed-status-messages-with-key-hints). One row per match with `old→new` in place; a dropped match says `left out`; nothing looks deleted until With holds text, and an empty With says what Enter would do. The review is drawn like Git status with the hunk keys. After writing, the user is back where they started with the notice `Replaced 7 in 5 files, all written.` and the hint `space a undo or show the diff`.
- **Where:** `crates/strop-engine/src/editor/picker/replace.rs`, `picker/search.rs`, `crates/strop-engine/src/editor/changes/` (the review), `crates/strop-view/src/picker/rows/`, `crates/strop-paint/src/rows/`.
- **Keys stay:** `Space R`, Find, Tab, With, Enter, Enter. The last `q` is no longer needed. Key rows: `SEARCH  enter review 7   tab field   ctrl-x leave out hit   ctrl-d file   esc close` and `REVIEW  enter write 5 files   ]c [c hunks   q back to search`.
- **Edge cases:** #967 (below) is fixed here. #85: how long the review buffer lives decides what the undo offers: keep the result reachable from `Space a` for as long as the written files are unchanged; when one changed, the action says so instead of undoing half. The write path and its permission checks do not change. A write that fails for one file reports which files were written.
- **Tests:** grid goldens for the four states; a conformance scenario for the whole flow and for undo after returning; the existing refusal test at `replace.rs:544-568`.
- **Docs:** `docs/search.md`. **Tape:** bump.
- **Mock:** `replace-1` to `replace-4`. `replace-3` and `replace-4` say 7 although `replace-2` left one out: they continue from `replace-1` ([difference 5](mocks.md#differences-between-mocks-and-accepted-text)).
- **Needs:** #1038, #1039. **Family:** picker, changes.

## #967 Replace shows two edits for a Boolean search

- **Build:** part of #1041. When the query has no single positive target, the list shows the hits as evidence, no `old→new` pairs, and the key row has no `enter review`. The row says why: `replace needs one search term`.
- **Where:** the shared "one target" function named in #1040; `crates/strop-engine/src/editor/picker/mod.rs:307` (`search_replacer`); `picker/replace.rs`.
- **Tests:** a grid golden at 48×12 with `retry AND request` (the issue's witness); a conformance scenario for the refusal; the positive control `retry NOT failed` still offers the review.
- **Done when:** #1041's pull request says `Closes #967`.

## #1042 Completion

- **First:** check the claim in the issue with rust-analyzer: does `Tab` write server rows into the text? The review used a stand-in server. Record the answer in the pull request before designing around it.
- **Build:** the menu stays open after a trigger character: the two-character minimum in `crates/strop-engine/src/editor/completion/admission.rs` (near line 98) is skipped for the trigger and for the letters typed after it in the same session. Buffer words the server already offers are dropped; the `lsp`/`buf` column goes (`CompletionItem.source` stays in the model for ranking, it is no longer drawn). A dim bar marks the first row and `Ctrl-Y` takes it. `Tab` chooses. Enter makes a new line until something is chosen. The signature sits beside the name, the kind at the right, the documentation under the list. The bottom row is A1's: `INSERT  tab choose   ctrl-y accept push   ctrl-e dismiss   enter new line`.
- **Where:** `completion/admission.rs`, `completion/presentation.rs`, `crates/strop-engine/src/editor/paint_view/keycards.rs` (`completion_view`, `MENU_ROWS = 6`), `crates/strop-paint/src/lib.rs` (`CompletionView`, `CompletionItem`, `LABEL_CELLS = 28`, `chords`), `crates/strop-view/src/` completion drawing. Placement uses `under_line` ([A5](shared.md#a5-a-card-under-a-line)).
- **Edge cases:** the footer must not offer a key that is refused (`KEYROW-1`: today it offers `Ctrl-Y` and refuses it); a menu near the bottom goes above the line; the documentation is cut with "N more rows", never the list; a server that answers late must not reopen a dismissed menu.
- **Tests:** a conformance scenario typing `self.pu` with a scripted server: the menu is open after every key (no flicker); goldens of the three states; the PTY completion tests (`crates/strop/tests/terminal_editor/completion.rs`).
- **Docs:** `docs/editor.md` (completion). **Tape:** bump.
- **Mock:** `completion-1` to `completion-3`. `completion-4` is "Later: parameters": **out of scope**. `completion-3`'s bottom row is cut at `^e back to pu`: fit it with short labels.
- **Needs:** #1038. **Family:** completion, LSP.

## #1043 Hover and diagnostics

- **Build:** [A5](shared.md#a5-a-card-under-a-line) for hover. The diagnostic in the text uses the full severity ink (today `t.dim(t.severity(severity))` in `crates/strop-view/src/buffer/rows/overlays.rs:40`). The message row repeats the diagnostic only when the text had no room. `Space d`: the message on the first line, the place at the right, the preview below ([A2](shared.md#a2-list-layout-a-pure-function-of-content-and-size)).
- **Where:** `crates/strop-paint/src/lib.rs` (`Cards`), `crates/strop-view/src/hover_card.rs`, `overlays.rs`, `crates/strop-engine/src/editor/lsp/` (hover), `editor/diagnostics/`, `paint_view/echo.rs`.
- **Edge cases:** "no room" is decided in the engine from the prepared row's free cells, so the window and the terminal agree; a hover with only a signature has no rule and no body; an empty hover shows nothing; hover Markdown with HTML is shown as text.
- **Tests:** goldens: hover under the line, hover above when there is no room, a diagnostic with and without room; `UNDER-1` to `UNDER-3`; the severity ink at 4.5:1 on the cursor line (theme tests).
- **Docs:** `docs/editor.md`. **Tape:** bump. **Mock:** `hover-new`. **Needs:** #1038. **Blocks:** #1057. **Family:** LSP.
- **Issue vs mock:** the hover card keeps a footer line of its own (`enter open as a page   any key close   6 more rows`). That agrees with #1038, which removes footers only from surfaces that own the bottom row.

## #1044 Key cards

- **Build:** groups with names, labels of at most four words, full width, docked to the bottom rows; fewer columns when narrow. Labels are written by hand beside the bindings. Keys are told from labels by weight, not colour (this answers #65 with "no colour" for cards).
- **Where:** `crates/strop-engine/src/keymap/mod.rs` (`Binding { keys, desc, labels, sections, ... }`, `SECTIONS`), `keymap/bindings/*.rs`, `crates/strop-engine/src/editor/cards.rs` (`pending_card`), `paint_view/keycards.rs` (`which_key`), `crates/strop-view/src/which_key.rs`, `strop_paint::Card` / `CardRow`.
- **Design:** a binding has `group: &'static str` and `card: &'static str` (the short label). The group order is a table beside `SECTIONS`. A pure function in `strop-paint` lays groups out in columns for a width: as many columns as fit the widest group, groups never split across columns unless the card would exceed half the frame.
- **Edge cases:** `g` has 41 keys: groups Go to, Move, Change, Select, More; a prefix with one group has no group title; the card never covers the cursor line if it can avoid it; at 48 columns one column and a "more" count.
- **Tests:** a test over every binding: it has a group, and its card label is at most four words and 18 cells; the help page and the cards read the same table (one test compares them); goldens of `Space` and `g` at 100 and 48 columns.
- **Docs:** the generated key tables. **Tape:** bump. **Mock:** `keys-space-new`, `keys-g-new`. **Needs:** #1036. Does not need #1038.

## #1045 Leaving with unsaved work

- **Build:** notices ([A10](shared.md#a10-typed-status-messages-with-key-hints)).
  - `:q`, `:qa` and closing give one warning that names the file: `src/ledger.rs has unsaved changes.` with hints `:wq save and quit` and `:q! discard`. `:qa` names the files (up to three, then a count) and offers `:wqa`.
  - `:e other` keeps the changed buffer and opens the other file, as `Space f` does. `:e!` still discards.
  - The recovery card says when the draft was saved and how much differs (lines added and removed), not `r6 · 982 B`. `e` and `esc` are one choice.
  - `:recover` no longer prints `cohort 2 captured at 1798153136000`; it prints a time and a count.
- **Where:** `crates/strop-engine/src/editor/ex/files.rs:99` (`unsaved changes — :e! to force`), the quit commands in `crates/strop-engine/src/editor/ex/`, `crates/strop-engine/src/editor/recovery/surface.rs` (lines 271 and 300), `explain.rs:265`, `strop_paint::Cards.recovery`.
- **Edge cases:** `:e other` when the other file is the same file; `:e` with no argument on a changed buffer still refuses (it means reload); a readonly changed buffer; many unsaved files at 48 columns; the time on the recovery card comes from the draft's stored milliseconds and the action's tick, never a clock read.
- **Tests:** conformance scenarios for each exit, and for `:e` with changes, going back (the place is kept: #1052) and undoing. Acceptance cases under `crates/strop/tests/acceptance/recovery/`. No path loses text: each scenario ends by asserting both buffers' text.
- **Docs:** `docs/vim-compat.md` (`:e` on a changed buffer differs from Vim), `docs/editor.md`. **Decision log:** "`:e file` keeps a changed buffer open".
- **Tape:** bump. **Mock:** `quit-new`. **Needs:** A10 slice a; better after #1052. **Family:** files, recovery (do before #500 pull request 3).

## #1046 Small fixes

Six separate small pull requests, or one with six commits. Each has its own test.

| Item | Where | Test |
|---|---|---|
| Messages take italics and bold from the code under them | `crates/strop-view/src/echo.rs`: reset the row's cells before drawing. Done by A10's drawing rule; if A10 slice a lands first, only the test is left | a golden with an italic comment under the message row |
| `:%s` says nothing when it finishes | `crates/strop-engine/src/editor/ex/substitute/mod.rs`: `13 changes on 12 lines` | conformance scenario; compare the wording with Neovim's in `docs/vim-compat.md` |
| `:thme` gives no suggestion | `crates/strop-engine/src/editor/ex/mod.rs:265` (`not an editor command`): suggest the nearest command name, reusing the filter language's suggestion function (its location was not read: **unverified**) | unit test: `:thme` suggests `:theme`; a far word suggests nothing |
| Every line of the commit buffer has a green "added" bar | the gutter signs for the commit message buffer: it has no base to diff against, so it gets no signs | golden of the commit buffer |
| The Git log shows `HEAD ->` | `crates/strop-view/src/diff/log.rs:109-123`: mark the current branch by weight, not by the text `HEAD ->` | golden of the log |
| After `gd`, flash the target | `crates/strop-engine/src/editor/lsp/navigation.rs`, the existing yank flash | conformance: the flash range is set after `gd` |

- **Tape:** bump for each item that changes cells. Batch them so the tapes are recorded once.
- **Family:** the commit buffer and the log are Git: after #1024.

## #451 Newcomer exits

- **Build:** the welcome screen of the mock: no card border, no tildes; the starting keys including `:w` and `:q`; "Last here": Enter returns to the last place. In Normal mode `Ctrl-C` and `Ctrl-Q` answer with a notice whose hint is `:q quits`; `Ctrl-S` answers `:w saves`. The keys stay unbound.
- **Where:** `crates/strop-view/src/lib.rs` (`render_welcome`), `strop_paint::Cards.welcome`, `crates/strop-engine/src/editor/normal.rs` (lines 65 and 215: `not an editor command: {key}`).
- **"Last here".** The place is the active buffer of the last session for this project (`BufferState`, after [A4](shared.md#a4-a-remembered-position-per-buffer-and-pane) every buffer has its line). A headless run and a run with a file argument show no "Last here". Enter on the welcome screen with no last place does nothing. This is new behaviour from the comment of 2026-12-24, not in the issue's original scope.
- **Edge cases:** the welcome screen at 60×20 (the issue's second size); `Ctrl-C` while a key is pending still cancels it and says nothing; `Ctrl-X` keeps its Vim meaning (decrement), the issue's body lists it as silent but its scope does not include it.
- **Tests:** goldens for the three messages and the welcome screen at 100×30 and 60×20; `strop compat` unchanged (the issue's criterion); a conformance scenario for Enter on "Last here".
- **Docs:** `docs/editor.md` (first run). **Tape:** bump. **Mock:** `welcome-new`. **Needs:** #1036, A10 slice a; A4 for "Last here".
