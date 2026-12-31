# Changelog

Earlier releases cite designs by number; find the original decision and its delivery issue in the [RFC registry](https://github.com/stropdev/strop/blob/main/docs/rfcs/README.md).

## Unreleased

## 0.85.4 — 2026-12-31

### Fixed

- **Selections are visible with `NO_COLOR`** ([#1206](https://github.com/stropdev/strop/issues/1206)). Selected text, the range an operator is about to act on and extra cursors are shown reversed. Search hits, the matching pair and changed words in a diff are underlined.
- **A log that git cut short is completed** ([#1211](https://github.com/stropdev/strop/issues/1211)). git 2.54 can stop a log halfway and still report success. strop now reads it once more and adds the missing commits. If git stops early again, the message line says that older commits may be missing. This also works on remote hosts.

### Changed

- **Comments are checked on the brightest backgrounds** ([#1207](https://github.com/stropdev/strop/issues/1207)). Two new recorded screens show a comment on the yank flash and on changed words in a diff, in all four palettes. No colour changed.
- **Licences and security advisories are checked before each release** ([#1212](https://github.com/stropdev/strop/issues/1212)).
- **Tauten 2.11.1** ([#1198](https://github.com/stropdev/strop/issues/1198)). Every crate lists the packages it may use, and OpenSSL is banned at any depth. A new package or a banned one fails the build gate.

## 0.85.3 — 2026-12-30

### Changed

- **Tauten's paved path** ([#1198](https://github.com/stropdev/strop/issues/1198)). Clocks, files, processes and the environment are reached only through handles made once at startup: tauten 2.4 finds no ambient access left, and new access fails the build gate. Every function is within the complexity limit (98 were over it).
- **The look is checked in every palette** ([#1200](https://github.com/stropdev/strop/issues/1200)). Each recorded screen names theme roles instead of colours and must mean the same in all four palettes; every screen is also checked at six widths for legible text, whole key hints, aligned columns and the accent marking only where you are.

### Fixed

- `NO_COLOR` no longer removes bold and underline along with the colours, and an empty `NO_COLOR` counts as unset.
- The line number of a skipped hit in Replace is readable on the selected row.
- A completion snippet with a backslash before a character outside ASCII no longer crashes the editor.
- Starting in a directory whose path is not absolute reports that instead of crashing.

## 0.85.2 — 2026-12-30

### Changed

- **Tauten v2.2.0 boundaries** ([#1198](https://github.com/stropdev/strop/issues/1198)). New file, clock, environment or process access outside startup now fails the build gate, and so does a type that is serialized without a locked schema. 64 session, trace and tape shapes are locked, up from 36, with no format change: existing sessions, recovery files and recordings still load.
- **Fewer ways to crash.** Impossible-by-construction code paths replace most of the remaining `unwrap` and `unreachable!` calls in the editor, the completion worker, the picker and the search-query parser.

## 0.85.0 — 2026-12-29

### Added

- **AST text objects, function motions, and syntax expand/shrink** ([#351](https://github.com/stropdev/strop/issues/351)). Operate on `if`/`af` (function), `ic`/`ac` (class/type), `ia`/`aa` (comma-aware argument), and `i/`/`a/` (comment) with live preview matching execution; jump across functions with `]m`/`[m`/`]M`/`[M`; and expand or shrink Visual selections up and down the syntax tree with `an`/`Alt-o` and `in`/`Alt-i`.
- **Soft line wrap and display-line motions** ([#1183](https://github.com/stropdev/strop/issues/1183)). Enable `:set wrap`, `:set linebreak`, and `:set breakindent` (or configure them in `config.toml`) to wrap long lines cleanly without repeating gutter numbers on wrapped continuation rows, and move by screen row with `gj`, `gk`, `g0`, `g^`, and `g$`.
- **Prose and comment reflow** ([#1184](https://github.com/stropdev/strop/issues/1184)). Format paragraphs, comments, and Markdown lists with `gq{motion}`, `gqq`, and Visual `gq`, configured by `:set textwidth=N` or per-language `textwidth` in `languages.toml`, applied as a single undo step and verified against Neovim.
- **Unified multi-file review buffer (`ExcerptSet`)** ([#1180](https://github.com/stropdev/strop/issues/1180), [#1194](https://github.com/stropdev/strop/issues/1194), [#74](https://github.com/stropdev/strop/issues/74), [#85](https://github.com/stropdev/strop/issues/85)). Review edits across multiple files inside one real editable buffer with `[x]`/`[ ]` skip toggles, protected seam headers, `EXCERPT` bottom chrome, pre-applied previews matching `:w`, atomic revision-checked writes, single-step cross-file cohort undo, and LSP `workspace/applyEdit` routing.
- **Declarative key remapping in `config.toml`** ([#80](https://github.com/stropdev/strop/issues/80)). Define recursion-free `noremap` bindings under `[keys.normal]`, `[keys.visual]`, and `[keys.insert]` (including multi-key insert chords with a 150 ms timeout), reflected automatically in key cards and `Space ?`.
- **External formatters in `languages.toml`** ([#1106](https://github.com/stropdev/strop/issues/1106), [#1109](https://github.com/stropdev/strop/issues/1109)). Configure per-language `[language.LANG] formatter = { command, args }` with `{file}` expansion, `:trust` gating, a shared 3-second formatting deadline, minimal changed-line application, and non-blocking `auto_format` on `:w`.
- **Wasm tree-sitter grammar host** ([#1182](https://github.com/stropdev/strop/issues/1182)). Load custom `:trust`-approved `.wasm` tree-sitter grammars from `languages.toml` inside a pure-Rust static-musl `wasmi` sandbox with zero host/WASI I/O, a 16 MiB linear memory cap, and deterministic fuel limits.
- **Interactive session attach, `:detach`, `--on-host`, and `strop ctl`** ([#1095](https://github.com/stropdev/strop/issues/1095), [#1100](https://github.com/stropdev/strop/issues/1100), [#1101](https://github.com/stropdev/strop/issues/1101), [#1179](https://github.com/stropdev/strop/issues/1179)). Detach live sessions with `:detach` and reattach interactively in any terminal via `strop session attach NAME`; edit directly on a remote Linux host with `strop --on-host ssh://[user@]host[:port]/path`; and script running sessions over a `0700`/`0600` UNIX socket with `strop ctl open|collect|reload|status` (plus `STROP_SOCKET` exported into `:!cmd`).
- **Process suspend (`Ctrl-Z`)** ([#1172](https://github.com/stropdev/strop/issues/1172)). Suspend strop cleanly to your shell with `Ctrl-Z` and resume with `fg`, restoring terminal modes and repainting on `SIGCONT`.

### Changed

- **Visual Polish v2** ([#1188](https://github.com/stropdev/strop/issues/1188)–[#1193](https://github.com/stropdev/strop/issues/1193)).
  - **Palette contrast**: zero-debt WCAG contrast sweep across Copper, Copper Light, Alder, and Carbide, plus softer `›` scope separators.
  - **Find File & Buffers**: unified 2-row tonal header with `files` / `open` scope toggle (`Tab`), raised prompt well, adaptive folder column, bold+underline fuzzy match highlights, preview line counts, and single-`Esc` close.
  - **Search & Replace**: right-aligned `Aa` `.*` `\b` mode chips, column-1 `×` skip gutter with strikethrough on excluded hits, live paired `-`/`+` diff preview, and inline `old→new` preview during `:%s///gc`.
  - **Cards, Which-Key & narrow modelines**: clearer key-vs-description contrast in Which-Key (advertising `Space !` and `Space =`), direct single-key `s`/`u`/`X`/`]c`/`[c` on under-line Hunk cards, top hairlines on Hover/Completion cards, unified `▎` inline diagnostic bars, and preserved `… › innermost` scope at 48 columns.
  - **Shell output & Unix filters**: structured `[Shell Output]` header rule with command, exit badge, and elapsed time; clickable/navigable `path:line[:col]` links for `gf`; `SHELL` bottom row with `R` rerun; and live `bg.preview` wash over target lines during ranged `:'<,'>!cmd` and `!<motion>cmd` filters.
- **Synchronous incremental tree-sitter under 2 MiB** ([#1181](https://github.com/stropdev/strop/issues/1181), [#1004](https://github.com/stropdev/strop/issues/1004)). Buffers smaller than 2 MiB re-parse synchronously during edits, undo, and redo so syntax highlighting and structural indentation never lag behind typing; multi-codepoint IME commits undo and redo cleanly as single steps.
- **Protocol 3 binary bridge framing** ([#1097](https://github.com/stropdev/strop/issues/1097), [#1098](https://github.com/stropdev/strop/issues/1098), [#1099](https://github.com/stropdev/strop/issues/1099), [#1178](https://github.com/stropdev/strop/issues/1178)). Replaced JSON-lines stop-and-wait bridge frames with a pure-Rust little-endian binary styled-span codec, per-frame deduplicated style tables, blank RLE runs, byte-budgeted windowed frames (`FRAME_CAP = 8`, `BYTE_BUDGET = 32 KiB`), and write-only OSC 52 capability negotiation.
- **TUI-first workspace & architecture** ([#500](https://github.com/stropdev/strop/issues/500), [#501](https://github.com/stropdev/strop/issues/501), [#1171](https://github.com/stropdev/strop/issues/1171), [#1172](https://github.com/stropdev/strop/issues/1172), [#1176](https://github.com/stropdev/strop/issues/1176), [#1177](https://github.com/stropdev/strop/issues/1177)). Retired `strop-gui`, Zig/libghostty embedded terminals, and 11 redundant crates into a 14-crate workspace with 13 compiler-checked pure (`effects = []`) crates (`strop-engine`, `strop-lsp`, and `strop-picker` are now effect-free), `World` + 8 isolated feature reducers, and `#![deny(unreachable_pub)]` workspace-wide.
- **Verified foundation & Tauten v2.1.0** ([#510](https://github.com/stropdev/strop/issues/510)–[#514](https://github.com/stropdev/strop/issues/514), [#1029](https://github.com/stropdev/strop/issues/1029), [#1143](https://github.com/stropdev/strop/issues/1143)–[#1145](https://github.com/stropdev/strop/issues/1145), [#1185](https://github.com/stropdev/strop/issues/1185)–[#1187](https://github.com/stropdev/strop/issues/1187), [#1196](https://github.com/stropdev/strop/issues/1196), [#1197](https://github.com/stropdev/strop/issues/1197)). Moved cursor remapping, the edit spine, the undo history tree, position-mapping rules, grammar span lowering, ticket scheduling/admission, and bridge protocol machines into `strop-kernel` with 100 calibrated Lean 4 claims (`Tauten.Calibrate`), added deterministic stateful reducer fuzzing, stated-bound exhaustive checks with planted-fault negatives, 25 Loom thread-seam campaigns, and upgraded to `tauten v2.1.0` with selective `allowed_deps`, compiler-native `[structure]` budgets, and locked workspace effects.

### Fixed

- **Ring-0 invariant bypasses** ([#1145](https://github.com/stropdev/strop/issues/1145)). Enforced `POS-10` disjointness on every `SelectionSet` mutation and deserialization, routed scrolling through saturating kernel viewport helpers, and eliminated overflow paths in `cohortguard`.
- **Lost wake-up races in picker flow control and source worker** ([#1029](https://github.com/stropdev/strop/issues/1029)). Fixed `Flow::release` (`Permit::drop`) notifying waiting producers without holding `Flow::waiting`, and fixed `SourceWorker::with_stall_timeout`'s watchdog-spawn error path storing `closing` without locking `state`.
- **Engine hygiene** ([#1146](https://github.com/stropdev/strop/issues/1146)). Eliminated double validation/sorting in `commit_batch` via `AdmittedBatch`, aligned `StaleRevision` errors across `commit_snapshot` and `travel`, and split over-ceiling source files under 750 production SLOC.

## 0.84.0 — 2026-12-27

### Changed

- **Undo tree and revision timestamps** ([#1049](https://github.com/stropdev/strop/issues/1049), [#1067](https://github.com/stropdev/strop/issues/1067)). Each edit stores when it was committed from the action's tick (keeping old sessions compatible). `Space u` renders readable distance (`here`, `1 undo`, `side branch`), relative age, edit summary, line number, a live diff preview of restoring the selected revision, and the `UNDO` bottom row.
- **Hunk preview card** ([#1057](https://github.com/stropdev/strop/issues/1057)). `Space g p` previews the hunk under the cursor line with `unstaged`/`staged · hunk N of M`, inline diff rows, `Space g s` stage / `Space g X` discard / `Space g u` unstage / `Enter` full view, and `Esc` or cursor movement to close. Discarding shows `hunk discarded` with `u brings it back`.
- **Remote hosts** ([#1060](https://github.com/stropdev/strop/issues/1060)). Typing a host or `ssh://` address in `Space o` offers `Connect to ssh://…` as the first row without duplicating configured hosts, and rejected SSH config entries are counted in `:explain` instead of replacing the picker title.
- **Welcome screen and newcomer exits** ([#451](https://github.com/stropdev/strop/issues/451)). The welcome screen is borderless with no filler tildes, lists `:w` and `:q`, and supports returning to the last place with `Enter`. Idle Normal `Ctrl-C`, `Ctrl-Q`, and `Ctrl-S` explain `:q` and `:w` without binding those keys.
- **Flow-review polish** ([#1046](https://github.com/stropdev/strop/issues/1046)). `:s` reports how many changes landed on how many lines, unknown Ex commands suggest the closest typo fix (such as `:thme` → `:theme`), commit buffers no longer paint green added bars, Git log marks the current branch cleanly without `HEAD ->`, and `gd` flashes the destination.
- **Folder view** ([#1064](https://github.com/stropdev/strop/issues/1064)). Directory buffers show a non-editable folder head line above the numbered names, a `FOLDER` bottom row in Normal mode, `new` and `was <original>` labels on edited rows, and a pending-changes notice naming `:w review them` and `:e! drop them`.
- **Substitute confirmation** ([#1065](https://github.com/stropdev/strop/issues/1065)). `:s///c` names all five keys on the `CONFIRM` bottom row and shows the replacement question alongside bounded match progress (`3 of 7`, `3 of 1000+`) without scanning an entire large file before the first prompt.
- **Changed on disk** ([#1063](https://github.com/stropdev/strop/issues/1063)). When a file with unsaved edits changes or is deleted on disk, the warning names both ways out (`:e! take the disk` and `:w! keep yours`, or `:w! write it back` and `:bd! drop buffer`) and repeats them if `:w` is refused or `:explain` is opened.
- **Terminal** ([#1062](https://github.com/stropdev/strop/issues/1062)). While typing in an embedded terminal, the bottom row always shows `ctrl-\ ctrl-n back to the editor keys` (dropping the launch context before the keys at narrow widths, and never letting an untrusted program title replace the launch label).
- **Splits** ([#1061](https://github.com/stropdev/strop/issues/1061)). With more than one pane open, the active pane's title rule leads with a copper bar (`▌`) and inactive panes no longer show a filled block cursor.
- **Merge conflicts** ([#1056](https://github.com/stropdev/strop/issues/1056)). `Space g g` names the active merge, rebase, cherry-pick or revert and how many files still need resolution. Unmerged files tint both sides, label the conflict markers, include conflict openers in `]c` and `[c`, and offer `Keep ours`, `Keep theirs` and `Keep both` under `Space a` as one undoable edit.
- **Jump history** ([#1055](https://github.com/stropdev/strop/issues/1055)). `Space j` or `:jumps` lists the current place once, with the filename, line and number of steps to each destination. `Ctrl-O` and `Ctrl-I` show where you landed and how many places remain.
- **Files and Buffers** ([#1054](https://github.com/stropdev/strop/issues/1054)). `Space f` finds open files outside the project, ignored files, scratch buffers and terminals. `Space b` shows only open buffers. Both show where you'll land. `Ctrl-X` closes a buffer without leaving the list, refusing unsaved work and running programs.
- **References and diagnostics** ([#1066](https://github.com/stropdev/strop/issues/1066)). Open a hit from `grr` or `Space d`, then use `]q` and `[q` to visit the rest without collecting them or changing your search.
- **Unsaved work** ([#1045](https://github.com/stropdev/strop/issues/1045)). `:e file` keeps the previous buffer and its undo history. Quit warnings name the files and offer to save before discarding. Recovery shows the draft's age and how many lines it would add or remove.
- **Key cards** ([#1044](https://github.com/stropdev/strop/issues/1044)). Press `Space` or `g` to see short labels grouped by task. The card uses the width of the window and counts any choices that do not fit. `Space ?` gives the full descriptions.
- **Hover and diagnostics** ([#1043](https://github.com/stropdev/strop/issues/1043)). `Space k` shows formatted documentation next to the current line. `Enter` opens the full page. Diagnostics use their severity color and move to the message area when the line is full. `Space d` shows the message first and previews the location below.
- **Insert completion** ([#1042](https://github.com/stropdev/strop/issues/1042)). After a trigger such as `.`, suggestions stay open as you type. The first suggestion shows documentation without changing the text. `Ctrl-Y` accepts it, `Tab` chooses, and `Enter` still starts a line until you choose. Buffer words no longer repeat names from the language server.
- **Replace across files** ([#1041](https://github.com/stropdev/strop/issues/1041), [#967](https://github.com/stropdev/strop/issues/967)). `Space R` previews each edit inline. Queries with several positive terms show matches without suggesting a replacement. Review the diff with `]c` and `[c`, then press `Enter` to write and return. `Space a` shows the diff or undoes the whole replacement if the files are unchanged.
- **Project search** ([#1040](https://github.com/stropdev/strop/issues/1040)). Open a hit to repeat its term in the file with `n` and `N`. Use `]q` and `[q` to visit the other results without collecting them first. When the query has several positive terms, your previous search stays intact.
- **File picker and lists** ([#1039](https://github.com/stropdev/strop/issues/1039)). `Space f` puts the previous open file first and shows the preview below the list under 130 columns. Lists without previews fit above the bottom row. `Alt-V` opens a location in a split to the right, `Alt-S` below. `Ctrl-C` closes a list in one step.
- **The bottom row** ([#1038](https://github.com/stropdev/strop/issues/1038)) shows the file before the branch and scope, and the line and column instead of a percentage. Visual mode counts selected lines. Lists, completion menus and other active surfaces put their available keys on that row. Only a failed language server shows `LSP!`; use `:explain` to check why a server did not start.

### Fixed

- **Message rows** ([#1046](https://github.com/stropdev/strop/issues/1046)) no longer inherit highlighting from the text underneath. Action hints use only the room left after the message.
- **Scrollbar** ([#1117](https://github.com/stropdev/strop/issues/1117)). Git marks now sit beside the scrollbar instead of cutting gaps in it or hiding it entirely in long files.
- **Git hunks** ([#1058](https://github.com/stropdev/strop/issues/1058)). Preview, stage, discard and unstage work on the first press after a save. If the gutter is still computing the diff, the command waits for its result without blocking input. Pressing another key cancels the waiting command.

## 0.83.0 — 2026-12-26

### Added

- **Four themes** ([#1035](https://github.com/stropdev/strop/issues/1035), [#453](https://github.com/stropdev/strop/issues/453)). Copper is the default. Try `:theme copper-light` for light paper, `:theme alder` for green or `:theme carbide` for a cooler dark background. Comments and syntax text keep at least 4.5:1 contrast even in a selection. A config naming a retired palette starts in Copper or Copper Light and reports which one.

- **Windows preview (source only).** On Windows, run the terminal editor inside WSL. The separate [native window](https://github.com/stropdev/strop/blob/v0.83.0/docs/gui.md) is not packaged in 0.83.0 ([#382](https://github.com/stropdev/strop/issues/382)). If you build it from source, these changes are included:
  - **Mouse** ([#398](https://github.com/stropdev/strop/issues/398)): clicks, drags, double and triple clicks, the wheel and the right and middle buttons reach the editor.
  - **Windows clipboard** ([#399](https://github.com/stropdev/strop/issues/399)): `"+` and `"*` use it, and Ctrl+Shift+V and Shift+Insert paste it. The write happens off the window's thread, retries when another program holds the clipboard and says so in the strip when it gives up ([#1015](https://github.com/stropdev/strop/issues/1015)). A paste whose owner never answers is dropped after a second instead of stalling your keys ([#986](https://github.com/stropdev/strop/issues/986)). Texts over 1 MiB cross in pieces, up to 64 MiB ([#408](https://github.com/stropdev/strop/issues/408)).
  - **Input methods** ([#375](https://github.com/stropdev/strop/issues/375)): Japanese, Chinese and Korean IMEs and the emoji panel compose at the cursor in Insert mode, the command line and picker fields.
  - **Theme and scale** ([#443](https://github.com/stropdev/strop/issues/443), [#401](https://github.com/stropdev/strop/issues/401)): the window starts in Copper and follows `:theme`, light or dark ([#1031](https://github.com/stropdev/strop/issues/1031)); it follows the Windows display scale, with no seams between cells, and draws a character the font lacks smaller instead of shifting the grid.
  - **Drag and drop** ([#409](https://github.com/stropdev/strop/issues/409)): dropping a file from Explorer opens it in the current editor, as `:e` would.
  - **Crash log and startup errors** ([#445](https://github.com/stropdev/strop/issues/445), [#440](https://github.com/stropdev/strop/issues/440), [#439](https://github.com/stropdev/strop/issues/439)): a panic in the window is written to `%LOCALAPPDATA%\strop\crash.log` (the last five), and a strop that is missing, too old, or a `cwd` or `user` WSL does not know is explained in plain words. `strop-gui.exe .\notes.txt` finds a path relative to where you started it. A key held when the window loses focus is released ([#971](https://github.com/stropdev/strop/issues/971)), and a worker that dies is shown instead of leaving the window silent ([#1016](https://github.com/stropdev/strop/issues/1016)).
  - **Alt+F4 and Alt+Space** stay with Windows ([#438](https://github.com/stropdev/strop/issues/438)). The close button asks strop to quit as `:qa` would: with an unsaved buffer strop refuses, says so on the screen and the window stays open ([#1014](https://github.com/stropdev/strop/issues/1014)).
- **Sessions that outlive the window** ([#405](https://github.com/stropdev/strop/issues/405)). `strop session serve NAME [FILE]` starts an editor with no window, `strop session attach NAME` attaches to it over stdin and stdout, `strop session list` shows names, process ids and whether one is attached, and `strop session stop NAME` quits as `:qa` would (`--force` quits anyway). With `session = "name"` in `gui.toml` the window attaches instead of starting its own editor, and closing it only detaches: buffers, undo history, registers, language servers and terminals are still there when the next window attaches. A second window takes the session over and the first says so.
- **The mouse in the editor** ([#360](https://github.com/stropdev/strop/issues/360)): a click on a tab label switches tabs, a click on a pane title focuses the pane, a click on a picker row selects it and a double click answers it, and the wheel over a picker moves the selection or scrolls its preview. A double click on a row in a folder, git status, log or help buffer is Enter. Alt-click plants a cursor at the pointer or removes the one there, and Ctrl-click places the cursor and runs `gd`.

### Changed

- **The accent marks your place** ([#1036](https://github.com/stropdev/strop/issues/1036)). Normal has no fill and the position is bold accent text. A stronger fill follows the current search match as you press `n` or `N`. List matches are bold, cards have no frame, and a half-width bar shows how much of the file is visible.

### Fixed

- **Saving and quitting** ([#1085](https://github.com/stropdev/strop/issues/1085)): `:wq` now closes an unchanged file even if the file watcher sees the save before the editor gets its receipt.
- **Git status** ([#1053](https://github.com/stropdev/strop/issues/1053)) warns before staging an unmerged file that still contains conflict markers. Press `s` again on that file to stage them deliberately. Staging a section, Visual selection or all files (`S`) skips those files. `cc` refuses to start a commit until every conflict is resolved and staged.
- **Function and type definitions** ([#1037](https://github.com/stropdev/strop/issues/1037)) are bold. Calls stay plain, and a generic identifier match no longer hides a more specific function name.
- **Read-only buffers** ([#1059](https://github.com/stropdev/strop/issues/1059)) allow non-editing actions such as `Space t`, `Space S` and `Space m x`. Edits still check their target.
- **Super, Hyper and Meta chords** ([#1030](https://github.com/stropdev/strop/issues/1030)) no longer run the bare key in the editor. In Normal mode, Super+x no longer deletes a character.
- **Caps Lock types capitals** ([#433](https://github.com/stropdev/strop/issues/433)). A terminal with the kitty keyboard protocol sends `a` plus a Caps Lock state, and strop dropped the state. It now applies in text, the command line, pickers and Normal mode (`j` is `J`, as in Vim); with Shift it types a lowercase letter, and Ctrl and Alt chords are unchanged. Programs in a terminal pane that don't use the protocol, such as a shell, get the capital too.
- A search pattern with a `[[:` opener and no `:]` after it (`/[[:]`) no longer panics: `[` is an ordinary member, as in Neovim, so `[[:]` matches `[` or `:`; `[[:a` and `[[:alpha:` are refused as unclosed classes ([#973](https://github.com/stropdev/strop/issues/973)). The same change brings in more Vim pattern behaviour from the corpora: collection escapes and character codes, `\%o`, a leading `*` as a literal, refusals for `\+ \= \? \{` and `\&` where Vim has none, refusal of option classes (`\i \k \f \p`), `\ze` before `\zs`, and a quantifier after `\c` as a literal.

### Bridge and build

- **Three new bridge capabilities, no protocol bump.** `detach` (a window can leave a session running and reattach), `open` (the window asks the editor to open a file, `Request::Open`) and `clipboard_chunks` (a clipboard text over one message crosses in 1 MiB chunks, 1 to 64 MiB, either side can cancel; [#408](https://github.com/stropdev/strop/issues/408)). A side that lacks one simply does not use it; protocol 2 is unchanged. The editor sends no frame when the paint equals what the window already acknowledged: typing 100 characters went from 203 frames to 101 ([#442](https://github.com/stropdev/strop/issues/442)).
- **Recordings:** tape semantics move to version 51 for the new behaviour and painted cells. Buffer switches restore the last selection and scroll in each pane ([#1052](https://github.com/stropdev/strop/issues/1052)), and a recorded letter with Caps Lock on now types its other case ([#433](https://github.com/stropdev/strop/issues/433)). Tapes recorded with 0.82.0 are refused; record them again. `Request` gained two variants, `Close` and `Open`.
- **Service crates** ([#532](https://github.com/stropdev/strop/issues/532)). The engine now reaches the terminal and Git through their service interfaces. `strop-server` connects them to `strop-terminal-io` and `strop-git-io`. `strop-core`, `strop-trace` and their I/O crates join `strop-terminal` on the clean list ([#972](https://github.com/stropdev/strop/issues/972)).

## 0.82.0 — 2026-12-14

### Changed

- **Copper is the new default.** For the same palette on warm paper, use `:theme copper-light`. Both draw on [Alder Linux](https://alderlinux.dev/) and Sanzo Wada’s *A Dictionary of Color Combinations*. All seven earlier themes are still available. To keep the previous default, set `theme = "hone"` in `~/.config/strop/config.toml`.
- `Ctrl-d` and `Ctrl-u` scroll the window as in Vim. The scrollbar now sits behind Git marks rather than hiding them.
- **Threadline** links the current line number and status position and traces the block around the cursor. **Hunk rail** puts old and new line numbers beside an expanded Git patch. **Paired ink** highlights just the match and its replacement in `Space R` and joins the selected pair with a bracket.
- **Recordings:** replay and export read trace schema 3 only. Tape semantics are now version 42; older semantics are refused. Record a new tape with this version before replaying it.

### Fixed

- Repeating a Visual edit with `.` no longer leaves a selection anchor that later edits can strand inside a UTF-8 character. `gv` and `gi` track lines added or removed above their positions.
- Pasting text with bare carriage returns inserts line breaks. Frontend pastes now obey the paste size limit too.
- Renaming a file no longer stalls subsequent language-server notifications behind `workspace/didRenameFiles`.
- A normal save checks the original bytes as well as file metadata, so a change on disk with an unchanged modification time is not silently overwritten. Writing a collection no longer reports its own write as an external change.

### Removed

- **Configuration:** `strop config` now lists six settings: `theme`, `mouse`, `auto_format`, `tab_size`, `indent_style` and `completion.auto_popup`. Remove `indent_detect`, `indent_guides`, `search_show_hidden`, `search_respect_ignore`, `cursor_fade`, `completion.enabled` and `[language.*]` from older configurations. The editor no longer reads `.strop/workspace.toml`.
- **Keys and commands:** use `%`, `vi` and `va` instead of `mm`, `mi` and `ma`; `ms`, `mr` and `md` stay. Use `gb`, `gB` and the selections menu instead of `Q`, `Space c`, `Space C`, `:select-next` and `:select-all`. Use `Space s` and `Space j` for `:symbols` and `:jumps`.
- **Windows and clipboard:** `Space w` keeps the numbered windows only. Use `Ctrl-w`, `:vs`, `:sp` and `:q` for window operations, `:terminal` for `Space T`, and `"+y`, `"+p`, `"+P` for `Space y`, `Space p`, `Space P`. Use `:view` instead of `:set ro`.
- **Command line:** replace `strop help` with `strop --help`, `strop remote` with `strop ssh://…`, and `--log-file` with `--log=PATH`.

### Bridge and build

- **Typed facts on the bridge** ([#533](https://github.com/stropdev/strop/issues/533)). A frame can carry the document title with its unsaved marker, the theme's base, text and accent colours, and whether the mouse is captured, each only when the window said it can use it, and only when it changed. The window sets its title from the first. A frame that fails the window's checks now ends the session with a `Bye(Failed)` that names the reason.
- **Bridge protocol 2** (`strop --ui-stdio` and the window). `Hello` carries the range of protocols a side speaks and the capabilities it can use; both sides run one `negotiate` and use the highest common protocol, so a later update on one side of WSL no longer locks the other out when the ranges still meet. When they do not, each side names both ranges and versions, says which one is older and how to update it. A session now ends with a typed `Bye` (`Quit`, `Detached`, `Mismatch`, `Failed`) and the window decides by its kind, never by its wording. A window or editor of protocol 1 is refused ([#523](https://github.com/stropdev/strop/issues/523), [#444](https://github.com/stropdev/strop/issues/444)).
- **The release build traps on integer overflow** (`overflow-checks = true`), so the shipped binary and the tested one have the same arithmetic: an underflow ends the editor with a panic instead of wrapping silently. Measured cost on the budgeted benchmarks: a few percent, inside their margins ([#474](https://github.com/stropdev/strop/issues/474)).

## 0.81.0 — 2026-12-08

### Added

- **An early preview of a native Windows window.** `crates/strop-gui` is a Windows program that runs strop inside WSL, next to your files, and paints its screen in a window of its own with the strop icon. There is no download for it yet ([#382](https://github.com/stropdev/strop/issues/382)): build it on Windows from a checkout with `cargo build --release` in `crates/strop-gui`, install this release inside WSL with `install.sh`, and run `target\release\strop-gui.exe`, optionally with a file (`strop-gui.exe C:\src\main.rs` opens it through `wslpath`). `%APPDATA%\strop\gui.toml` picks the WSL `distro`, `user`, starting directory (`cwd`, default `~`), the `strop` command and the `font` and `font_size` (Consolas 15 by default). The window and the editor inside WSL must speak the same protocol version; when they don't, the window says so and asks you to run `install.sh` inside WSL. It is keyboard only for now: the mouse ([#398](https://github.com/stropdev/strop/issues/398)), the Windows clipboard for `+` and `*` ([#399](https://github.com/stropdev/strop/issues/399)), IME composition ([#375](https://github.com/stropdev/strop/issues/375)) and Narrator ([#402](https://github.com/stropdev/strop/issues/402)) are not in it yet, and dropping a file on the window only says that drag and drop arrives in [#409](https://github.com/stropdev/strop/issues/409).
- **`strop --ui-stdio [FILE]`** runs the editor for a program like that window: instead of drawing on a terminal, it sends the same cells the terminal would show as length-prefixed JSON messages on stdout, and reads keys, text, paste, mouse and resizes on stdin. Both sides say which protocol version they speak before any file is opened, and a mismatch ends the session with both versions named. `-` is refused as the file, because stdin carries the protocol. A clipboard copy too large for one message is refused with a visible message, and the register keeps the copied text.

## 0.80.0 — 2026-11-30

### Added

- **The mouse.** A click puts the cursor on the character under the pointer, in the pane under the pointer, and focuses that pane; a click in the line numbers goes to the start of the line, below the text to the last line. A drag selects in Visual mode, and dragging past the top or bottom edge scrolls. A double click selects the word, a triple click the line, a right click extends the selection to the pointer and a middle click puts the `"*` register there. The wheel scrolls the pane under the pointer three lines without focusing it, and moves its cursor only when the cursor's line would leave the screen; sideways it scrolls six columns. The mouse is on by default: hold Shift to select text with the terminal, or turn it off with `:set mouse=` (`:set mouse=a` turns it back on, `mouse = false` in the config file keeps it off).
- **PageUp and PageDown** scroll a page, like `Ctrl-B` and `Ctrl-F`.

### Changed

- **Key change: marks are set with `gm`, and `m` is the match prefix (as in Helix).** Type `gma` where you typed `ma`; `'a` and `` `a `` jump as before, and jumping to a mark that is not set reminds you of `gma`. `m` now starts the match commands: `mm` jumps to the matching bracket (like `%`), `ms` adds a pair around a motion (`msiw(`), around the line's text (`mss"`) or, in Visual, around each selection, `mr("` replaces a pair, `md(` deletes one, and `mi(` / `ma(` select inside / around (like `vi(` / `va(`). Macros recorded with `ma` need recording again.
- **`ds` `cs` `ys` and Visual `S` no longer surround.** Use `md` `mr` `ms` and Visual `ms`. Visual `S` changes the selected lines again, as in Vim.
- **A card for every pending key.** After `z`, `ctrl-w`, `[`, `]`, `q`, `@`, `"`, an operator (`d`, `c`, `y`, …), `di`/`va`/`mi`, and wherever a pair is expected (`md`, `mr(`, `msiw`), a card at the bottom lists what can follow. `"` lists the registers with their first line; `q` and `@` list the recorded macros. Each key has its own short label, and the cards use as many columns as fit: the `g` card shows everything at 100×30.
- **Surround works at every cursor and every selection**, as one undo step: two cursors inside one pair change it once. `m` as the pair means the nearest pair of any kind (`mdm`, `mrm"`, and the objects `im` / `am`), a count picks the pair (`2md(` removes the second parentheses out), any other punctuation wraps with itself (`msiw*`), and `V ms{` puts each brace on its own line and indents the body. After `mr(` the two delimiters it will replace are highlighted before you type the new pair. A key that can never be a pair is refused at once instead of leaving the editor waiting.
- **Cursors that meet become one.** After `Space c dd` on two lines one cursor is left, and the `2×` count is always true.
- **Every edit acts at every cursor.** With several cursors, `~`, `r`, `J`, `gJ`, `Ctrl-A`, `Ctrl-X`, `gc`, `a` and `A` now change the text at each cursor, as one undo step; before, they used only the first cursor (`A;` on `aa` / `cccc` gave `aa;` / `;cccc`). Cursors on one number or on one line change it once. The few commands that act at one cursor (`R`, `gi`, `&`, `g&`, the `!` filter, Visual block and Visual `Space y`) drop the other cursors and say "1 of N cursors".
- **Undo brings the cursors back.** `u` after an edit made at several cursors puts the cursors back where they were before it, and `Ctrl-R` puts them where the edit left them: `gB cx Esc u` on three `foo` lines leaves a cursor on each `foo` again.
- **Visual works with several cursors.** `v` and `V` stretch every cursor into a selection, motions extend each, and every Visual command acts on each (`d`, `c`, `y`, `p`, `J`, `r`, `~`, `>`, `Ctrl-A`, `gc`, `o`). `I` and `A` insert at the start or the end of each selection, so `gB` then `I` types at every occurrence. Esc gives back as many cursors; a second Esc leaves one.
- **A yank from several cursors puts one piece back at each.** `Space c yiw` on `aa` / `cc`, then `P`, gives `aaaa` / `cccc`, and a put over several selections gives each its own piece. With a different number of cursors, or read as one text (`:reg`, the clipboard), the register is the pieces joined by newlines, as before.
- **`gb` makes the occurrence it adds the main cursor, and the view follows it,** so an occurrence further down the file comes into view. `Space m x` drops the main selection and makes the one before it main; during `gb` that skips the occurrence, and the next `gb` goes on past it. `:select-skip` and `:select-pop` are gone: `Space m x` does both jobs.
- **`Space C` adds a cursor on the line above**, and `Space c` and `Space C` take a count: `3 Space c` adds three cursors below.
- **`Q` plants a cursor that stays.** Press `Q`, move, press `Q` again: every place you pressed it keeps a cursor while motions move only the main one, and the statusline says `planting`. Esc ends planting, and from then on the cursors move and edit together; a second Esc leaves one. An edit typed while planting ends it and acts at every cursor.
- **Files open with the indentation they use.** strop reads the leading whitespace of a file's first 1,000 lines and takes the widest indent width some line steps by, as long as most indented lines fit it. Files that used to fall back to `Spaces:4` now open as what they are: a YAML workflow with `'release/**'` in it, a shell script with `src/*.c`, C with `*p = 1;`, Python with `r"\w+"`, Vim script, and Go or a Makefile with only a few indented lines. A 4-space file with one block at 2 stays 4.
- **When the file shows nothing, its language decides.** Go and Makefiles use tabs; YAML, JSON, TOML, Lua, Lean, JavaScript, TypeScript, HTML, CSS, Ruby, shell, CMake, C and C++ use two spaces; Rust, Python, Java, C#, PHP, Fish and SQL use four. A new empty `.yml`, `.json`, `.lua` or `.lean` file starts at 2. Markdown is always 2, because a numbered list's continuation lines are not an indent width; a Makefile always uses tabs, because a recipe needs one. Files strop knows nothing about still use `tab_size` and `indent_style`.
- **`[language.<name>]` in config.toml** sets `tab_size` and `indent_style` for one language (`[language.go]`, `[language.make]`, `[language.markdown]`). It beats the built-in language default and loses to what the file itself shows.
- **A tab is drawn at the tab width, not the indent width.** A GNU-style C file (two-space indentation, eight columns stored as a tab, as in libstdc++ headers) now shows `Spaces:2` with its tabs eight columns wide, and new indentation is typed as spaces. In other space-indented files a tab is drawn `tab_size` wide. `:tab-size N` still sets both.
- **`>>`, `<<`, `:>` and `:<` work as in Vim:** they measure a line's indentation with the tab width, move it by the indent width, and write it back in the buffer's style, so a tab-indented line shifted in a space-indented file becomes spaces.
- **Detection runs again** when a file is reloaded after changing on disk, and when `:tab-size auto` or `:indent-style auto` clears an override. Saving a scratch buffer under a name, or `:saveas`, applies the new language's default.
- **`:explain` shows the evidence:** `detection: spaces 2 — 41 of 44 space-indented lines, 12 steps of 2; tabs 0`, and the tab width with its source when it differs from the indent width.

### Fixed

- **An arrow key after an operator** is its motion, as in Vim: `d` then Down deletes two lines instead of answering "not an editor command: d". Home and End work the same way (`d` then End is `d$`).
- **`Ctrl-Y` and `Ctrl-E` keep the cursor's screen column** when they move it: on `X` of `abcdX` below `ééééX`, `Ctrl-Y` lands on the `X` above, not on the third `é`.
- **A mouse report left on by another program** (`ESC [ M` and three bytes) is ignored instead of typing three characters.
- `ysiw{`, `ysiwB` and `cs"{` wrote the opening brace twice (`{it{`); every surround key now uses the one pair table.
- With `"` pending, the statusline showed `"` followed by a stray character.
- Typing with thousands of cursors no longer slows down with their square: each key places every cursor in one pass.

### Proofs

- Where a click lands is proved: the pane under the pointer, the line on its row, the text column past the line numbers and the character that owns it. A click on any cell where a character is drawn lands on that character, both halves of a wide character pick it, and after the wheel pulls the cursor onto the screen the next frame leaves the view where the wheel put it.
- Detection, the choice between sources, and the column arithmetic of shifts are proved in the kernel: the counts are exact, a detected width is one some line steps by, with four fifths of the indented lines on its grid and no wider candidate that fits; a file printed at one width detects as that width; tabs and spaces win a mixed file only two to one; each setting comes from the strongest source that names it; a tab style has one width; both widths stay within 1–16; and the whitespace written for a column reaches exactly that column.
- Merging a set of selections, placing every cursor after a batch of edits, and choosing the innermost pair around the cursor are proved functions in the kernel: merged selections are apart, nothing is lost, the primary is tracked, merging twice changes nothing, and the one-pass placement equals the per-cursor computation it replaces.
- Where an edit made at every cursor leaves each cursor is proved: a cursor any distance past its own edit's start moves exactly as that start does. Which piece of a register each cursor puts is a proved kernel function: its own piece exactly when the register holds one per cursor, and the whole text otherwise.

## 0.79.0 — 2026-11-29

### Changed

- **Search runs on Rust's regex engine.** You still type Vim patterns (`\(…\)`, `\|`, `\<word\>`, `\{n,m}`, `\zs`, smartcase), but every pattern is now fast: a regex whose only match is on the last line of a 500 MB file is found in about 0.7 s, and no pattern can hang the editor or hit a "too complex" limit. Back-references inside a search pattern (`\(\w\+\) \1`) are refused with a clear message; `\1` in `:s` replacements still works. `strop compat` and the help list the few patterns strop reads differently from Neovim: an empty first alternative wins, a repeat stops at an empty pass, and word boundaries and case folding follow Unicode.

### Performance

- **Drawing:** screens draw about twice as fast. Text is painted straight into the terminal grid, and an unchanged file, prose, blame or split view allocates no memory for its panes. With the finder, project search or a symbol list open, the panes hidden behind it are no longer drawn.
- **Typing in a git repository:** the change markers refresh on one background worker that keeps git's index and base texts between edits, instead of starting a new thread and re-reading the index on every keystroke: about 1 ms instead of over 100 ms in a 100,000-file repository.
- **Git status:** `<space>gg` opens about three times faster on large repositories. Lines are counted only for the files that changed, so the tree is scanned once.
- **File finder:** ranking runs across several threads, so each key in a 100,000-file tree settles about three times faster, in exactly the same order as before.
- **Commit log:** a long history no longer slows every redraw of the log.
- **Search after paste:** pressing Enter after pasting a search into a very large file is about three times faster.

### Fixed

- **Flag emoji** always show as one character, even where a very large file's text is split internally between two chunks.

### Proofs

- Scrolling, the picker's list window and clipping wide characters at the screen edge now go through proved viewport geometry. The finder's parallel ranking merges through a proved rule: ranking in chunks gives exactly the single-pass order.
- The tab line's fit is proved: the current tab page always shows with its name, and the row never runs past the screen.
- Symbol scopes (the breadcrumb and `<space>s`) keep their extents through edits by a proved rule, and the git gutter's sign rows are clamped by a proved function.

### Compatibility

- Full session replay uses editor semantics version 15. Replay a 0.78 recording with 0.78, or record it again.

## 0.78.0 — 2026-11-28

### Performance

- **Typing:** the Linux binary now uses mimalloc as its memory allocator. A key shows in about 1 ms instead of 2–3 ms, the file finder lists the Linux kernel tree about three times faster, and most built-in speed tests run 1.25× faster or more. It uses 13–50 MB more memory.
- **Search:** a lower-case `/` search no longer drops to the slow engine. The last line of a 500 MB file is found in about a tenth of a second instead of nearly a minute, and `*`, `#`, `\<word\>` and case-folded searches take the same fast path.
- **New lines:** `o`, `O` and `Enter` respond at once in large files. The indent now comes from the syntax tree the editor already keeps, instead of a second parse: under 1 ms in a 10 MB file, where a 4.5 MB file used to take 3.5 s. After quick edits, highlighting catches up on the next frame instead of waiting for another key.
- **Very large files:** files over 12 MiB are no longer parsed. They show without colours and indent from the previous line, and strop says so once.
- **Large files:** opening a file no longer holds a second copy of it in memory. A 500 MB log peaks at about half the memory it did, and opens faster.

### Fixed

- **Remote links from a selection:** in Visual mode, `<space>gy` and `<space>go` copy or open a link to the selected lines (`#L10-L20`) instead of refusing. `<space>gh` opens the selected lines' history in Normal mode, so `Enter` and `q` work there. The Visual which-key card lists these commands, and a leader key Visual does not bind says so.
- **Remote links name the right lines:** a link names the committed line, even with unsaved or uncommitted edits above it. A selection that includes uncommitted lines is refused with the reason, and a request made before the file's diff is ready waits for it. A file that is not in the last commit (untracked, or renamed in the worktree) is refused instead of producing a link that 404s.
- **Line history:** `<space>gh` on a selection looks up the committed lines it covers, and refuses lines that are not in the last commit.
- **Staged changes:** the staged gutter mark and `<space>gu` follow a staged change that sits below unstaged insertions.
- **Discarding a deletion:** `<space>gX` on deleted lines puts the cursor on the first restored line.
- **Search counts:** search counts and `:s///g` no longer count overlapping matches of a case-sensitive pattern separately: `aa` in `aaaa` is two matches, as in Vim.

### Proofs

- The line arithmetic behind the git gutter, remote links and line history (a change's regions, a selection's lines, and mapping a line across a diff) now lives in the proved kernel, with machine-checked theorems about the shipped code. The proof audit also states which kernel functions are proved never to fail.

### Compatibility

- Full session replay uses editor semantics version 14. Replay a 0.77 recording with 0.77, or record it again.

## 0.77.0 — 2026-11-23

### Fixed

- **Scrolling:** each frame reaches the terminal as one update with the cursor hidden until it is placed, so nothing flickers at the end of a line while you scroll.
- **Git gutter:** deleting the last lines of a file, or all of its text, marks the last remaining line; `<space>gs`, `<space>gu` and `<space>gX` work from that line, and an emptied file stages as an empty file, not a deletion. `]c` and `[c` never move past the last line. A replaced line shows the change colour, and a line added next to a replacement shows the add colour.
- **Updates:** `strop update` and `install.sh` stop if the release catalog is not a strop catalog in a format they understand, instead of guessing at it. The message links to the [releases page](https://github.com/stropdev/strop/releases) so you can install by hand.
- **Release verification:** the public catalog matches a local build only when both name product `strop` with the expected schema and agree on everything except publication time. A different product, schema, size, URL or an extra field fails the check.
- **Tab pages:** closing another tab page, `:tabonly` and `:tabmove` no longer abandon a file that is still loading on the current page.
- **Language servers:** a server that declares implementation, declaration or type definition as `false` is no longer asked for them; `gI`, `gD` and `gy` say the server does not support them, as they do when it declares nothing.
- **Repeating Visual commands:** `.` after a Visual command repeats it on the same amount of text from the cursor, as Vim does: the same number of lines, and the same width, or the same end column on a later line. Visual `r`, `Ctrl-A` and `Ctrl-X` now repeat; a selection over several lines no longer comes up one character short; a named register is kept; a count on `.` is ignored. After a Visual put, `.` deletes that amount of text and puts nothing, as in Vim, instead of repeating the change before it.
- **Repeating puts:** `.` after `p`, `P`, `gp`, `gP`, `]p` or `[p` puts from the same register with the same count, instead of the unnamed register once. A count on `.` replaces the count, and `"1p..` puts registers 1, 2 and 3 in turn, as in Vim.

### Compatibility

- Full session replay uses editor semantics version 13. Replay a 0.76 recording with 0.76, or record it again.

## 0.76.0 — 2026-11-21

### Added

- **Mixed workspaces:** optionally declare child project directories and language hints in `.strop/workspace.toml`. Unlisted projects and loose files stay searchable; executable settings still belong in `.strop/languages.toml` and require the existing trust decision.

### Performance

- On the [mixed-project fixture](https://github.com/stropdev/strop/issues/262), warm p95 time to the first selectable row fell from 59.28 to 22.64 ms for rare search and from 30.59 to 8.31 ms for document symbols. Cold workspace symbols with a ready server took 125.00 ms instead of 95.32 ms. Workspace discovery runs on demand.

### Fixed

- **Symbol jumps:** selecting a document or workspace symbol lands on its token even when non-ASCII text comes before it. Each language server's rows retain its negotiated column encoding; syntax outlines keep byte columns.
- **Workspace symbols:** warming a project starts root and configuration discovery in the marker's directory, not its parent. A project-specific command still requires trust for that project.
- **Search results:** a cached path can prioritize a fresh check, but cannot hide new files or override an unsaved buffer. Truncated results stay openable individually and cannot authorize collection or replacement review.

### Compatibility

- Full session replay uses editor semantics version 12. Replay a 0.75 recording with 0.75, or record it again.

## 0.75.0 — 2026-11-21

### Added

- **Lean 4:** open a `.lean` file to highlight declarations, proof syntax, strings and nested comments. The grammar ships in the binary; no Lean installation or language server is needed.

### Fixed

- **Visual shifts:** with a four-space shift width, `Vj2>` indents the two selected lines by eight spaces. Undo reverses the shift in one step, and `.` repeats its depth, not just its selection height.
- **Git:** staging a hunk through a directory symlink uses the same tracked path as staging through the canonical directory. On an uncommitted line, `Enter` in the blame card stays in the source instead of opening history at HEAD.
- **Collections:** changing context keeps marks and carets on surviving source text. Rebuilding a collection preserves the visible source line in a parked tab, not just the old row number.
- **Batch writes:** a review and a collection saving the same file each report their own result. A successful write of an older revision counts as written; edits made in the meantime stay dirty.
- **Installer:** if `bin/strop` is a directory, installation fails without changing its contents or writing a success receipt.
- **Release packaging:** two source commits with the same version no longer share an output archive. Publication checks the draft's bytes against those qualified for the tagged commit.

### Compatibility

- Full session replay uses editor semantics version 11. Replay a 0.74 recording with 0.74, or record it again with 0.75.

## 0.74.0 — 2026-11-21

### Fixed

- **Counted replace:** `5rx` on `abc` leaves the line untouched, as in Vim. A count that fits still replaces exactly that many characters.
- **Git blame:** `Space g B` asks you to save a modified buffer instead of showing the disk line's commit beside different text. Pressing `Enter` on a shifted line cannot open a card for the wrong commit either.
- **Command line:** a command such as `strop compat` refuses an extra file instead of silently discarding it. Use `strop -- compat` to edit a file named `compat`. `--log=PATH` preserves native filename bytes just like `--log-file PATH`.
- **Pickers:** choosing the current buffer in `Space b` keeps the caret, scroll position and jump history. The results scrollbar reaches the bottom when the last result is selected.
- **Documentation:** the 0.71.0 trace-format note now gives the complete `EnumMember` name.

### Compatibility

- Full session replay uses editor semantics version 10. Use 0.73 to replay a 0.73 recording, or record it again with 0.74.

## 0.73.0 — 2026-11-20

### Fixed

- **Quitting:** a filesystem notification already in the queue when the last pane closes can no longer crash the editor. Accepted writes still finish, and the recording can be replayed offline.
- **Read-only startup:** `strop -R headless SCRIPT FILE` honours `-R` just like the interactive editor. Opening an SSH file at a line keeps both the requested line and read-only mode.
- **Git filenames:** staging or unstaging a hunk uses the original pathname bytes, including literal backslashes and non-UTF-8 names. Status shows one row per entry even when its name contains a newline or tab; opening or staging that row acts on the original file.
- **File lifecycle:** after `:e!`, a later external change warns again instead of silently leaving a dirty buffer out of date. Closing all file buffers and quitting on scratch no longer restores those files on the next launch; their recent-file history is kept.
- **Search and Replace:** Boolean searches respect smart case for each match, not just each line. The replacement review counts the edits it actually proposes. Reopening Search restores the selected hit and scroll position even when workers returned files out of order.
- **Vim motions and operators:** Visual Block `$` keeps extending to each row's end after `j` or `k`; counted `|` uses screen columns rather than bytes. Word motions respect combining marks, and a counted `iw` or `aw` change with too few words left at EOF no longer changes text or registers.

### Compatibility

- Full session replay uses editor semantics version 9. Replay a 0.72 recording with 0.72, or record it again with 0.73.

## 0.72.0 — 2026-11-18

### Added

- **Tab pages, as in Vim** (plans/0113): a second layout of panes over the same buffers. `:tab split` shows the pane you are in on its own and `:q` brings the split back; `Ctrl-W T` moves a pane to a new tab page; `:tabnew [file]` opens one. `gt`, `gT`, `3gt`, `3gT` and `g Tab` move between them; `:tabnext`, `:tabprevious`, `:tabfirst`, `:tablast`, `:tabclose [N]`, `:tabonly` and `:tabmove [N|+N|-N|$]` do the rest. Buffers, registers and marks are shared; each tab page keeps its panes, each pane its cursor and jump list.
- **The tab line**: with two or more tab pages the top row lists them — the number, the file name of its current pane, `+2` for more panes, `●` for unsaved changes — with the current one on the text background. With one tab page nothing on screen changes.

### Changed

- **The help page is rebuilt** (plans/0112): keys are coloured by what they are (plain keys, `space` and other named keys, `ctrl-` chords, placeholders), a top line lists nine sections and `]]` / `[[` or `Enter` on a name jumps to one, descriptions wrap instead of running off an 80-column screen. The status line names the section the cursor is in, `:help` completion lists the sections first, and help has no line numbers.
- **`:q`, `:close` and `Ctrl-W c` on a tab page's only pane close the tab page**, not the buffer; with one tab page they work as before.
- **Recorded traces from 0.71 are refused** (the editor's semantics version is 8: the seed carries tab pages).

### Fixed

- The Windows rows of the help whose descriptions were off screen at 80 columns.

## 0.71.0 — 2026-11-17

### Added

- **The command line lives on the bottom row, as in Vim** (plans/0110). A menu opens as you type: the top row is always the command Enter runs, then names that start with what you typed, then close matches, each with its short form and what it does. `Tab`/`Shift-Tab` cycle; arguments complete by what the command takes — files, folders, buffers, themes, help topics. The right end of the row shows the command's usage, the lines a range names (`4–6 · 3 lines`), the changes a `:s` will make, or the error.
- **Command-line history**: `Up`/`Down` recall earlier lines that start with what you typed, 200 each for `:` and `/`, kept per project. `q:`, `q/` and `Ctrl-F` open the history as a buffer you can edit with every key; `Enter` runs the line.
- **Vim's command-line keys**: `Ctrl-W`, `Ctrl-U`, `Ctrl-B`, `Ctrl-E`, `Ctrl-R {register}`, `Ctrl-P`/`Ctrl-N`, `Home`, `End`, `Del`; `Home`, `End` and `Del` also work in Insert mode and in list fields.
- **`:s` previews in place**: the changed lines read as they will after `Enter`, and the row counts the changes, including those off screen.
- **`Ctrl-C` stops a long `:g` or ranged `:normal`** between lines.

### Changed

- **A filter a list cannot apply is an error, not silence.** A misspelt filter, an unknown value or one the list does not take (`kind:` in Files) marks the word with `^^^`, says what is wrong on the row under the field with the nearest correct spelling, and leaves the list as it was until it is fixed.
- **`type:` is gone**; write `kind:`. `type:function` now says `did you mean kind:?`.
- **Buffers, diagnostics and locations take the path filters** (`path:`, `language:`, `glob:`, `fpath:`, `case:`, `text:`, `regex:`), and so does the jump list as before. `docs/search.md` has a table of exactly what each list takes, and `Space ?` lists every filter with the lists that take it.
- **Every list that takes filters says so**: the row under an empty field shows its everyday filters, the footer shows `ctrl-space filters`, and Ctrl-Space offers only the filters that list takes. Actions, themes, branches and SSH destinations take none: there a colon is just a colon.
- **`repo:` is Search's alone**; Files and workspace symbols never applied it.
- **Filtering a kept list happens off the input thread**, in the pass that ranks it, over facts each row carries from when the list was built: a keystroke allocates nothing per row.
- **Recorded traces store a symbol's kind by name in strop's kind table** (`Variant`, not the protocol's `EnumMember`).
- **`Esc` closes the command line at once**, as in Vim; Normal-mode editing of the line is the command-line window.
- **Errors look like errors**: a failed command or a search with no match shows `✗` in the error colour.
- **`?` lists every command** with its usage, written from the same table that runs it.
- **Highlighting**: a line longer than 3000 bytes is coloured up to there (Vim's `synmaxcol`); a typed `#!` line takes effect when you write the file; Markdown with forty code blocks opens in tens of milliseconds instead of a second or two.
- **New files get the usual permissions** (your umask), not owner-only.
- **git never runs a repository's own programs for reading**: blame, log, diff and show run without its fsmonitor, textconv, external diff, pager or hooks. Commit keeps your hooks.
- **A line break is a newline**, as in Vim: a lone carriage return, form feed or Unicode line separator is text.
- **Commands are words**: `strop headless`, `strop replay`, `strop remote`, `strop bench`. The `--headless`, `--script`, `--replay`, `--remote` and `--bench` flags are gone.
- **Session, trace and trust files in old formats are refused** rather than read.
- **The release binary is built with whole-program optimisation** (fat LTO, one codegen unit).

### Fixed

- **`kind:` filters `Space s` and `Space S`** (plans/0109). It used to keep every row: only nine exact words were values and anything else was ignored without a word, a language server's fields, variants and type parameters passed every `kind:` filter, and a `kind:` turned the words beside it into an exact phrase. Now `kind:` takes the full word, the chip the list shows (`fn`, `meth`, `iface`, `const`, …) and common language words (`trait`, `func`, `def`, …), in any case, or the start of one; all 26 kinds a language server reports have one; and `kind:fn pcfg` finds `parse_config`.
- **Files obeys `AND`/`OR`/`NOT`**: `NOT path:src` and `path:a OR path:b` used to list every file.
- **Search with only filters asks for text** instead of listing every line, several times.
- **`-repo:` excludes the project**; it used to keep only that project.
- **`glob:` matches the same paths everywhere**; the symbol lists and Search's line filter used their own glob matching.
- **`yyp` on a last line with no newline crashed** when the line began with a non-ASCII letter, and put the cursor one column off otherwise.
- **`Ctrl-W` or `Ctrl-U` in Insert mode after an arrow key crashed** next to a non-ASCII letter. An arrow key now starts a new insert, as in Vim.
- **`v$d` in a CRLF file deleted only the carriage return**; `ck`, `cip` and others missed a last line without a newline; `j`/`k` over wide characters kept the wrong column; an inclusive motion left a combining mark behind.
- **`@a` while recording into `a` never returned.**
- **Opening a FIFO, a device or a non-UTF-8 file from the command line** hung or quit; it now opens the editor with the same message `:e` gives.
- **`SIGTERM` and `SIGHUP` left the terminal raw** and skipped the session save.
- **`:g` took seconds on a few thousand lines**; it is now linear.
- **A failed highlight was retried every frame**, eight nested code blocks lost all colour, and a closing tag lost its colour once its opening tag scrolled away (Markdown, PHP).
- **Marks in a multi-cursor edit, and an excerpt in a collection**, could move to the wrong place; a refused multi-cursor insert moved the cursors anyway.

### Proved

- **Edits move spans, highlights and cursors through one proved function.** The kernel's edit map now also maps spans, the multi-cursor filter that drops overlapping edits, and the way highlights carry through an edit and merge with a fresh result; Lean proofs cover each. Every proved claim now has a mutant that breaks it, and a kernel function without a claim fails the build.
- **The two TLA+ models are gone** after fifteen releases without a catch; a Loom test checks the worker's cancel and finish happen exactly once, and an exhaustive test covers the list generation guard.
- **A random-key test runs in every build** over multibyte, CRLF and unterminated files: no crash, the cursor always on a character, undo returns the original text.

## 0.70.0 — 2026-11-16

### Added

- **The modeline shows the class and method the cursor is in** (plans/0107): `impl Modeline › fit`, after the file name, read from the same list as `Space s`. It keeps its place while you move and follows your typing until the list is rebuilt; nothing is shown in a file with no symbols.
- **`Space s` works without a language server in Go, Java, JavaScript, TypeScript, C#, PHP and Ruby files**, from the syntax tree; Rust's list now includes `impl` blocks, so a method has its type above it, and `kind:impl` finds lines inside one.

### Changed

- **The file finder keeps folders in one column** (plans/0106): it no longer shifts while you scroll, and a long file name no longer pushes its folder out of line; a name too long for the column is shown whole, on its own.
- **`hone` is the default theme again**: graphite with the amber accent. `kiln` stays available with `:theme kiln` or `theme = "kiln"`.

## 0.69.0 — 2026-11-15

### Changed

- **Two cells between line numbers and text** (plans/0105), in files, collections and diffs, so the code no longer reads as part of the number. The picker preview drops its `│` and uses the same gutter as the buffer, so a preview row looks like the row you land on.
- **Kiln is darker and higher in contrast**: deeper charcoal backgrounds and brighter text, with the same accent and syntax colours.

## 0.68.0 — 2026-11-14

### Changed

- **A new default theme, `kiln`**: warm charcoal with a terracotta accent and cream text, after the Claude Code terminal look. It meets the same contrast minimums as every other palette. `hone` stays available with `:theme hone` or `theme = "hone"`.

## 0.67.0 — 2026-11-13

### Changed

- **Splits nest, as in Vim** (plans/0104). `:sp` then `:vs` divides the pane you are in and leaves the others where they were; before, the last split turned every pane the same way. The new pane opens next to the one you split, below or to the right, and panes are numbered in reading order.
- **Closing a pane gives its space to its neighbour**, and the focus goes there, as in Vim.
- **`Ctrl-W h/j/k/l` and `Space w h/j/k/l` go to the pane on that side**, at the cursor's line or column, and stop at the edge instead of wrapping around.
- **Dividing lines join the title lines** where they meet: `┬ ├ ┤ ┼ ┴`.
- **How a split's space is shared is proved.** The arithmetic lives in the kernel and Lean proofs show the panes never overlap or run into the status line, fill their space exactly when there is room, each get at least a line, and are shared fairly by the number of panes across.

### Fixed

- **A broken link in the git guide** to the lock files section.

## 0.66.0 — 2026-11-13

### Changed

- **Each file in a collection starts at a thick line** (plans/0103). Search results, collected hits and the quickfix list are one buffer of many files; where one file's lines end and the next file's begin is now drawn with a heavy rule (`━━━━ src/b.rs ━━━━ 2 hits`), bright in every file, not only the one the cursor is in. Status sections, the diff's file headings and the picker keep the thin rule.
- **Split panes lose their corners.** A pane title is a thin rule (`─ 1 src/main.rs ● ───`), brighter on the focused pane. Side by side, one vertical line runs the full height and meets the titles in a `┬`.
- **Stacked panes get a row back.** The closing line under the upper pane is gone; the lower pane's title line is the boundary.

### Fixed

- **Quitting right after starting no longer crashes.** If `:q` came before strop finished reading an earlier session's unsaved drafts, the editor panicked on its way out. The drafts are kept for next time.

## 0.65.0 — 2026-11-13

### Changed

- **A folder is a buffer of names** (plans/0102). `strop .`, `:e DIR` and `Space e` open a folder whose lines are its entries, one name per line, folders first and ending in `/`. Line 5 is the fifth entry: `5G`, counts and `dd` mean what they say. There is no heading row and no `../` row any more.
- **Change files by editing the names.** `cw` renames, `o name` creates (`name/` makes a folder, `a/b.txt` creates `a/` too), `dd` deletes, `yyp` then a new name copies. Each changed row says what writing will do: `was main.rs`, `new`, `copy of lib.rs`. `:w` lists the changes, relative to the folder (`rename  main.rs → main.rx`); `y` makes them and `q` goes back with your edits kept. `u` undoes an edit, `:e!` drops them all.
- **After the changes are made the folder comes back by itself**, listed again, with the cursor still on its entry, and the message says `3 changes applied`. Only when one fails does the list stay, saying `done` or `failed: …` beside each change.
- **Size and age beside each name** (`8.5K   1d`), in one column measured per folder so it does not move as you scroll. Folder sizes and permissions are gone.
- **The folder's path reads like a file's**: relative to the project (`crates/strop-engine/`) in the status line and pane title, with `27 items`, `3 of 9 · filter rs` or `· dotfiles hidden` where the indent setting would be.
- **`Space a` in a folder** offers three things: search in it, a terminal in it, copy its path.
- **`?` has a Folder section** listing `Enter`, `-`, `g.`, the edits, `:w`, `:e!` and `:filter`.

### Added

- **`g.` hides or shows dotfiles**, remembered per folder.
- **An empty folder says so** (`empty folder  ·  o adds a name, :w creates it`), and so does a filter that matches nothing.

### Removed

- **`:fs` and every one of its verbs, and `:browse`.** Open a folder with `:e DIR` (or `:e ssh://host/dir/`) and edit its names instead. Marks, receipts, `:fs operations`, `:fs verify` and `:fs undo` are gone; an unconfirmed change is checked on disk by itself. `Backspace` no longer goes up (`-` does), and `q` in a folder records a macro as in any buffer.
- **The copy and delete choices.** A copy copies the file on disk and asks you to write it first if it has unsaved changes; a delete goes to the Trash, and on an SSH host is permanent and says `delete`.

### Fixed

- **Lock files no longer pile up beside your files.** Every file operation left a `.strop-lock-…` file behind, and the folder view listed them. They are now removed when the operation finishes, and never listed.
- **`Ctrl-W v`, `Ctrl-W s`, `Ctrl-W o` and `Ctrl-W =` work in read-only views**; they answered "readonly buffer".
- **Pressing `Enter` on a just-renamed row** opens the file under its new name, even while the folder is still being listed again.
- **`o` in a folder opens a line at once**; it no longer waits on the code indenter.

## 0.64.0 — 2026-11-13

### Changed

- **The log and a file's history are fast on huge repositories** (plans/0101). The first `Space g l` or `Space g h` that takes more than a tenth of a second has strop write a commit-graph for that repository in the background; after that the log opens in about 10 ms on 150,000 commits instead of half a second, and a file's history shows its first rows at once and the rest as git finds them. The file lives in strop's state directory (`~/.local/state/strop/graphs/`); your repository is not touched.
- **Closing a collection closes the files it opened that you never looked at** (plans/0101). Files you opened from it, edited through it, or had open before stay; a file with unsaved changes is never closed, and the message says how many stayed for that reason. `:q` on a collection now returns the cursor to where you pressed `Ctrl-O`.
- **One look for the collection and the git buffers** (plans/0100). A file, a status section or a commit now starts with a rule across the pane that names it, with its count or `+N -M` at the right edge. One empty row separates two of them. A jump inside one — the lines a collection leaves out, a diff's `@@` row — is a band, with `⋮` where the line numbers jump. The cards with corners and no sides are gone.
- **The collection's rows hold words only.** A file's row holds its path and a gap's row `12 lines not shown`; the rule, the hit count and the marks are drawn. `yy` on a file's row yanks its path, and a yank across a collection carries no box-drawing characters. A modified file is marked `●` and a read-only one `[RO]`, as in the status line, instead of `· modified` and `· read-only`. The cursor line is painted in a collection as in a file.
- **Status, log, file history and a commit's files have no line numbers**: their rows are entries, not lines. The cursor row is marked with `▌` and a band, as in a directory listing. Section rows hold `Staged` and the count is drawn beside the rule.
- **An expanded diff in the status buffer reads like the diff view**: the changed text on a quiet tint, the changed part of a line emphasised, and a `│` down the rows that belong to the file. `M` is drawn in the change colour, no longer the same grey as `?`.
- **The log is in columns** (plans/0100): the graph, the sha, the branch and tag names in parentheses, the subject, and at the right edge the author and a short age (`2d`, `5m`, `6mo`). The shas and subjects line up however wide the graph; under 60 columns the author leaves, and a subject that does not fit ends in `…`. The log has one accent: the sha is grey, the graph lanes keep their colours, and only the branch you are on is in the accent colour. A row's text is `graph sha  (refs) subject`, so `yy` yanks the sha and subject; the author and age are drawn, not text.
- **A file's history is named for the file**: `git log · src/lib.rs`.
- **`enter` on a commit shows the commit** (plans/0100): a rule naming it with its author and age, the subject in bold and the rest of the message, then the files under a rule that counts them and their lines. Each file has git's status letter, `R old → new` for a rename, and `+N -M` — or `binary` — beside its name at any width. The view opens on the first file, and `yy` on a file yanks its letter and path.
- **The status buffer shows each file's `+N -M`** (or `binary`) at the right edge of its row.
- **The diff and hunk views start with the file's rule** and `+N -M`; a binary file says `binary`, and any other file with no line changes (a mode change, a pure rename) says `no line changes`, instead of `+0 -0`. The hunk preview (`Space g p`) is named for its file instead of "hunk", and has the file's syntax colours.
- **The commit message shows its two common mistakes**: past column 72 the subject turns the warning colour, and so does a second line that is not empty. The subject is bold, and `#` lines are italic like every other comment.
- **Search's file headings and the collection's are drawn by the same code.** In a narrow search list a long directory is now cut from the left before the rule beside the name goes.

### Fixed

- **A huge symbol list no longer restarts the language server** (plans/0101). A reply too large to read now fails only the request that asked for it, and the server keeps running; before, `Space s` on a file with more than about 6,000 symbols dropped the connection and restarted the server. Lists of up to 20,000 symbols are read and kept, and very long files get their symbols fetched ahead of the key like any other.

## 0.63.0 — 2026-11-12

### Changed

- **Collecting search hits is one smooth step** (plans/0097). `Ctrl-O` in search results, references or diagnostics now puts the cursor on the hit you had selected, not on the first row. Pressed while the search is still running, it waits and then collects instead of asking you to press it again.
- **`]q` / `[q` step the hits inside the collection**, from wherever the cursor is, so you can walk every hit and edit as you go. In any other buffer they still go to the next or previous hit in its file, counted from the hit you were last at. `:copen` returns to the collection on that hit.
- **`Enter` in a collection opens the file at the cursor**; `Ctrl-O` comes back.
- **A collection says what it holds**: the first row and the buffer name carry the search (`search open_picker — 12 hits in 4 files`, `collection: search open_picker`), and each file's card shows its number of hits. Collecting the same search again brings its collection up to date instead of adding another buffer.
- **Plain words in the collection's messages**: "hit" throughout, counts written out (`1 hit in 1 file`), and `hit 2 of 4: src/a.rs:11` when stepping.
- **The status line holds still** (plans/0098). The keys you are typing (`d`, `d2`, `"a3d`, `space g`) now sit in a slot of their own and grow to the right, instead of sliding left one cell per key. The line number, column and percentage are fixed-width, so moving from line 9 to 10 no longer shifts everything beside them; the percentage now comes before `line:col`.
- **A narrow status line shortens before it drops.** A long branch name is cut to `feature/…` before it disappears, and pressing a key takes only the cells that key needs. Before, pressing `Space` on a full row could drop the whole branch and jump the file name across the screen.
- **Every mode label has room.** The mode chip is two cells wider, so `PENDING`, `COMMAND` and `TERMINAL` no longer touch its edge. Groups on the row are always two cells apart, and the row no longer runs into the right edge of the screen.
- **The key card no longer sits on the status line**: one empty row parts them. Its `+N more` line starts under the keys.
- **Inside the `:` card everything lines up**: what you type, the completion names, the substitution summary and the changed lines start in one column, with `-` and `+` under the `:`. A summary too long for the card ends in `…`.
- **The status line no longer repeats the `:s` summary** that the card already shows; the branch and diagnostics keep their place while you type a substitution.
- **`Space s` opens at once** (plans/0099): the current file's symbols are fetched when you open it and after each finished edit, and kept until the text changes. A second press asks nobody, and the list opens in the same moment as the key. Rows from before an edit are never shown: if the new list is not ready the picker waits for it rather than showing old line numbers.
- **Symbols without a language server**: in Rust, Python, C, C++ and Lua files that no server serves — none installed, or still starting — `Space s` lists the declarations from the syntax tree, and says so. It used to answer only "no language server".

### Added

- **`REC @a` in the status line while a macro records**, from `qa` until `q`.

### Removed

- **`g<Space>`, `]e` / `[e` and `:collection`**. `Enter` opens the file, `]q` / `[q` step the hits, and `+` / `-` change the context.

### Fixed

- **The leader prefix reads `space g`**, not `spaceg`.
- **Staging always says so.** A stage, unstage or discard in the status buffer sometimes finished without its `staged a.txt` line, when the status refreshed while git was still writing.
- **`cc` always opens the commit message.** When the status buffer refreshed while the message file was opening, the commit message sometimes never appeared.

## 0.62.0 — 2026-11-11

### Changed

- **Git keys mean one thing everywhere**: `Space g u` now unstages the hunk under the cursor (as `u` does in the status buffer) and `Space g X` discards it. `Space g S` is gone. The blame gutter moved from `Space g b` to `Space g B`.
- **Git buffers are titled alike**: `git status`, `git log`, `git files`, `git diff`, `git hunk`.

- **A language server that is not installed says so**: `lsp: rust-analyzer not found on PATH — rustup component add rust-analyzer` instead of "refused". A server that fails to start says it did not start; a project that needs `:trust` says that.
- **The docs and the in-editor help are rewritten in plain words** and checked against the editor: about a hundred corrections, among them five `:help` rows that described old behaviour. `docs/terminal-and-scripting.md` is now `docs/terminal.md` and `docs/scripting.md`.
- **The README demo shows the everyday loop** — find a file, edit, search the project, replace across files, stage and commit — in the default palette.

### Added

- **`Space g g` shows what changed** (plans/0096): staged, unstaged and untracked files (and conflicts) in one buffer. `s` stages, `u` unstages and `-` toggles the file under the cursor — or the hunk, or the whole section from its heading. `=` shows a file's diff under its row, `]c` / `[c` move between hunks, `enter` opens the file at that line, and `X` discards after `y` confirms. The list keeps itself current: after each change, when files change on disk, and when you come back to the window.
- **`Space g c` commits** — `cc` from the status buffer, `ca` to amend. The message is written in a buffer that lists what the commit will hold; `:wq` commits and `:q!` aborts. The commit is made by `git` itself, so hooks, signing and your git configuration apply, and a hook's refusal is shown as it wrote it.
- **`Space g b` switches branch**: local and remote branches in the picker, the current one marked. `enter` switches; the last row creates a branch from the name you typed. If git refuses because your changes would be overwritten, you see its message and nothing changes. Open files follow the new branch.
- **Not yet on SSH projects**: status, commit and the branch picker say they need a local repository there. Signs, log, blame and diffs work as before.

### Fixed

- **A mistake in `config.toml` costs only that setting**: an unknown theme name, an unknown key or a value strop cannot use is skipped and named in the warning, and every other setting in the file applies. It used to throw away the whole file.
- **The finder and project search no longer list the editor's own lock files** (`.strop-lock-…`) that sit beside open files while hidden files are shown.

## 0.61.0 — 2026-11-11

### Changed

- **Search hits are editable in place.** `Ctrl-O` in search results, references or diagnostics opens a collection; edit inside any excerpt with any command and the change is in the file's buffer in the same keystroke. `:w` writes every changed file it shows, `u` undoes what you changed through it (in the files too). Card borders and the "lines omitted" rows are not text and refuse edits. (plans/0094)
- **Quickfix commands.** The newest collection is the quickfix list: `:copen` shows it, `]q` / `[q` (`:cnext` / `:cprev`, `:cc N`) visit its hits, `:cdo {cmd}` runs an ex command at every hit and `:cfdo {cmd}` once per file — `:cdo s/old/new/` or `:cdo norm A;`, then `:cfdo w`. `:%s/old/new/g` inside a collection substitutes in the excerpts only.
- **Replace across files is two steps.** `Space R`, type, `Enter` shows the diff; `Enter` again changes every file and writes it. `u` in that review puts the buffers and the files back and names any file it could not revert; `q` cancels.
- **Captures in replace.** When the term is a regular expression with groups (`regex:`, or `Alt-R`), `$1`, `${name}` and `\1` in With expand per hit, in the live `-`/`+` rows and in the result alike.
- **Rename.** `grn` prompts with the current name. A rename in one buffer applies at once; one across several files opens the same review as replace. References move from `gr` to `grr`, and `gra` (actions) and `gri` (implementation) join them: the four language-server keys of Neovim 0.11.
- **`Space a` on a file lists code actions only.** The filesystem verbs are in the Directory buffer's `Space a` and under `:fs`.
- **Filesystem reviews are applied with `Enter` or `:fs apply`** and cancelled with `q` or `:fs cancel`.

### Removed

- **`:apply-change`, `:save-change`, `:undo-change` and `:cancel-change`**, the change receipt and the save receipt. The review buffer itself says what was changed and written.
- **Read-only collections.** There is one kind, and it is editable.

### Fixed

- **The `:s` preview shows the change.** A long line is cut to a window on the changed text, the same window for the removed and the added row; the card no longer covers the statusline.
- **`:` in a very short terminal no longer panics**; with no room for the card, the command line takes the top row.
- **Undoing a replace restores the files**, not only the buffers.
- **`cc` no longer leaves a second cursor** on the line, which later edited two places at once.

## 0.60.0 — 2026-11-11

### Changed

- **The file finder puts the file you meant first.** A match in the file name now beats a match in a directory name, typing a whole name lists the files with exactly that name (shortest path first), and space-separated words must all match — `core.c sched` finds `kernel/sched/core.c`.
- **The finder remembers what you use.** With nothing typed, `Space f` starts with your other open files, then the files you open most in this project; `Space f` `Enter` goes back to the file you were just in. When you type, a file you use often wins among equally good matches. This is remembered per project between runs.
- **`Space b` starts on the previous buffer**, so `Space b` `Enter` switches back instead of staying put.
- **Project search is about five times faster** on large trees: it now uses several cores. On the Linux kernel sources a search finishes in about a quarter of a second instead of 1.2–1.3 seconds — the same as `rg` on the same number of threads. Results are still listed in the same order every time.
- **Searching is smart-case everywhere** — the finder, project search and `/` in a buffer. An all-lowercase search matches either case; one capital letter makes case count. `case:ignore` and `case:sensitive` (or `\c` and `\C` in a buffer search) decide outright.
- **References and other location lists are readable**: each row is `path:line` followed by the text on that line, with the path relative to your project, instead of a clipped absolute path.
- **`:e` completes the path you typed**: `:e src/ma<Tab>` becomes `:e src/main.rs`, not a long `file:///…` address.

### Added

- **Search toggles**: `Alt-C` match case, `Alt-W` whole word, `Alt-R` regular expression, in project search and replace. `Alt-H` shows or hides hidden files and `Alt-I` files your ignore rules skip, in the finder and in search. Whenever a toggle is on, a line under the search field says so in plain words; it disappears when everything is back to default.
- **`Ctrl-U` clears the search field** in every picker.

### Removed

- **`:search-options`**: `Alt-H` and `Alt-I` replace it.

### Fixed

- **Enter in the finder could open the wrong file** when you typed quickly in a large project: the selection drifted down the list as more files loaded. The selection now stays on the top result until you move it.

## 0.59.0 — 2026-11-11

### Fixed

- **Keys do what they do in Neovim** (plans/0095): the differential test suite grew from 95 key sequences to about 4,070 — every operator with every motion and text object, with and without a count, in Normal, in Visual and repeated with `.` — and strop now agrees with Neovim on all but 18 of them, each listed with its reason.
- **`dw` on the last word of a line** no longer joins the next line, **`d}`** no longer takes the blank line it stops on, and `d}` in the last paragraph deletes forward instead of backward. A motion that stops in column 1 leaves the line break alone, as in Vim.
- **Counts mean what they mean in Vim**: `3J` joins three lines (not four), `2D` deletes to the end of the next line, `3x` and `5~` are one command with one register write, `3.` repeats the last change with that count.
- **A motion that cannot move cancels its operator**: `dk` on the first line, `dj` on the last and `2dd` on the last line do nothing instead of deleting the line.
- **`w` `b` `e` `ge` stop on empty lines**, and `}` `{` treat only empty lines as paragraph breaks, as Vim does.
- **`j` and `k` keep their column** through shorter lines, `$` then `j` stays at the line's end, and `dd`, `>>` and `G` leave the cursor in its column instead of column 1.
- **`cw` on blanks** changes the blanks, not the next word. **`da"`** takes the blanks after the closing quote. **`di{`** on a block that spans lines takes its whole lines.
- **Dot-repeat of a command that failed** no longer repeats the one before it, and a repeated change that finds no target no longer types its text anyway.
- **A macro recorded with `q` in Insert mode** no longer stops at the first `q` typed as text.
- **`Ctrl-E`, `Ctrl-Y` and other Ctrl chords no longer act as their letter** in Normal mode (`Ctrl-Y` started a yank, `Ctrl-K` typed `k`). `Ctrl-E` / `Ctrl-Y` scroll one line; a chord with no meaning is ignored.
- **A range that runs past the last line** on the `:` line is refused instead of being silently clamped.
- **`u` after undoing lines added at the end of the file** leaves the cursor on the last line, not below it.
- **`:s` leaves the cursor on the last line it changed**, not the last line of the range.
- **Marks**: `'a` goes to the line's first non-blank and `` `a `` to the exact place (both went to the exact place); a mark on a deleted line is gone instead of pointing at the line that took its place.

### Changed

- **`Y` yanks to the end of the line** (`y$`), as in Neovim. It yanked the whole line.
- **The `:s` replacement is Vim's**: `&` and `\1`–`\9` insert the match and its groups, `~` the previous replacement, `\r` a line break, `\u` `\U` `\l` `\L` change case. It was literal text before. The live preview shows the expanded result.
- **`:` from Visual mode opens with `'<,'>`**, applies to the selected lines and ends Visual mode, as in Vim. It opened empty and acted on the cursor line.
- **After `:s`, its pattern is the search pattern** for `n` and the highlight.
- **`v` in Visual leaves it**; `V` or `Ctrl-V` switches the kind of selection and keeps it. They used to restart the selection.
- **Visual `I` and `A`** insert where Vim's do; on a block extended with `$`, `A` appends at the end of every line.
- **Fields write registers**: `yw`, `dw` and `"ayiw` in the Normal mode of a picker or prompt field fill the registers as they do in a document.
- **`=`, `gq`, `gw` and `zf` take their motion and say they are not supported**, so typing `gqip` no longer runs `ip` as commands.
- **`strop compat` and docs/vim-compat.md end with what is missing**: the keys Neovim binds that strop does not, and the ones it uses for something else.
- **The tagline is "Vim's keys. Nothing to configure."** on the welcome card, in `--help`, the installer and the package description.

### Added

- **Text objects**: `ip` `ap` (paragraph), `it` `at` (XML/HTML element), `ib` `iB`, `gn` (the next search match; `cgn` then `.`). A count takes more (`d2aw`, `2i(`), and in Visual an object extends the selection (`viwiw`, `vipip`, `vi(i(`).
- **Operators**: `gU` `gu` `g~` (case), `g?` (rot13), `gc` (toggle line comments, as in Neovim 0.10+) and `!` (filter lines through a shell command), with their doubled forms (`gUU`, `g??`, `gcc`, `!!`), and `v` / `V` between an operator and its motion (`dvj`, `dVw`).
- **Motions**: `-` `+`, `(` `)`, `[(` `[{` `])` `]}`, `g_`, `g0` `g^` `g$`, `gj` `gk`, `N%`; and under an operator `'a` `` `a `` (marks, including `'<` `'>` `''` `'.`), `H` `M` `L`, `;` `,` and `n` `N`.
- **Normal**: `R` (type over text; Backspace gives the old text back), `Ctrl-A` / `Ctrl-X` (add to a number: decimal, hex, binary), `gJ`, `gp` `gP`, `]p` `[p`, `&` `g&` (repeat the last `:s`), `@:` (repeat the last `:` line), `g*` `g#`, `` ` ` `` and `''` (back to where the last jump left from), `ZQ`.
- **Visual**: `p` and `P` (put over the selection — `p` leaves the replaced text in the unnamed register, `P` leaves the registers alone), `U` `u` `~`, `J` `gJ`, `r`, `I` `A` on any selection, `o`, `*` `#`, `D` `X` `Y` `C` `R`, `Ctrl-A` / `Ctrl-X`, `!`, and every operator on a block.
- **Insert**: `Ctrl-W` (delete the word back), `Ctrl-U` (delete what was typed on the line), `Ctrl-O` (one Normal command), `Ctrl-T` / `Ctrl-D` (indent, dedent), `Ctrl-H`.
- **Registers**: `"#` (the alternate file's name).
- **The `:` line takes Vim's ranges**: line numbers, `.`, `$`, `%`, marks, `/pattern/` and `?pattern?`, with `+N` / `-N` offsets, joined by `,` or `;`.
- **`:g/pattern/command`**, `:v` and `:g!` run a command on every matching (or non-matching) line, and **`:norm keys`** types Normal-mode keys on each line of a range; each is one undo step.
- **`:m`, `:t` / `:co`, `:d` and `:y` with a register and a count, `:pu`, `:j`, `:>` / `:<`, `:sort`** (`!`, `u`, `n`, `i`), and `:{range}!cmd` to filter lines through a shell command.
- **`:s` flags** `i`, `I`, `n`, `e`, `&` and `c`, which asks at each match (`y`, `n`, `a`, `l`, `q`); `:&`, `:&&` and `:~` repeat the last substitute.
- **Buffers**: `:b` by number or name, `:bn`, `:bp`, `:bd N`, and `:ls`, `:reg` and `:marks` as read-only listings.
- **`:wa`, `:wqa` / `:xa`, `:x`, `:up`**, `:enew`, `:new`, `:vnew`, `:close`, `:only`, `:k` / `:mark`, `:delm`, `:u`, `:red`.
- **`:cd DIR`** changes the project root (`:cd -` goes back). Files, Search, new terminals, buffer names, the session and the draft-recovery file follow it.
- **Vim's abbreviations work on the command line** (`:norm`, `:bn`, `:wqa`, `:noh`, …), and Tab completes from the same list.

## 0.58.0 — 2026-11-11

### Fixed

- **A yank pastes in every text input** (plans/0092 §1): `Ctrl-R {register}` now works in Search's Find and With fields as well as Files, the `:` and `/` lines and insert mode, and `p` / `P` / `"ap` work in the normal mode of every field. `Ctrl-R "` is the last yank or delete; Files and the other list pickers show it in their hint row.
- **Registers follow Vim's rules**: `"0` keeps the last yank through later deletes; deleting a line or more shifts `"1`–`"9` and a smaller delete fills `"-`; `"A` appends to `"a`; `"_` discards and reads empty (it used to be stored and pasted back); `".` `":` `"/` `"%` are the last insert, last `:` line, last search and file name, and refuse to be written before anything is deleted. The differential harness now diffs these registers against Neovim.
- **Visual mode takes a register**: `"ay`, `"ad`, `"_d` on a charwise, linewise, block or multi-occurrence selection. They used to do nothing.
- **A macro is register content**: `qa` fills `"a` (so `"ap` shows it), and `@a` runs whatever `"a` holds, including text you yanked there.
- **A yank reaches the system clipboard** (plans/0092 §1.4): `y` with no register also copies, so the terminal's own paste and other applications get it. Deletes, changes and named-register yanks never touch the clipboard; a yank over 1 MB stays in strop and says so (`"+y` sends it anyway).
- **`Ctrl-R +` reads the real system clipboard** in insert mode, prompts and pickers instead of whatever strop last copied, and a read that returns after its prompt or picker closed is dropped instead of landing in the document.
- **The project stays where you launched strop** (plans/0092 §2): following go-to-definition into the Rust standard library, a cargo registry crate or a system header no longer turns that directory into the scope of Files, Search and new terminals.
- **Library files keep their language server**: a file outside the project is served by the project's server for its language however it was opened — file finder, `:e`, jumplist, restored session — instead of only when reached by `gd`. No second server is started in the library's directory.
- **A crashed language server restarts**: up to three times per workspace, without switching buffers or repeating a request. The status line says `restarting (1/3)`, `LSP!` stays lit until the replacement is ready, and every file the old server had open, library files included, reopens on it.
- **`dd` on the last line** leaves the cursor on the new last line instead of the empty row below it.

- **`Ctrl-W` no longer drops its second key into Normal mode** (plans/0091 B7): `Ctrl-W v` used to start Visual, `Ctrl-W c` a change. An unbound key now reports `ctrl-w x is not bound` and does nothing.
- **The welcome card and README say only what the editor does** (plans/0091 B10): the card's last line names two real keys instead of "ci[ previews the cut", and is no longer clipped at 80 columns.

### Changed

- **Search toggles its With field with `Ctrl-T`**; `Ctrl-R` there is now the register key it is everywhere else. `Space R` still opens Search with With visible.
- **A one-line linewise yank (`yy`) pastes its line into a prompt or picker**; text with inner line breaks is still refused with a message.

### Added

- **Vim's window commands**: `Ctrl-W` + `h j k l` (move), `w` `W` `p` (next, previous, last used), `s` `v` `n` (split below, split right, new empty buffer), `c` `q` `o` (close, quit, keep only this one), `=`. `Ctrl-W Ctrl-{key}` is the same. `Space w` stays.
- **`:pwd`** shows the pinned project root.

## 0.57.0 — 2026-11-10

### Changed

- **File names have one look** (plans/0088 §2, "File names"): the directory in the secondary ink ending in its `/`, the name in the text ink — bold where it heads something (grep group headers, pane titles, the preview header, the recovery card, a directory's own path) and regular in lists (files, buffers, diagnostics, Git file lists, the statusline). Grep group headers are ruled: name, a faint leader, the hit count. A remote file leads with its `ssh:host` as its own segment — the search preview header no longer splices the host into the middle of the path.

## 0.56.0 — 2026-11-10

### Changed

- **Remote work is plain SSH** (plans/0090 §5): one OpenSSH master per host, nothing installed there. Files list, open and save over SFTP on it; `rg`, `git`, language servers and terminals run on the host as commands on the same connection. The first connect to a new host takes under a second instead of uploading a 50 MB copy of strop.
- **A connected host is editable**: logging in is the one consent. `:w` saves to a temporary name renamed over the file, keeping its mode; it is refused when the file changed on the host since it was read (`:e!` reloads, `:w!` overwrites), and `:w PATH` / `:w ssh://…` writes a copy that never replaces an existing file.
- **File management on a host runs over SFTP**: `:fs create`, `mkdir`, `rename`/`move`, `copy` (regular files) and `remove` keep the Review → Apply → Receipt flow; nothing is ever replaced, there is no Trash on a host (removal is permanent and the review says so), directories are not copied recursively, and a changed source is refused at apply.
- **Remote terminals are `ssh -tt` on a local PTY**: Ctrl-C and window size reach the remote shell, and keys typed before it answers are kept.
- **Local files, the file watcher, language servers and Git run in the editor process**; there is no local helper process any more.
- **Opening a 1 MB remote file is two round trips** and a save three; at 50 ms RTT an open costs about 105 ms.

### Removed

- **The remote worker**: `:remote worker`, `:remote edit`, `:remote verify`, the remote `:trust` step, the per-host `~/.cache/strop-worker` deployment, `--worker-stdio`, `STROP_WORKER_BINARY` and the release catalog's `worker` manifest.
- **`--tail`, `--range`, `--follow` and `:tail`, `:range`, `:follow`, `:unfollow`**: pipe instead — `ssh host tail -f /var/log/app.log | strop -`.

### Fixed

- **A source build can edit remote files**: remote work no longer needs the official musl artifact on the host, so glibc and `cargo install` builds work too.
- **Remote Git, search and language servers no longer wait for a separate admission**, and Git is discovered for a file opened before the connection was ready.

## 0.55.0 — 2026-11-10

### Changed

- **The terminal follows Neovim's model** (plans/0090 §4): `Space t` opens a shell in a split below and `Space T` in the current pane (`:terminal [cmd]`, `:term`); TERMINAL mode sends every key to the child, Esc and Ctrl-W included, and `Ctrl-\ Ctrl-N` is the one way back to NORMAL; `i a I A` return to TERMINAL at the child's cursor.
- **NORMAL on a terminal is a live buffer**: output lands as it arrives and the view follows it while the cursor is on the last line — `k`, `Ctrl-U` or a search stop following, `G` resumes — instead of a pinned snapshot that needed an explicit refresh.
- **`TERMINAL` is its own mode chip**; NORMAL on a terminal buffer is plain `NORMAL`, with no `[RO]` and no hint row. Terminal buffers are named `term://{cwd}//{N}:{program}` in `Space b`, pane titles and the modeline.
- **`:q` hides a running terminal, `:bd!` stops it**; `:qa` with running sessions is one notice (`N terminals running — :qa! stops them`) instead of a picker, and `:qa!` stops them and quits.
- **Local terminals run their PTY in the editor process** instead of on the local worker: no worker round trip between a keystroke and the shell. Remote (SSH) sessions keep the worker path and start the user's login shell (`$SHELL -l` on the host) instead of `/bin/sh`.

### Added

- **`strop -` edits stdin**: `cmd | strop -` opens the output in a buffer named `stdin`; `tail -f app.log | strop -` keeps streaming in (the cursor on the last line follows) and the buffer becomes editable when the pipe closes.
- **`:messages`** lists the last 50 echo-row messages — refusals and ex errors included, with severity where known — in a read-only buffer.
- **Recovery drafts are offered when their file opens**: after a crash, opening the file shows a card — recover (one undoable edit), open read-only, delete the draft, or edit anyway — instead of leaving the draft in `:recover list`. A new session no longer overwrites an earlier session's drafts before you answer.
- **`Space a` is one "actions" list**: retained fixes, the language server's code actions and the file operations valid here, together; the help's language list is now "LSP servers" with each server's install hint, and Remote help starts with how to open a remote file.
- **`:r !cmd`** inserts a command's output below the cursor, as in vim; **`:bd` / `:bd!`** delete a buffer.

### Removed

- **Pinned terminal snapshots and `:terminal-refresh`**, **Space a → Refresh**, the **held-paste review** (`:terminal-paste`, `:terminal-paste-cancel`, Space a → Review held paste): pastes are bracketed when the child asked for bracketed paste and raw otherwise, like every terminal. **F2** and **Ctrl-4 Ctrl-N** as separate escapes (the 0x1c byte legacy terminals send for `Ctrl-\` still works), and **`:terminal-stop`** (use `:bd!`).
- **Containers and dev containers**: `:containers`, `:container-worker`, `:container-edit`, **Space o → Containers…**, the dev container offer and its review/lifecycle actions, `container:` resource URIs and the `strop-containers` crate. To work inside a container, open `:terminal` and run `docker exec -it <container> sh`.
- **Legacy flag spellings `--dump-compat`, `--replay-script` and `--export-metadata`**: use `strop compat`, `strop replay --script TRACE` and `strop export TRACE`.

### Fixed

- **Undo back to the saved text clears the modified flag** (`x` `u` no longer leaves `●` and blocks `:qa`); redo past it sets it again, as in vim — checked against Neovim.
- **A fast double Escape is two Escapes**: `Esc Esc` arriving in one read used to be swallowed, so closing a picker needed a pause.
- **Long messages wrap** to up to three rows above the statusline instead of being cut with `…`.
- **Search and the file finder own their margins**: a collection's card border no longer shows as `╮`/`╯` fragments beside the picker.
- **`strop replay --script` works on a trace recorded without `--log-content`**: it extracts the keys and names the original file to run them against, instead of refusing with "input precedes the initial document snapshot".
- **Pickers other than file operations are no longer titled "filesystem actions"**.
- **Re-entering a terminal buffer** (`Ctrl-^`, `Space b`, pane focus) restores its cursor and viewport and lands in NORMAL mode, instead of resetting to 1:1 at the top of scrollback and treating the next keys as motions.
- **Leaving TERMINAL mode no longer posts a message** that covered the prompt line with the echo row.

## 0.54.0 — 2026-11-10

### Changed

- **A new look** (plans/0088): every surface draws from one token set and one card primitive — three background planes you can actually tell apart, one accent for "where am I / what will happen", four greys, italic comments, the cursor line painted in file buffers and a Visual selection you can see.
- **Six original palettes**: `hone` (new default — graphite with strop's amber), `slate` (low-chroma), `carbide` (high contrast, every ink ≥ 7:1), `vellum` (warm light), `paper` and `paper-dark` (reworked). Every palette is tested against WCAG contrast rules.
- **Messages get their own row**: an echo row above the statusline appears only while a message is live, and an error is never hidden behind an info notice.
- **A quieter statusline**: fixed-width mode chip so the path never jumps, diagnostics only when non-zero, a 4-cell `LSP!` badge only on failure, `Spaces:N` only when it differs from your config.
- **Less chrome**: the scrollbar is a thumb shown only when the content overflows; pane titles sit in the pane's top border and only with two or more panes.
- **Pickers**: honest `38 of 2,311` counts; grep hits grouped under one header per file (no `[x]` boxes); diagnostics rows show the message; the scope row appears only when a scope differs from the default.
- **Which-key and help** follow the keymap's sections in a curated order, with keycaps; which-key uses two columns for long menus and collapses `1-9`.

### Removed

- **`dark`, `light`, `strop-ink`, `catppuccin-mocha`, `catppuccin-latte` and `nord` themes**, their bundled licences and `strop licenses`. A config naming one starts on `hone` with a warning listing the six palettes.

### Fixed

- **`x` then `u`** undid every preceding `x` at once — each `x` is now its own undo step, as in vim (differential-tested against Neovim).
- **`:e relative/path` from a directory buffer** resolved against the directory instead of the working directory and silently created a stray file; opening a missing file now says `[new file]`.
- **Leader commands that decline now say why** (symbols or hover without a language server, an empty undo tree).
- **No "Dev container discovery completed" notice** when no dev container exists.
- **`q` on the help screen of a fresh `strop` quit the editor**; it now returns to the empty buffer.
- **The welcome card no longer paints over the command card** and its completions.
- **Terminal sessions number from 1** in each editor instead of from a process-wide counter.
- **The file finder and search list files in name order**, the same on every filesystem, instead of the directory's raw order.

### Proofs

- **The edit-journal fold is proved over the shipped code**: mapping positions through a journal of edits is now a kernel function that production calls; the composition theorem is stated over its Lean translation (13 audited claims, 10 calibration mutants). The proofs gate also refuses a kernel module left out of extraction.

## 0.53.0 — 2026-11-09

### Changed

- **A Lean-proved kernel** (plans/0086): edit geometry, worker frame admission and arena generation arithmetic moved into `strop-kernel`, a dependency-free crate that Charon/Aeneas translate to Lean 4. The theorems are about the shipped code, not a copy: anchor mapping through an edit is right-affinity, monotone and stays inside the edited buffer; a batch of edits is accepted exactly when it is strictly ordered, in bounds and disjoint, and every refusal names a real defect; folding the per-edit mapping in production's reverse application order equals mapping once in original coordinates; a frame reported ready always has its body inside the buffer. Nine calibration mutants must each break their theorem, and an axiom audit admits only Lean's standard axioms. Verus and TLAPS are retired.
- **One honest gate**: every CI lane now blocks a release, and local qualification refuses a commit whose CI is not green. The boundary inventory, evidence digests, completion freeze and 17 of 20 TLC models are deleted (history stays in git); three TLC models stay as counterexample finders on probation. Docker builds keep cargo caches, so a source edit no longer recompiles every dependency.
- **`strop update` on retired channels**: installs from Homebrew or crates.io are told to reinstall with `install.sh`, since those channels no longer receive releases, instead of being told to upgrade through them.
- **Linux only, in code as in distribution**: the unshipped native-Windows GUI, the `--ui-stdio` protocol server it used, macOS code paths and the arm64 container mapping are gone. Containers on any platform other than Linux/amd64 are refused up front, rather than accepted and then failing because no worker exists for them.
- **Security policy**: `SECURITY.md` now says how to report a vulnerability privately; the stale Windows code-signing policy is removed.

## 0.52.0 — 2026-11-07

### Added

- **Weft — syntax highlighting (presentation grammar)** (0083): `.weft` reviews open with full revision-3 coloring — header verbs, evidence/set bindings, `and`/`or`/`not`, quantifiers, the dual-role `in`, set algebra (`| & -`), comparisons, spreads and `//` comments — through a first-party tree-sitter grammar statically linked exactly like Sovel's. `weft` fences in Markdown highlight through the normal injection route and `lang:weft` filters agree with `.weft` detection; Ctrl-C toggles `//` comments. No server, formatter, symbols or validity claim: the tree is presentation only.
- **Splicery — experimental syntax highlighting** (0083): `.spl` recipes open with /1 coloring — document verbs (`edit`/`create`/`rename`/`remove`), `@handle :=` bindings with parameter/variable/attribute roles by position, `rx"…"`/`hex"…"`/strings, `#` comments, contextual spellings (`text`/`line`/`like`/`within`/`expect` stay names outside their productions) and heredocs via the grammar's one external scanner, whose dynamic terminator a regex token cannot express. Incremental edits inside heredoc and `rx` bodies match fresh parses; `lang:splicery` agrees with `.spl` detection and Ctrl-C toggles `#` comments. Highlighting only — never a validity claim, match count or permission.

## 0.51.2 — 2026-11-06

### Fixed

- **Complete C-family electric-label indentation**: typing `:` now re-indents `case`/`default:` arms to one unit inside their enclosing brace and named labels to column zero, matching vim instead of letting successive C++ switch arms drift deeper. Access specifiers with whitespace before `:` are recognized without deleting that whitespace, and the second colon in `std::` restores statement indentation after the first colon's possible-label interpretation. C and C++ mappings share the existing per-cursor inline/deferred planner; other languages and non-label punctuation remain plain insertion.

## 0.51.1 — 2026-11-06

### Fixed

- **Electric access specifiers in C-mapped headers**: `.h` files — the dominant C++ header extension — detect as C, and 0.51.0's electric `private:`/`protected:`/`public:` re-indent only fired for the C++ mapping. C-mapped buffers now snap specifier lines to their class-body anchor exactly like `.cpp` (vim does not disable scope-declaration indenting in C either); Rust, Java and the other label languages still insert the colon unchanged.

## 0.51.0 — 2026-11-05

### Added

- **Electric C++ access specifiers**: typing the `:` that completes a bare `public`, `protected` or `private` line snaps it to one unit inside its enclosing class — vim's electric-label behavior (`cino-g` defaults) — whatever indentation the line inherited. The section body opened by Enter keeps its one-unit-deeper rule, every cursor anchors to its own class, dot repeat and macros replay the intent at the destination, and large files resolve on the existing deferred worker. Other languages, strings/comments, non-keyword lines and lines without a brace anchor insert the colon unchanged.

## 0.50.0 — 2026-11-05

### Changed

- **Completion menu provenance and kind color**: completion kinds now use the symbol picker's quiet family palette (callables, types, data, modules), and the ASCII `lsp` / `buf` source tags are color-coded language-service/buffer provenance — including empty-menu provider status. No icon font is required, and selection bands keep covering every column.

## 0.49.0 — 2026-11-05

### Added

- **Persistent per-window jump history**: each pane owns a 100-entry jumplist, copied on split and then independent. Project sessions restore the active window's cross-file jump records, selections, viewports and traversal position alongside buffers and undo history. Quit-all captures one complete snapshot before closing any buffer, so the last close cannot discard earlier files from the session.

### Changed

- **Vim-native jump traversal**: jump commands retain their origins rather than behaving like undo/redo. File windows start with Neovim's initial line-1 origin. New jumps made while browsing older history preserve newer entries by default; only initial back traversal snapshots the current position, so small motions cannot invent extra history. Same-line entries deduplicate, edits remap every pane, and `Space j` continues to expose the same records with a synthetic current-position row.
- **Quiet feedback at every width**: active warning/failure feedback retains a textual severity marker through the narrowest modeline layouts, alongside existing LSP and terminal cues. Confirmations remain inline and actionable outcomes remain in `Space a` / `:explain`; no floating notification cards or animation were added.

### Fixed

- **Complete jump population and motion boundaries**: `{` / `}`, `H` / `M` / `L`, successful substitutions, buffer switches, terminal launch and existing file/search/LSP dives now record successful origins consistently. Paragraphs no longer enter the trailing phantom EOF line, visible-line motions reveal the caret and choose Neovim's upper middle line, and substitutions land on the last affected line. Failed mark jumps leave history untouched, and dead documents cannot corrupt back/forward traversal.

## 0.48.0 — 2026-11-05

### Added

- **Live Ex substitution previews**: `:[range]s/pattern/replacement/g` now uses the buffer-search grammar and shows real removed/inserted lines, count, scope and offscreen extent before Enter. Preview and execution share one bounded, revision-stamped plan; invalid/stale work cannot reuse an earlier preview, and cancellation leaves bytes, registers and undo untouched. Immediate Vim chords still execute at the completing key; Visual selection is the inspect-first alternative, now taught in the demo and preview matrix.
- **Workspace roots and Dev Containers**: Space o selects exact namespace+root projects, including independent roots on one SSH host. Passive JSONC discovery offers redacted review without hooks or Docker effects; explicit reference-CLI attach/start/rebuild, setup logs, cancellation, dirty-buffer choices and verified root transitions support image, Dockerfile and Compose configurations. Generic container attachment starts at inspected WorkingDir.
- **Container development loop**: admitted container workers now support Git/LSP, scoped Search and interactive terminals. Definitions, references, diagnostics and symbols retain container namespace and workspace-root identity, open only container targets and retire their server with the last owning document; missing workers never fall back to the host. Separate `:container-edit` snapshot authority enables real editing and conditional worker-Store saves with conflict and unconfirmed verification; worker admission alone remains read-only and container filesystem mutations stay refused.
- **Durable actionable feedback**: failed/unconfirmed saves, connection/admission failures, terminal decisions and Dev Container outcomes survive unrelated input and expose revalidated Space a recovery plus full `:explain` detail. Dismissal never cancels work or clears write barriers.
- **Terminal completion**: admitted SSH/container launch identity reaches modeline, pane titles, buffer rows, state and traces. F2/i cues survive 48 columns; Space a handles refresh, ticket-bound paste review/Send/Discard, sessions, stop and quit Focus/Stop/Return while preserving child keys and pinned snapshots.

### Changed

- **Case-insensitive queries everywhere**: file finding, content Search/replace, symbols, jump lists, `path:` and `fpath:` now ignore case by default, locally and over SSH. `case:sensitive` opts into exact matching, `case:smart` retains the old behavior, and `case:insensitive` now parses consistently with highlighting and buffer search.
- **One multi-file mutation workflow**: Search collections are read-only source-backed inspection views with navigation, syntax, search and yank. Excerpt write-through, collection saves and scoped collection undo are removed; ordinary source editing and Review → Apply → Save now own all multi-file changes.

### Fixed

- **LSP crashes are not missing installations**: after a server exits during external definition navigation, the next request names the retained failure and starts one scoped reattach instead of suggesting installation or `languages.toml` edits. Failures clear only on readiness and never leak across workspaces.
- **Terminal capability truth**: Directory Terminal here and execution use the same worker-admission decision. SSH terminals execute remotely and never masquerade as local; container terminals use only the attached incarnation's admitted lease.

## 0.47.4 — 2026-11-04

### Changed

- **Theme picker hierarchy**: compact human labels, palette-derived swatches and a persistent applied check replace repeated clipped descriptions. The selected theme's canonical name and full description have a bounded detail area; tiny terminals drop decoration before identity or input. Canonical-name search, session-only acceptance, cancellation and replay are unchanged.
- **More useful source previews**: Files, Search and Symbols reclaim unused result-list width from short admitted labels through one engine-owned, bounded and stable geometry decision. Long paths retain their budget, and narrow-screen stacked/no-preview fallbacks remain intact.
- **Consistent, quieter panes**: local titles use workspace-relative paths with duplicate/outside/remote authority preserved. The existing scrollbar supplies the single vertical boundary instead of an apparent double rule; pane numbers, focus, dirty/read-only state and cell ownership are unchanged.
- **Compact, inspectable LSP state**: owner-scoped starting, ready, refused and failed badges no longer let long server prose monopolize the modeline. `:explain` retains the complete scoped failure after unrelated messages and recovery clears only the recovered scope; save errors, terminal hints and privacy signals keep their precedence.

## 0.47.3 — 2026-11-03

### Added

- **Paper and Paper Dark themes**: two compiled-in palettes based on the warm paper, deep green ink and forest accents of tknawara.dev, with an original green-black, ivory and sage companion. Both work through config, `--theme`, `:theme NAME` and the session picker, propagate to existing terminals without taking ownership of child RGB/OSC overrides, and survive replay. Both meet the existing text/syntax contrast and overlay-strength contracts on every editor surface.

## 0.47.2 — 2026-11-03

### Fixed

- **Shifted punctuation works under the kitty keyboard protocol**: strop now requests alternate key values (`CSI >15u`), so Windows Terminal reports Shift+`;` with its layout-correct `:` scalar. Ex commands including `:q` and `:w` work again without a US-keyboard-specific mapping; legacy terminals and embedded-terminal key ownership are unchanged. A real-PTY regression drives the negotiated bytes through opening the ex prompt and quitting.

### Changed

- **Releases are local, Linux/WSL-only and GitHub-only**: the supported prebuilt target is now `x86_64-unknown-linux-musl`. The exact locally qualified tarball, checksum and catalog are published manually to GitHub; hosted release builds, macOS/Linux-aarch64 artifacts, crates.io and Homebrew updates are retired. Existing historical packages remain available. `install.sh`, `strop update` and strop.dev continue to resolve current releases through `catalog.json`.

## 0.47.1 — 2026-10-30

### Changed

- **`--help` is a CLI reference, not documentation**: usage, commands, options and a three-line pointer footer (remote URL grammar, `Space ?`, `:theme`, `strop config`, strop.dev) — 39 lines where 0.47.0 printed ~85. The theme catalogue, keybinding sampler, headless-script directive dump and config path left `--help` for their own surfaces: `:theme` and `strop licenses` for palettes, `Space ?` for every binding, `docs/terminal-and-scripting.md` for the full directive table (the unknown-directive error now points there). This is the helix/neovim convention — `--help` covers what the shell can do; the editor documents itself in the editor.

### Fixed

- **CI off the retiring `macos-14` image** (retires 2026-11-02; dispatches were already being cancelled): the release lane's `aarch64-apple-darwin` build and ci's `native-macos` job now run on `macos-26`. No product code changed.

## 0.47.0 — 2026-10-30

### Added

- **The jump list speaks the query language** (0063 consistency): `Space j` accepts the same qualifiers as file find and search — `language:cpp`, `path:tests`, `glob:`, `fpath:` and Boolean `AND`/`OR`/`NOT` — re-filtering the retained jumplist rows locally through the shared admission compiler. Content atoms match the destination line's text; undecidable evidence (a path-less scratch buffer) admits. Diagnostics, qualifier highlighting and `Ctrl-Space` suggestions render exactly like the other query fields.
- **Label-colon auto-indent** (0072 amendment): Enter after a trailing `:` deepens the next line where the language gives the colon that meaning — C++/C access specifiers (`private:`), `case`/`default:` arms and named labels across C, C++, Java, C#, Go, JavaScript/TypeScript and PHP. Python keeps its depth-zero statement colon; Rust, JSON and CSS stay flat. One registry-decided punctuation rule, no per-language editor code.
- **A real CLI** (uv-style): proper subcommands — `strop edit`, `remote`, `headless`, `replay`, `export`, `ui-stdio`, `config`, `update`, `bench`, `licenses`, `compat`, `help` — with `strop remote ssh://user@host:port/path` (and the `--remote URL` shorthand) for remote editing. Restructured, styled `--help` with Commands/Options sections; every legacy flag still parses.
- **Document symbols narrow by qualifiers**: `language:`/`path:` alone (not just Boolean queries) now filter the document-symbols picker like file find, through the same whole-query admission.

### Changed

- **Query qualifier highlighting on every surface**: files, search, symbols, workspace symbols and the jump list all render qualifier spans; the visibility summary line stays on the streaming surfaces where it applies.
- **Docs restructured**: README is the hub; the detail moved into `docs/cli.md`, `docs/search.md`, `docs/editor.md`, `docs/remote.md`, `docs/filesystem.md` and `docs/terminal-and-scripting.md`, rewritten and cross-linked.


## 0.46.4 — 2026-10-28

### Added

- **Jumplist previews** (0077): jump rows now show the live destination buffer and focus line through the same preview path as files and symbols.
- **Buffer-search case highlighting**: leading `case:sensitive`, `case:ignore`, `case:insensitive`, `\c` and `\C` use the same qualifier styling as picker qualifiers; mid-pattern `case:` stays literal.
- **In-process self-updates**: HTTP download, SHA-256 verification and tar.gz extraction now run entirely in Rust with rustls, SHA-2 and archive crates. `curl`, checksum utilities and `tar` are no longer required.

### Changed

- **Local Search no longer needs `rg`**: content matching uses Helix's in-process `grep` crate family over the existing selected files and live buffer snapshots. Remote SSH search still uses remote `rg` where the files live.

### Fixed

- **Picker cancellation cannot deadlock the editor**: terminal `Finished` events are admitted even when the semantic event lane is full, while item batches retain their backpressure policy. Closing Files during heavy streaming no longer freezes input and repaint.
- **Filesystem stalls settle honestly**: Files and preview watchdogs stop stalled requests with visible failures and refuse replacement work only until the blocked physical owner returns. Scan heartbeats keep healthy matchless searches alive, remote admission/execution retains worker/network timeout ownership, event-lane backpressure no longer looks like consumer closure, and preview selection cancels superseded reads.
- **Preview consistency**: jumplist destinations render correctly, selection changes cancel old reads, and preview cache eviction no longer arbitrarily discards the visible entry.

## 0.46.3 — 2026-10-28

### Added

- **Numbered pane navigation** (0076): `Space w -` splits horizontally, `Space w v` vertically, and `Space w 1` through `Space w 9` focus a pane directly. Multi-pane titles show the same numbers. Directional movement and `Space w q` remain in the new menu, replacing the old Normal `Ctrl-W` bindings.
- **Windows-safe terminal inspection**: `F2` enters pinned Normal/Visual inspection directly. `Ctrl-\ Ctrl-N` remains an alternative; terminal `Ctrl-W` is ordinary child input rather than a second pane grammar.

### Fixed

- **Vim underscore motion**: `_` moves to the current line's first nonblank; a count moves down `count - 1` lines first, with empty-line and EOF boundaries handled. Operator forms are linewise (`d_` = `dd`, `d2_` = `2dd`).

## 0.46.2 — 2026-10-27

### Added

- **Search position on the modeline** (0075): buffer search shows `current/total` beside the cursor position and follows `n`/`N`. Global ordinals come from the existing asynchronous search summary; navigation and painting do not rescan the buffer.
- **One remote and container door**: `Space o` now offers running containers alongside SSH destinations and Add a host. First read-only remote/container opens name the exact worker or editing command that enables the next step.

### Changed

- **Discoverable terminal modes**: terminal input advertises `Ctrl-\ Ctrl-N` and the `Ctrl-W` pane grammar, including while a chord is pending. Normal inspection accepts `i`, `I`, `a` and `A` for live input; readonly edit refusals explain that transition. Status text now distinguishes private input from recorded input and output.

### Fixed

- **Shifted letters reach the editor**: lowercase scalar + `SHIFT` events are normalized after terminal ownership, so uppercase search/file-find input, Normal commands such as `G`, and terminal `Ctrl-W N` work with enhanced terminal keyboards. Child PTY input remains lossless.

## 0.46.1 — 2026-10-27

### Added

- **Register-aware input fields** (0074): `Ctrl-R {register}` inserts a yank into picker and search-prompt fields; field Normal `p`/`P` also pastes. Named registers and Unicode work, while multiline payloads refuse without truncation. Insert-mode register text participates in ordinary undo and dot replay.
- **Fuzzy path scope**: `fpath:` matches the complete workspace-relative path, including parent directories, with smart case. `-fpath:` excludes, and Boolean Search uses the same predicate. Existing literal `path:` behavior and older stored queries retain their meaning.
- **Visual line comments**: Visual, Visual Line and Visual Block `Ctrl-C` toggle comments over whole selected lines using language-owned `//`, `#` or `--` tokens. Indentation and CRLF are preserved and one undo restores the selection.

### Changed

- **Buffer search is case-insensitive by default**, including `*`/`#`. Leading `case:sensitive` forces exact case; `case:ignore` / `case:insensitive` and Vim `\c` select folding, while `\C` forces exact matching. The compiled query drives preview, repeat and highlights together.
- **Ctrl-C no longer quits the editor**. Insert Ctrl-C returns to Normal; Visual Ctrl-C toggles comments. Use `:q` to quit. GUI close requests and Ctrl-C sent to an embedded terminal child remain distinct.

## 0.46.0 — 2026-10-25

### Added

- **Structural indentation** (0072): Enter between paired delimiters creates an indented inner line and aligned closer; a typed closer aligns to its matching opener rather than removing one arbitrary unit. Each cursor uses its own source context, indentation and line endings. Tree-sitter analysis runs through the existing revision-checked worker for ambiguous or large inputs.
- **Languages inside documentation** (0073): the existing generic Markdown injection pipeline now reaches Rust docs, JS/TS/TSX, C/C++ and Java documentation blocks, declaration-attached Go block comments, and Python module/class/function docstrings. Labelled fences use any bundled language, not only Rust. Rustdoc alone defaults unlabelled fences to Rust and recognizes inert doctest attributes; unknown labels stay plain code. No new grammar dependency or runtime download.

### Fixed

- **Indentation without collateral edits**: strings, comments, malformed literal regions and named prose retain whitespace; stale or newly read-only sources revoke pending decisions without moving the caret. `O` no longer deepens from the line below.
- **Semantic insert replay**: undo, dot repeat, counted insertion and macros preserve structural Enter at the destination. Completion, snippet tabstops and bracketed paste retain verbatim content instead of treating inserted braces as indentation commands.
- **Nested highlighting boundaries**: comment prefixes and delimiters remain host syntax, independent documentation groups cannot share an unclosed fence, and nested language ranges stay inside their parent ranges across edits and scrolling.


## 0.45.0 — 2026-10-24

### Added

- **Honest partial UI action acknowledgements** (0071): UI protocol v2 distinguishes a published action prefix from a fully applied batch and a zero-application refusal. Clipboard effects are emitted only to clients that negotiated `clipboard_write`.
- **Complete command discoverability**: generated help and Ex completion now include theme, jump, symbol, collection, recovery, quit, container-worker and selection commands.
- **Register differential coverage**: the nvim harness compares unnamed registers as well as final text and cursor.

### Changed

- **Quiet diagnostics** (0071): source ranges no longer carry straight severity underlines. Gutter signs, cursor-line messages, modeline counts and the diagnostics picker retain severity without painting amber blocks over code.
- **Strict, legible configuration**: unreadable and unknown keys are named errors instead of silent defaults; `strop config` aligns real key/value widths and `:explain` reports session theme overrides truthfully.

### Fixed

- **Reproducible terminal source builds**: required Zig packages are vendored and imported through Zig's hash-verified local cache, removing GitHub/Codeberg response-header failures from clean BuildKit builds.
- **Split refresh**: shrinking a shared document immediately reclamps inactive pane origins and UI snapshot line numbers instead of leaving stale/blank splits until focus changes.
- **Picker and async delivery**: shrinking pinned project-status rows cannot index past the catalog; late LSP lifecycle events and picker terminal results backpressure instead of dropping; notify settlement cannot be lost to advisory queue pressure.
- **Completion**: commit characters apply the selected item before inserting once, with later input deferred behind acceptance; snippet and commit-character capabilities are advertised to language servers.
- **Vim grammar**: `X` deletes backward; direct-edit dot repeat no longer replays older operators; insert Tab, register counts, visual-change undo/repeat, and visual-block indent behave consistently. Named yanks also update the unnamed register.
- **Headless scripts**: early quit cannot silently skip assertions, and `buffer` preserves terminal capture/keyboard composition settings.

## 0.44.0 — 2026-10-19

### Added

- **A curated six-theme collection**: Catppuccin Mocha, Catppuccin Latte,
  Nord and the original Strop Ink join Dark and Light. Ink uses graphite,
  ivory and restrained brass/slate for a quieter coding surface. Dark remains
  the zero-config default. `:theme` lists searchable canonical names and
  descriptions; `:theme NAME`, `--theme NAME` and the `theme` config key
  select the same compiled-in palettes.
- **Bundled theme attribution**: `strop --licenses` prints the full
  Catppuccin and Nord MIT notices; source packages include both licenses.

### Fixed

- **Theme coverage across the editor**: picker previews, diff rows and
  intraline emphasis, help, statusline, mode chips, guides, separators,
  symbol badges and dimmed text use semantic palette roles rather than
  hardcoded dark colors. Comments and punctuation have contrast-tuned ink.
- **Existing terminal sessions follow theme changes** through their owning
  asynchronous service, even when the child is idle. Child truecolor and
  OSC palette overrides remain intact; resets use the new theme defaults.
- **Terminal input credit survives appearance changes and resizes**:
  correlate zero-based worker input acknowledgments with the service's own
  input/resize sequence. Empty focus emissions settle without waiting for a
  child acknowledgment that cannot arrive.
- **Startup and replay agree on the selected theme**: UI-stdio respects
  config/CLI selection, and full replay retains the effective startup palette
  even when `--theme` overrode the config file.

## 0.43.1 — 2026-10-08

Release recovery for the unpublished 0.43.0 candidate. Includes its Sovel
syntax preview, built-in light theme and LSP file-rename changes below;
the existing 0.43.0 source tag is preserved.

### Fixed

- **Worker cancellation under backpressure**: synchronize cancellation and
  session-stop wakeups with the scheduler's wait lock. Previously a producer
  could miss the wakeup between checking its cancellation flag and parking,
  leaving a full stream queue blocked indefinitely. Cancellation callbacks
  still run outside that lock. The Loom regression now exposes the native
  token's scheduling gaps and checks callback reentry as well.
- **Release assurance configuration**: update the LSP queue's Loom fixture
  for file-rename requests and notifications so the concurrency gate compiles
  with the same request and queue types as the shipped client.

## 0.43.0 — 2026-10-08

### Added

- **Semantic file rename through the LSP** (0054 §12): applying a reviewed
  `:fs rename`/`move` now asks every ready server advertising
  `workspace/willRenameFiles` for preparation edits before the mutation
  runs. Returned edits apply straight to open buffers through the
  revision-checked gateway; the reviewed steps then execute, and
  `workspace/didRenameFiles` reports only the receipts that committed.
  Servers without the capability (or with no open documents) change
  nothing; `:cancel-change` while waiting abandons the stage untouched.
- **Sovel — experimental syntax highlighting** (0070): `.sov` files open
  with a dedicated Tree-sitter presentation grammar (ABI 15, statically
  linked, pinned regeneration recipe under
  `crates/strop-syntax/grammars/sovel/`). Modules, contextual/dependency/
  effect clauses, generics, traits, regions, tasks, attributes, macro
  quotes/splices and `extern "C"` blocks highlight through the current
  theme; effect spellings stay contextual (an ordinary `read` identifier
  is not an effect). Preview only: no Sovel server, formatter, symbols or
  validation is spawned or implied, and a colored tree is not a proof of
  source validity.
- **Built-in light theme**: `theme = "light"` in config.toml, `--theme
  light` at launch, or `:theme` mid-session (bare opens the selector,
  `:theme dark|light` switches directly). Same hue family as the dark
  default — amber accent, violet keywords, teal types — inked down for
  paper; the terminal's default palette follows on the same frame.
  Palette overrides stay 0005's follow-on.

## 0.42.0 — 2026-10-08

### Added

- **Snippet completion engine** (0069 §1, 0059 §12 D05): LSP snippet items
  (`insertTextFormat: 2`) now expand instead of refusing. Accepting a
  snippet inserts the expanded text as one undo unit and selects the first
  placeholder (painted like the selection); typing replaces it, Tab/Shift-
  Tab cycle tabstops with linked placeholders moving together, `$0` ends
  the session with the caret there, Esc ends and forwards. Choices expand
  to the first option; malformed snippets refuse with a named error and
  insert nothing.
- **Commit-character acceptance** (0069 §2): typing one of the deliberately
  selected completion item's `commitCharacters` accepts it, then the
  character types normally. Only a chosen item commits — the menu alone
  never does.

### Changed

- **Hygiene run** (0069 §3): the over-ceiling `editor/notify.rs` (1,109
  lines) is split by owner into `notify/{mod,queue,subscribe,reconcile}.rs`;
  the 782-line `terminal_editor` test harness is split into
  `{main,harness,journeys,perf}.rs`. No behavior changes; the notify and
  real-PTY suites pass unchanged.

## 0.41.0 — 2026-10-08

### Changed

- **Full UI polish** (0068): every card breathes. The `Space` which-key
  overlay and its submenus are rebuilt: bottom-centered, width fitted to
  content, one padded key column, descriptions ellipsized with padding on
  both sides — never a mid-word cut against the border — and a `+N more`
  footer instead of silently dropped rows. The `:` command card sizes its
  completion-name column to the candidates and right-aligns the live match
  count; the hover card sizes from a render-verified wrapped-row estimate
  (wrapped content was silently cut at the bottom border); the blame card
  fits its content; cursor-line diagnostic notes ellipsize at the row's real
  width (tab-aware); picker borders go quiet (MUTED, like the welcome card)
  and the rule line reads the palette; the modeline moves dirty/multicursor/
  transient state off the accent so the mode chip is the only one left;
  scrollbar thumbs now size to the visible fraction; narrow input fields and
  long diff paths ellipsize instead of vanishing or hiding their stats.

## 0.40.0 — 2026-10-07

### Fixed

- **`strop <new-file>` saves on the first `:w`** (0067 §1): opening a file
  that does not exist yet and writing it failed with `write failed:
  InvalidPath: an absolute non-control resource path is required` — the CLI
  open keeps the relative name when `canonicalize` cannot resolve a missing
  file, and the store guard rightly refuses relative targets. The save
  admission now resolves the target against the editor's cwd; existing files
  were never affected.

- **Large-repo finders truncate calmly instead of erroring** (0067 §2): past
  the catalog bound (100,000 rows or 64 MiB) `Space f`/`Space /` showed a red
  "search results exceed 100000 rows" error even though the bounded prefix
  stayed ranked and openable. A bound is memory backpressure, not a failure:
  the walk now stops with the truthful warning "kept what streamed — narrow
  the query", results remain usable, Enter works, and typing narrows.

### Changed

- **Diagnostics don't repaint while you're typing** (0067 §3): with LSP
  enabled, partial words used to get amber underlines on every keystroke —
  everything looks broken mid-thought. Language servers genuinely publish
  that eagerly, so strop adopts Neovim's `update_in_insert = false` default:
  while the edited document is in Insert mode its diagnostic publishes are
  stashed instead of displayed (publishes for other documents stay live, so
  split panes keep working), and the latest set applies the moment Insert
  ends. No timers, no debounce — the mode transition is the signal. The
  frozen set also stops matching on the first edit, so nothing paints stale
  positions mid-word.

## 0.39.0 — 2026-10-04

### Fixed

- **Stable syntax highlighting while typing** (0066): ordinary edits and
  scrolls no longer blank the pane's colors for a frame. Previously an
  edit changed the viewport's byte window, defeated the interim cache and
  repainted every visible token in the default foreground until fresh
  analysis landed — measured at 98 unrelated cells flashing on a single
  inserted space, including an untouched function below the edit. The
  engine now keeps the accepted syntax on screen at coordinates mapped
  through the mutation journal (spans keep their fragments around an
  edit, coverage tracks what was analyzed, indent rails survive
  single-line edits and re-seat on multi-line ones), and the next exact
  result atomically replaces it — including genuinely changed syntax such
  as a newly opened string or comment. Genuine syntax reinterpretation
  still applies; only the delivery flash is gone. Search hit counts,
  modeline counts and line layouts remain current-revision-only, declared
  pane bounds stay truthfully loading while an interim frame is painted,
  failed analysis invalidates its window rather than looking settled,
  and input-to-render never waits on analysis. Typing on an 830 KB file
  renders no slower than before (median frame cost improved in the
  release-build measurement).

- **Acknowledged actions publish before the ack** (0066 release
  evidence): a `--ui-stdio` action that changes semantic state without
  moving the view generation — dismissing the completion menu — was
  acknowledged before its delta was published, so a client reading to
  the acknowledgement could observe the pre-action state; the completion
  qualification caught this as "dismissal retained obsolete query
  authority". The publication now precedes both the action and viewport
  acknowledgements, with a pipe-level regression test that fails on the
  old ordering.

## 0.38.1 — 2026-09-30

### Added

- **Tab live-preview completion cycling** (0059 §6.1, user-requested): with
  the completion menu open, `Tab` focuses the popup and inserts the first
  candidate as a live preview; `Tab`/`Shift-Tab` cycle with wrap-around and
  each highlighted option is previewed in the buffer, imports included.
  `Escape`/`Ctrl-E` restores the exact typed text, `Ctrl-Y`/`Enter` commits
  the shown candidate as the usual single undo unit, and typing keeps
  refining from the real prefix. Preview edits join the insert undo unit and
  never create separate undo steps; the menu footer and the `?` insert rows
  document the cycle keys.

## 0.38.0 — 2026-09-29

### Changed

- The shared UI protocol owns no Linux editor/service dependency. Normalized
  key data and streaming script notation now live in `strop-core`; engine,
  headless and protocol callers use that same implementation. A native MSVC
  lane exercises the existing framing and readonly-client contracts.
- The dispatch keymap adapts the shared `strop-core` command inventory, so
  `Space ?`, which-key and key dispatch read one table whose command data a
  native frontend can consume without the Linux engine. Dispatch handlers and
  coverage are unchanged.

## 0.37.1 — 2026-09-29

### Added

- **Source-owned code completion** (0059): Insert-mode language-server and
  incremental current-source word suggestions, a caret-anchored menu, selected
  documentation, and validated whole-operation acceptance. `Ctrl-Space` requests
  both providers, `Ctrl-X Ctrl-O` requests the language service, `Ctrl-N/P`
  chooses, `Ctrl-Y` accepts, and `Ctrl-E` dismisses. Enter/Tab accept only after
  deliberate selection; one Escape dismisses and leaves Insert mode.
  `[completion] enabled = false` retires completion-only work;
  `auto_popup = false` keeps manual completion and its active prefix updates.

### Fixed

- **Release artifact ownership**: the runner creates `dist/` before the Docker
  bind mount, so host-side qualification can write its report beside root-owned
  binary exports. This fixes publication without weakening artifact checks.

- **Crate publication respects versioned test dependencies**: the publication
  graph now places workspace dev-dependencies before their consumers because
  Cargo needs their registry versions when packaging the lockfile. Path-only
  local test helpers remain excluded. This fixes the ordering that stalled the
  initial 0.36.0 publication without changing its qualified tag or binaries.
- **Language-server mutation positions reject invalid coordinates** rather than
  clamping an out-of-range edit onto valid source text. UTF-16 conversion uses
  indexed rope coordinates, including surrogate-boundary and CRLF checks.
- **Completion ownership survives neither a service rebind nor a revoked source
  capability**: prepared edits recheck the original server, root, language,
  namespace, source window and write authority independently of cancellation.
  Represented imports and primary edits join the Insert undo group, including
  collection excerpts whose import lies outside the displayed source window.
- **Completion-aware macro continuation** waits for the recorded provider
  selection and owned acceptance before consuming the next generated key;
  Escape cannot overtake a pending completion in a replayed macro. Repaint
  (`Ctrl-L`) preserves the current query and deliberate selection.
- **Language services follow the source's workspace**: a file opened through a
  symlinked directory or outside the editor's current repository no longer
  loses its language-server binding. Discovery falls back to the file's own
  directory and refuses an unrelated current Git root. Explicit `:trust` uses
  the owning project language layer even when the source is in a nested folder.


## 0.37.0 — unpublished tag

The qualified tag remains immutable. Linux shipping-artifact qualification
passed but could not write its report into Docker's root-owned export directory;
the release job never published. 0.37.1 contains the same editor behavior and
the corrected artifact-directory creation.

## 0.36.0 — 2026-09-27

### Added

- **SSH worker transport and consent-gated deployment** (0058 WK07):
  an SSH workspace whose host admits a worker now deploys the matching
  release binary through the verified-cache state machine (SFTP upload
  provider over the same OpenSSH policy and SFTP v3 codec, activated
  only after the real protocol handshake binds the endpoint's exact
  release/target/incarnation) and then serves open/list/read, reviewed
  filesystem mutations and filesystem-notification subscriptions through
  `strop --worker-stdio` over the ssh exec channel — the same protocol
  as local, with no Python prerequisite and one audited POSIX discovery
  line (no PATH/rc/image mutation). The first deployment to an endpoint
  requires an explicit worker-using action and names the selected
  target, version and destination on refusal; a previously authorized
  endpoint quietly reuses its verified cache. Restricted or SFTP-only
  hosts keep the exact read-only SFTP behavior, with mutations answered
  by the typed refusal — never an alternate write path.
- **Explicit worker consent without write authority** (0058 WK09–WK15):
  `:remote worker [URI]` admits an SSH worker for Git/LSP/search
  without granting a document edit permit. Starting a remote search
  admits its worker off the input path. `:container-worker` admits a
  worker for the selected Docker engine and exact container incarnation;
  browsing remains read-only and never deploys. Git and LSP in those
  namespaces now require their bound worker; missing tools or authority
  refuse typed instead of running Python or a container shell.
- **Consumer-driven worker streams and recovery** (0058 WK11–WK13):
  finite reads, process output and live PTY VT bytes return chunk
  credits only as the consumer drains them; a stalled terminal no
  longer loses output to a full receive queue. Dropped streams drain
  without retaining unbounded data. Exec exit follows output delivery.
  Stale PTY/exec controls cannot cross a worker incarnation. An
  uncertain Store retains its prepared attempt for read-only
  verification after a worker restart in the same observed
  boot/mount/principal.
- **Worker-owned scoped cache retirement** (0058 WK05/WK19):
  an admitted SSH/container worker runs native cache maintenance before
  publishing ready. A persistent per-cache OS lock excludes new
  executable leases between the bounded lease snapshot and each
  unlink; the worker accepts only the context on its own private
  receipt. It preserves every recorded lease and its own executable,
  removes only unleased same-context receipted objects, and reports
  exact partial retirements on failure. Preinstalled objects remain
  outside the managed cache. Generalized lock/snapshot induction
  holds in the refined model, with native lease/process journeys on
  the retained release targets.

### Changed

- **Intel macOS support removed in 0.36.0**: supported native targets
  are Linux x86_64/aarch64 and macOS Apple Silicon. Intel macOS no
  longer has a build/CI lane, release artifact or Homebrew download.
  Installer, updater and remote worker discovery refuse it instead
  of selecting an ARM binary. Read-only SSH/SFTP browsing remains
  available without worker admission.

### Fixed

- **Release evidence checks leave the checkout unchanged**: the
  qualification commands disable Python bytecode-cache writes before
  importing their readers. The exact-source freeze no longer rejects
  `__pycache__` files created by its own verification step.

- **LSP stdin failure wakes a pending flush** (0058 WK20): a queued
  worker write could fail while the LSP mainloop waited on a separate
  flush waker, leaving the server's exit unreported. Writes and flush
  acknowledgments now share one wake slot; failure closes the queue
  before waking, and the poller registers before inspecting either
  success or failure. The deterministic failed-write regression fails
  before the fix and reports `BrokenPipe` afterward.

- **Editor exit retires its native worker** (0058 WK20): ordinary
  UI/headless/TUI shutdown now closes local, admitted SSH and admitted
  container worker leases even when a background job still holds a
  clone. A closed clone cannot reconnect or publish a late worker.
  On the exact 0.36.0 static Linux build, all 64 real 17.28 MiB
  UI-open journeys left **zero** workers after editor exit, versus
  64/64 survivors on the original pre-worker baseline. Open→visible
  p50 was 104.601 ms versus 78.876 ms while qualification jobs shared
  the host; this is not an isolated latency comparison. Worker
  kernel peak-memory p50 increased from 5,036 to 7,232 KiB.
  GNU x86_64/aarch64 and Apple Silicon also retired every worker
  across 64 native opens each. A separate 64-sample
  no-init BusyBox container measurement left 894 Docker-exec bootstrap
  `sh`/`cat` zombies (including fixture resets); no bound on an
  unrelated nonreaping PID 1's process table is claimed.

- **Search shutdown cannot miss physical completion** (0058 WK20):
  after a picker source posts its final event, its thread may exit
  without sending another wake. UI stdio, headless and TUI jobs waits
  now recheck that condition every 16 ms during shutdown, retaining
  their absolute failure deadline and never polling input→render.
  The eight-backend real search/shutdown journey passes in the
  Docker musl gate and the host GNU build.

- **Unsupported native watches replay honestly on macOS** (0058
  WK20): the forensic `Notify` action previously recorded a queue
  wake but not its settled worker refusal. The editor now records the
  bounded typed drain and its rescan latch in consented full-content
  traces. Execution-free replay therefore retains the visible
  on-demand freshness warning instead of silently showing an empty
  status; ordinary uncaptured input incurs no serialization.

- **Recovered Store refuses acknowledged attempts** (0058 WK18):
  the worker now checks the actual Unconfirmed receipt outcome in
  addition to the attested, matching namespace before read-only
  reconciliation; a caller cannot make a committed receipt eligible
  by selecting the recovered request name.

- **Ranged worker reads close exactly once** (0058 WK19):
  an exact-length read previously enqueued a terminal data chunk and
  then another terminal marker on the next loop. The second marker
  could reach the client after its stream was closed and poison the
  session (`chunk on unknown stream 0`). The read now returns after
  enqueueing its final chunk; a subsequent health request and read
  remain live.
- **Worker cache leases follow the real session** (0058 WK19):
  a deployment probe previously left a cache record for its own
  short-lived lease while the editor's live SSH worker had none. The
  worker now verifies its final object and matching private receipt,
  acquires the cache lock and registers its session before Welcome;
  SSH/container admission awaits that handshake, and reconnect
  registers a new lease. Stale crash records remain conservatively
  pinned; the native collector does not infer their age or liveness.
- **Deleted cache objects cannot become unleased workers** (0058 WK19):
  removing a verified object after exec but before Hello previously
  bypassed cache-lease registration and still granted Welcome. Cached
  workers now refuse an unlinked or changed final path before
  admission (including a Linux running-inode check); the client
  receives that pre-handshake protocol error instead of a ten-second
  timeout. The cache lock now excludes retirement until a new
  admission has validated and registered the running inode.
- **Shutdown no longer wedges behind a full event lane** (0057 VF19, the
  UiSessionModel storm finding): under a parallel storm of
  streaming-search-then-shutdown sessions, a backend could burn its
  whole jobs budget in `finish()` instead of settling. A storm-full
  semantic event lane refused the forwarded picker-ranking `Stopped`
  event; the forwarder treated the refusal as terminal, died, and
  `picker_ranking.retiring` never emptied. Forwarded job-channel events
  (one-shot facts: completions, terminal stops) now backpressure a full
  lane instead of being dropped — the picker stream bridge included.
- **Protected Store rejects stale same-time sources** (0058 WK09):
  save preserves the original nanosecond mtime, owner/group, mode and
  bounded xattr set. The remote edit permit retains content, inode and
  xattr baselines; an external same-size change with restored mtime or
  a replaced inode cannot borrow that permit. Worker-loss or
  cancellation after Store submission remains unconfirmed until
  verified; no automatic write retry or source-dirty acknowledgment.
- **Cache retirement no longer races another worker's Welcome**
  (0058 WK06/WK19): the former standalone deployment-side GC and its
  policy-only tests are gone. The actual worker holds the stable
  owner-private OS lock across lease snapshot and scoped retirement;
  foreign contexts and corrupt lease records cannot authorize unlink.
  A second real worker/build survives collection. Both the SSH editor
  and container editor retire an old object and receipt during
  explicit worker admission; the direct SSH/provider journey does too.
  Crashed worker leases stay pinned.
- **Worker activation checks the exact receipt** (0058 WK18):
  the cache reissues a stale receipt for the verified object and checks
  its release, target, size, digest and provenance after writing. A
  receipt lost after a successful write reply refuses before launch
  rather than claiming readiness.
- **Terminal flood exit no longer overtakes queued output** (0058 WK12):
  worker wire frames remain ordered, but the client routes output and
  status into separate channels. The terminal retains the status until
  the output stream's final marker; a 32-chunk UI turn cannot mistake
  still-queued VT bytes for output sent after exit.
- **Worker-leased LSP exit no longer loses its EOF wake** (0058 WK10):
  the stdout pump closes its bounded queue before waking a parked
  mainloop reader. A server that exits after answering configuration
  now publishes its classified status instead of stranding a pending
  read forever.
- **Worker terminal flood no longer sleeps on a stale wake** (0058
  WK12/WK20): the service drained all stream-arrival nudges after
  reading only 32 buffered output chunks, then waited for its 250 ms
  recovery timeout while later chunks were already queued. It now
  drains the wake first and rechecks after each published bounded
  turn. A real 256-line PTY burst changed from pre-fix p50 256.634 ms
  to p50 4.922 ms on the session-safe static worker; the matched
  pre-worker was p50 4.335 ms on the same Linux host.
- **macOS exec/PTY exits retain their attested status** (0058 WK20):
  XNU may return `EPERM` for a process-group signal when only its
  unreaped zombie leader remains. The worker now accepts that result
  only after a non-reaping exit observation and a bounded system
  `libproc` listing confirms the leader is the sole member; an
  inaccessible descendant or uncertain listing still refuses clean
  settlement. Direct supervisor, framed worker, SSH and real terminal
  journeys pass on the retained Apple Silicon profile.
- **Prepared writes cannot cross a worker restart** (0058 WK10/WK20):
  a killed worker's stale `Prepare` result previously could be applied
  after reconnect, even after a fresh worker prepared the same absent
  target. Prepared reviews and protected Stores now retain the
  responding `Session`; the client checks the live session before
  uploading content or sending `Apply`. The editor refuses a stale
  review before materializing its frozen content; remote Stores
  refuse before constructing the upload. Native killed-worker,
  protected-Store and review-acceptance regressions pass.
- **Native terminal Alt input retains ESC on macOS** (0058 WK20):
  native qualification exposed the lost `1b` before `x` in the
  actual PTY. Ghostty's encoder reset `macos_option_as_alt` on each
  terminal-mode refresh; Strop now reasserts logical Alt afterward,
  with no platform shortcut or changed child-byte expectation.
  The exact-byte native Apple Silicon TUI journey passes.
- **Native SSH fixture uses real scoped loopback sockets** (0058 WK20):
  macOS BSM auditing rejected `sshd -i` launched on a pipe with an
  `UNKNOWN` peer. Each SSH test now owns and reaps two authenticated
  loopback OpenSSH listeners (ordinary and SFTP-only), retaining
  Python-free parity. Linux relays native Notify hints; macOS
  advertises Unsupported and must refuse subscription typed.
  Apple Silicon passes the real SSH deploy/read/write journey and
  the exact typed notification refusal.
- **Container workers no longer carry an extra sh/cat supervisor**
  (0058 WK08/WK20): verified-worker probes and live leases now use
  the same direct native `docker exec` on provisioned and shellless
  endpoints. `ShellPolicy` governs only cache/bootstrap mutations;
  preinstalled mode refuses tar writes before staging any bytes.
  Selected engine/user/cwd admission and live lease tests still pass.
  No-init containers remain supported with the documented risk that
  a nonreaping PID 1 retains orphaned bootstrap processes; Strop does
  not claim a bounded whole-container process table.
- **Trace capture no longer self-invalidates its watched workspace**:
  notifications for the active trace file are filtered before waking
  the editor; unrelated file hints still reach source invalidation.

### Verification

- **Core-assurance migration** (0057 VF20 / 0058 WK16–WK20):
  the pre-worker candidate, inventory and Python helper digests are
  preserved byte-for-byte under `verification/baseline/`. The worker
  lane replaces helper-bundle tests with native Store, recovered
  receipts, PTY stream-credit and concurrent cache-install journeys,
  plus the existing instrumented Loom and mutant campaigns. All 109
  current claims are bound to their source and evidence with zero
  blocked entries; publication still runs the exact-source gates.
- **Matched local product measurements** (0058 WK20): the original
  clean `a05d84f` pre-worker artifact and the 0.36.0 static candidate
  (`5a9f826f`, 47,390,032 bytes) each ran eight warmups and 64 real
  worker launches, semantic UI edits, physical TUI cell-grid edits and
  256-line worker-PTY output bursts. Current local Health p50 was
  0.197 ms; TUI input→paint p50 was 0.915 ms versus 0.972 ms.
  Full raw distributions, bytes and process observations live in
  `verification/measurements/`; these are scoped observations, not
  universal latency guarantees.
- **Retained native platform qualification**: GNU Linux x86_64,
  GNU Linux aarch64 and Apple Silicon each passed native
  worker/SSH/PTY/editor journeys plus 64-sample product, real-server
  LSP and 17.28 MiB transfer measurements. Every current worker was
  absent after all 64 editor exits on each profile. The raw native
  bundle binds executed artifact digests, 67 runtime-source hashes,
  workspace/lock, pinned compiler selector and benchmark methods;
  missing targets, stale sources, mixed binaries and worker survivors
  fail the release-evidence validator.
- **Real SSH and container deployment measurements**: the exact
  static candidate ran 64 authenticated Python-free TCP OpenSSH
  cold/warm/live paths (p50 3730.683/2231.547/123.521 ms) and
  selected no-init Docker paths (3464.558/2904.992/88.516 ms).
  Each live admission retained one actual worker. The BusyBox
  sample retained 894 external `sh`/`cat` zombies, including 71
  private fixture resets; that is not a live-worker count or a
  bounded PID-1 retirement claim. Host qualification work overlapped;
  these are neither isolated-host nor WAN latency guarantees.
- **Real-server LSP measurements**: 64 painted `rust-analyzer`
  definition replies on the matched WSL2 artifacts measured p50
  25.780/25.666 ms before/after. The separate 64 edit→`didChange`→
  request→paint path measured 26.055/26.017 ms; it is not standalone
  `didChange` acknowledgment latency. The retained native profiles
  have their own raw LSP comparisons in the native evidence bundle.
- **Python-free SSH deployment evidence** (0058 WK07): a separate
  OpenSSH image without a Python interpreter deploys and launches the
  actual native worker, then exercises read/write/notification parity.
  CI runs this gate independently of the Python-equipped full suite.
- **Symbolic worker-session safety proof** (0058 WK17): TLAPS proves
  initialization, 19-action/stutter induction and named authority,
  stream-credit, exit-order and uncertain-Store invariants over the
  same WorkerSession model TLC exhausts. Three bounded configurations
  retain their exact pre-normalization graphs; a matched healthy
  Commit proof passes and the stale-commit mutant fails its own
  safety obligation. Same-source Rust admission kernels now cover
  framing, recovery and terminal delivery; OS effects and observer
  premises are still separate evidence obligations.
- **Symbolic worker-deployment safety proof** (0058 WK17): TLAPS now
  proves initialization, 15-action/stutter induction and
  consent/verified-activation/selected-context/owned-cleanup/live-lease
  safety over the same WorkerDeploy model TLC exhausts, for arbitrary
  nonempty client/context/digest sets. The full-state normalization
  preserves the exact bounded state graphs; a matched scoped-Collect
  proof passes and the cross-context cleanup mutant fails its own
  obligation. Same-source Rust admission kernels now cover catalog,
  content addresses, staged activation and lease-aware keep decisions;
  the native collector's cross-client lock/snapshot exclusion has a
  separate refined proof.
- **Native cache exclusion model and generalized proof** (0058
  WK17–WK19): TLC exhausts 35,897 two-client/two-context/two-build
  lock/snapshot/retirement states, kills four attributable faults and
  reaches concurrent workers, a blocked Welcome and a crashed lease.
  TLAPS proves 447 induction obligations over the same transition
  relation, including snapshot completeness, active-object, stale-record
  and scoped-retirement invariants for arbitrary nonempty client,
  context and digest sets disjoint from the non-value sentinel. Another
  34 conditional retirement obligations pass; the matched
  foreign-context mutation fails its own theorem. This does not prove
  the OS lock, native macOS/arm execution or full WK20 performance.
- **Mutant calibration and worker admission proof** (0057 VF19 /
  0058 WK17–WK18): `verification/mutants.json` maps 20 seams to
  99 named kill obligations. Four refined cache-model faults violate
  their named invariants; the two executable Rust GC mutants die under
  the real lock and second-worker tests in the core-assurance gate.
  The native session classifier verifies against the pinned Verus
  toolchain; OS and deployment premises are not discharged by that
  pure admission proof.
- **Same-source worker admission proofs** (0058 WK18): the wire decoder,
  recovered-Store verifier, effect resolver, deploy compatibility/
  activation and GC call verified `strop-core` kernels. The proof covers
  those pure decisions, not codec byte scanning, SSH/Docker/OS effects,
  receipt provenance, host durability or cross-client GC. Live worker
  journeys include a lost acknowledgment and a lost or stale activation
  receipt. Native effects and performance are qualified separately
  from these pure proofs in the retained-target evidence bundle.

## 0.35.0 — 2026-09-17

Filesystem notifications: the editor watches the workspace natively and
search stays fresh without rescanning everything.

### Added

- **Filesystem notifications reach the editor** (0058 S7): strop
  subscribes to the opened workspace through the local worker — a thin
  direct inotify binding with generation-stamped subscriptions,
  parent/name guard watches, honest overflow/loss reporting, and bounded
  coalescing that never silently drops staleness. External changes to
  clean buffers reload guarded (binding and revision re-checked at
  publication, your own saves never echo); dirty buffers keep your edits
  and show "changed on disk; the buffer keeps your edits (:w! forces)";
  ambiguous renames never relocate a document; directories re-list and
  Git signs refresh lazily. Unsupported filesystems degrade visibly,
  never to an invisible crawl.
- **Incremental search and symbol freshness** (0063 residual):
  unchanged files and unhinted catalog subtrees are reused
  (stat-validated, so a missed hint self-heals) while hinted ones
  rescan — edits on disk show up in the next search without a full
  walk.
- **The native worker foundation** (0058 WK01–WK04): one bounded,
  versioned worker protocol (incarnation-keyed handshake, typed
  refusals, first-class notify family), a real `strop --worker-stdio`
  local mode serving filesystem and exec requests through the shared
  strop-fs kernel, and a Rust process supervisor with leased
  TERM/grace/KILL group cleanup. Local file operations ride the worker;
  a killed worker is a typed failure, never a silent fallback.

### Verification

- The notification lifecycle is modeled in TLA+ (specs/Notify.tla):
  eleven safety invariants — events are hints, stale identities never
  act, dirty buffers are never clobbered, scan completion never erases
  newer invalidations — with nine kept mutants each killed by exactly
  its named property, gated in the model lane.

## 0.34.0 — 2026-09-17

The architecture release: readonly rendering behind a narrow admitted
API, real draft recovery, a modal terminal, vim grammar in every input
field, a process UI protocol, and the first whole-core verification
lanes.

### Added

- **Modal terminal** (0065): the embedded terminal presents honestly as
  its own state — a distinct TERMINAL chip, every escape discoverable in
  `?` help (Esc stays with the child; Ctrl-\ Ctrl-N and Ctrl-W N enter
  inspection), a strop-owned palette (single `strop-core` theme seed
  configuring the emulator through a new native palette FFI), and
  `:terminal-refresh` to pull the latest output into the pinned
  inspection view. Motions, visual yank and search work over terminal
  text like any buffer.
- **Real dirty/scratch draft recovery** (0056 AR04): unsaved changes
  checkpoint continuously to a private, bounded, atomically-published
  store — coherent multi-document cohorts, never half-mixed, whole
  records demoted rather than truncated. `:recover` lists checkpoints
  with origin, time/revision and conflict state and restores into a
  checked draft without touching disk, recreating deleted targets or
  re-granting remote authority; remote drafts persist only with
  explicit consent. Crash, kill and power-loss keep the last completed
  checkpoint.

- **Non-graphical UI protocol, `strop --ui-stdio` backend and Rust
  driver** (0056 AR09/AR10): a bounded, versioned process protocol for
  frontends without a terminal. Content-Length-framed envelopes (the
  LSP byte convention, distinct envelopes) carry a
  version/build/capability handshake keyed by backend incarnation;
  admitted actions reuse the engine's exact admitted input surface (no
  parallel command table); semantic views publish as snapshots/deltas
  keyed by incarnation + view generation + pane document revisions; a
  dropped delta poisons the client until an explicit resync ships a
  complete snapshot; stale-generation, wrong-incarnation, oversized and
  malformed traffic earn typed refusals/errors, never a panic or silent
  divergence; OSC52 clipboard writes cross as host effect
  request/result; shutdown is authorized and orderly. The
  `strop-ui-protocol` crate ships the pure client state machine plus a
  stdio driver whose deterministic schedules barrier on
  acknowledgements, generations and named view states — closure tests
  spawn the real binary over pipes (the WSL stdio lane) and pin
  open/edit/undo/search/save/terminal parity with the headless driver.


### Improved

- **Pure render cutover** (0056 AR01/AR03): painting is now a readonly
  query over the engine. Hunk refresh, visible-window analysis/preview
  admission and viewport/caret adjustment moved out of the renderer into
  `Editor::prepare_view`, an admitted engine update keyed by an explicit
  terminal-cell geometry and a stamp over view-relevant state — an
  unchanged repaint admits zero worker tickets and touches no viewport.
  The engine publishes a prepared view (per-pane windows keyed by
  document revision and view generation, with declared
  complete/partial/loading/stale/error bounds) that the TUI borrows; no
  whole-editor clones. Picker card/pane/gutter geometry lives in the
  engine as plain cell arithmetic, pinned cell-for-cell against the
  historical layout.
- **Input fields speak the real vim grammar** (0003 §2): picker
  query/replace fields and the `: / ? |` line are backed by persistent
  one-line buffers whose normal mode resolves through the same
  `strop_grammar::resolve` as the document — `dw`/`db`/`de`/`cw`/`dfx`/
  `2dw`/`diw` work in every field, a completed operator reranks exactly
  once, pure motions never do, and unsupported keys refuse with a
  message instead of vanishing.
- **One narrow admitted engine API** (0056 AR02): `Editor` no longer has
  public fields — the frontend boundary is one module of readonly
  borrowed queries and admitted writers. Paint cannot mutate anything;
  document/selection/pane mutation is engine-internal.
- **Bounded event and LSP transport** (0056 AR06): the event channel and
  LSP wire queue have real byte/count bounds. Semantic events (input,
  paste, outcomes) are never dropped or reordered — admission refuses
  visibly instead; wake hints coalesce legally; superseded unsent
  LSP snapshots coalesce only when no request barrier needs them;
  shutdown drains without hangs.
- **Container execution tells the truth** (0056 AR07): exec requests pin
  the selected engine context, cwd, principal and container incarnation
  — a recycled container never receives a stale request. A supervised
  lease reaps the whole session's descendants on close or client death;
  missing programs and shim toolchains are typed diagnostics.
- **`:explain` names real owners** (0056 AR08/AR14): readonly buffers
  carry typed reasons (filesystem, remote capability, command,
  recovery, terminal…) instead of a generic hint, config shows the
  winning layer per knob, and one privacy classifier now governs
  capture/persistence across local, SSH and container targets.
- **Identities refuse to wrap** (0056 AR13): arena document identities
  check exhaustion instead of incrementing blindly — a slot at the
  generation limit retires forever, so a stale id can never alias a new
  document.
- **Installs and updates are one verified transaction** (0056 AR11/12):
  install.sh and the updater share staged, sha256-verified, atomic
  publishing (interruption preserves the old binary); channel identity
  comes from an installation receipt, never path guessing; releases
  generate a single catalog that installer, updater and site consume.
- **Build inputs are pinned** (0056 AR15): every Docker base image is
  digest-pinned multi-arch, with the bump procedure documented.

### Fixed

- **Preview caches could survive a rename through a symlinked path**
  (0056 AR05): purges now cover the operation's logical spellings, not
  only resolved ones.

### Verification

- The 0057 whole-core assurance programme opened: a machine-readable
  boundary/claim inventory with hash-pinned evidence and candidate
  freeze tooling guards the tree in CI (VF01); a pinned TLAPS lane
  proves the search lifecycle's safety invariants inductively — with the
  kept mutant failing proof on exactly its own steps — and the 0045
  batch-composition obligation is now proved in production editmap.rs
  (Verus); new Verus kernels verify mutation authority, projection
  admission, recovery cohort, UI freshness and ID-exhaustion decisions
  the production guards call; admission-freshness trace correspondence
  replays the protocol model through the real handlers; new gated TLA+
  models cover terminal and install domains with kept mutants and
  witnesses (VF02–VF04, VF12, VF16–VF18 partial — the recovery and
  LSP-wire models exist but are not gate-chained yet: state-space
  calibration resumes in 0.35.0).

## 0.33.0 — 2026-09-16

One canonical query language across every search surface, automatic
workspace symbols, per-pane scrollbars with a Git overview, and the
optional cursor fade.

### Added

- **One typed Boolean query grammar everywhere**: standalone `AND`/`OR`/
  `NOT` (balanced-paren grouping, NOT > AND > OR, juxtaposition is an
  implicit AND), `kind:`/`repo:` qualifiers decided exactly from the
  syntax-fallback index and project catalog, and three-valued admission
  that never drops a line on undecidable evidence. Files, Search,
  Replace, the Directory filter and both symbol pickers share the one
  parser; operator-free queries behave byte-identically to before.
- **Workspace symbols without ceremony** (`Space S`): open a parent
  directory and every declaration is listed through the bounded
  syntax-fallback index — nested repositories, worktrees and marker
  projects discovered automatically, no repository list to configure.
  Eligible unopened projects warm their language servers behind the
  picker (at most four in flight) and merge server symbols into the same
  list; per-project status rows name missing or blocked server
  configuration (`cold`, `no srv`, `trust`, `no exec`) instead of
  leaving silence, and Enter on a status row opens the project.
- **Per-pane scrollbars**: every editor and terminal pane reserves its
  rightmost column for a quiet track carrying the fractional viewport
  thumb and the document's added/changed/deleted Git spans; terminal
  panes show position over their bounded history.
- **Optional cursor fade**: the Normal-mode block cursor fades back in
  over 160 ms after focus returns or a large jump (`cursor_fade =
  false` in config.toml disables it wholesale).
- **Stored-query syntax versioning**: persisted queries carry an
  explicit syntax version with typed rejection of unknown versions and a
  fixed-point v1→v2 migration that keeps previously-literal operator
  words and qualifiers literal.

### Improved

- **Replacement through the Boolean grammar**: With/Review decides one
  identifiable target by NOT-parity and re-checks every span, so foreign
  or stale provider spans never edit.
- **Symbol pickers filter with the real query**: document and workspace
  symbols narrow by content and `kind:` through the same admission as
  search; only bare content text ever reaches language servers, and
  replies are filtered locally before merging.

### Fixed

- **Query-wide options no longer leak into Boolean branches**:
  `case:`/`hidden:`/`ignored:` inside an operator expression used to
  become inert atoms that silently broadened `OR` admission; they now
  live only as query-wide options and canonical formatting places them
  in a leading preamble.
- **Wildcard globs match unanchored stars correctly**: `*.rs` no longer
  misses `a/src/x.rs` (found by the differential reference interpreter).

### Verification

- The search lifecycle is modeled in TLA+ with a kept mutant the model
  checker kills on exactly the named invariants; the publication
  boundary's guards are a Verus-verified kernel the production handlers
  call, with model traces replayed through the real admission paths; and
  the end-to-end mixed-directory fixture now covers worktrees, dirty
  sources, cancellation, supersede, Unicode locations and remote
  namespace isolation.

## 0.32.4 — 2026-09-14

Captures of terminal sessions cost a third of 0.32.3's bytes.

### Improved

- **Repeating rows travel once per frame**: rows that recur anywhere in a
  terminal frame serialize into a first-appearance dictionary and are
  referenced by index runs; unique rows stay inline, so varied content
  pays nothing. A flooded frame collapses to its few distinct rows and
  repeated positions decode back to one shared row — the same session
  that recorded ~2.4 MB now records ~0.7 MB, complete and replayable,
  and slow-runner drains halve. Traces from every earlier version still
  decode.

## 0.32.3 — 2026-09-14

Captures of terminal sessions cost a tenth of the bytes.

### Improved

- **Terminal frames and per-action checks stopped shipping padding and
  duplicate text**: each row's trailing default-styled space padding is
  re-derived from the frame's geometry on decode, and observation checks
  witness document text by SHA-256 digest plus its true byte length
  instead of serializing the whole buffer every action (the startup seed
  still carries full text). The same flooded-terminal session that
  recorded ~20 MB now records ~2.4 MB, still complete and replayable —
  cheaper captures, faster drains on slow runners. Traces written by
  earlier versions still replay.

## 0.32.2 — 2026-09-14

Forensic captures survive real terminal sessions.

### Fixed

- **A flooded terminal no longer fails the editor's exit** (`:qa` after
  sustained output exited 1 with `incomplete trace`): three stacked capture
  bugs, each fixed at its source. Terminal frames now serialize as cell runs
  with the projection derived on decode, so a full-history frame costs its
  content size instead of ~180 MB; mutation, history, document and paste
  records carry bounded, explicitly-marked text excerpts beside true byte
  counts, so opening a large buffer can no longer degrade the whole capture;
  and an honestly-degraded capture (value or budget cap) is reported by the
  file's terminal marker instead of failing the process exit — writer I/O
  failures remain fatal. The opt-in capture byte bound rose to 512 MB to
  match what consented interactive terminal sessions legitimately record.
  Captures written by earlier versions still replay; the sustained-output
  test now asserts the trace stays complete and replays execution-free.

## 0.32.1 — 2026-09-14

Picker previews and terminal navigation, from first real-use feedback.

### Fixed

- **Picker previews never loaded** (find-file stuck on `loading…`, grep and
  symbols without syntax highlighting): the readonly-rendering split left the
  preview's bounded read and syntax analysis with no admission site — paint
  only reads caches. Frame preparation now admits both with exactly the window
  paint will query, restoring content, line numbers, the ▶ hit marker and
  syntax colors across all workspace pickers.

### Added

- **`Ctrl-W` is an editor window prefix inside terminal input** (Vim's
  documented `t_CTRL-W` grammar): `h/j/k/l/w` (and arrows) move or cycle panes,
  `N` enters the pinned-snapshot inspection (same as `Ctrl-\ Ctrl-N`), and
  `.` delivers the literal byte to the child. Any other follow-up passes
  through unchanged, and the message line hints the grammar while the prefix
  is open.
- **Terminals are real switchable buffers**: the buffers picker lists them
  with Vim's `!` job badge and their live phase (`terminal #N · dir ·
  running`), jump rows use the same truthful labels, and entering a terminal
  records a jump so `Ctrl-O` returns to your editing position.

## 0.32.0 — 2026-09-13

Embedded local terminals, full-screen pickers with wider previews, and a
folder-view refresh (plans 0054/0055 TUI milestones; all GUI work remains
deferred).

### Added

- **Local terminals** (`:terminal`): a real PTY-backed shell in the editor
  (`strop-terminal`, pinned static Ghostty VT engine; source builds require
  explicitly installed Zig 0.16.0 — prebuilt users need neither). Terminal
  input keeps Esc/Ctrl-C/Ctrl-R/Alt/F-key meanings for the child; Ctrl-\\ Ctrl-N
  (legacy terminals may spell it Ctrl-4) enters editor Normal inspection over a
  pinned read-only text snapshot; i/a follow the live cursor again. An exited
  session stays readable and never restarts implicitly.
- `:terminal COMMAND`, directory **Terminal here**, `:terminal-local` for an
  explicit local shell from SSH/container contexts (interactive execution is
  refused there, never silently redirected), `:terminal-stop`, and
  `:terminal-paste`/`:terminal-paste-cancel` for held multiline/control paste
  consent. `:qa` refuses live sessions and `:qa!` stops and drains them.
- Terminal buffers are real read-only buffers: normal motions, `/` search,
  selection and yank; splits mirror the live cell grid while one focused view
  owns PTY geometry. Background descendants are reaped (pidfd-supervised on
  Linux); deliberately detached processes are explicitly out of scope.
- Terminal privacy: content is excluded from traces even with `--log-content`.
  Entering a terminal records an opaque marker and downgrades the capture to
  metadata-only; replay refuses the omitted history. `--log-terminal-content`
  is the separate explicit consent, visibly marked REC. Full `--replay`
  reproduces terminal sessions with no PTY/process/clipboard/network effects;
  input-only extraction refuses terminal traces honestly.
- Keyboard capability advertisement is captured per session; legacy frontends
  get a truthful legacy profile and the child's kitty-protocol queries are
  masked to it (no fabricated enhanced keys, focus reporting follows mode 1004).
- `input` headless directive for complete physical key/text/paste events with
  modifiers and repeat/release information; `keys` now accepts chords
  (`<a-x>`, `<f5>`) and physical facts are preserved until the engine selects
  the input owner.

### Changed

- Folder views align human-readable sizes and permissions behind full filenames.
  A quieter breadcrumb header, restrained type accents and full-width cursor/mark
  bands make the listing easier to scan without changing native entry identity.
- Folder marks have visible gutter indicators. Empty folders and filtered-empty
  listings show an explicit state instead of file-buffer filler rows; parent rows
  expose the existing open/actions affordances.
- Find File, Symbols and Search share one stable near-full-frame workspace
  instead of a smaller floating card. The file preview gets the wider share
  (grep 60/40, files/symbols 55/45), so source evidence reads comfortably
  next to the decision list. Transient pickers keep the floating card.
- Picker previews keep the rootle-style line gutter (▶ marker on the focused
  line, right-aligned numbers, `│` divider) across files, grep and symbols;
  the marker now reads accent+bold on the selection band.
- Rendering is readonly (0056 AR01 core): an idempotent preparation step owns
  every paint-path admission and viewport adjustment behind a state/geometry
  stamp; repeated paints allocate no worker tickets and painting itself is a
  pure `&Editor` query.

## 0.31.1 — 2026-09-13

One filesystem workspace: browse, edit names, review operations (0054).

The 0.31.0 tag was not published: its hosted release gate caught a
scheduler-dependent trace-capture failure. This release includes the correction
without moving the existing tag.

### Added

- One namespace-aware Directory buffer for local, SSH and read-only container
  browsing, with current-file reveal, native-name completion, filtering and preview.
- Checked filesystem creation, rename/move, stored/buffer copy, local Trash and
  explicit permanent removal. Missing parents are reviewed separately; occupied
  destinations are never silently replaced.
- Modal filename drafts use ordinary edits, yank/paste and undo without touching
  disk. Review and Apply share the explicit filesystem-operation planner.
- Filesystem receipts retain committed, cancelled, partial and unconfirmed
  outcomes independently of their views, with verification and checked recovery.
- Directory **Search here** (`:fs search` / `Space a`) captures a local or SSH
  namespace/root without changing cwd. Capable SSH hosts run read-only `rg`
  through supervised argv transport; source previews, opening and collection
  loading preserve endpoint and native filename identity.
- Search source previews have absolute line-number gutters and focused-hit
  markers. SSH Search explicitly disables With/Review.

### Fixed

- Trace admission uses the capture's byte/event budgets rather than a 64-record
  scheduling window. Valid bursts survive a delayed writer without blocking
  input; real capture limits and writer failures still produce incomplete traces.
- Filesystem operations explicitly unlock cooperative name locks when they end.
  A concurrent process fork can no longer retain a completed operation's lock
  through an inherited descriptor and spuriously refuse the next batch step.
- Search grouping, exclusions, preview caches and tab-width lookup distinguish
  local files and different SSH hosts even when native paths are identical.
- Invalid rg records, escaped paths, unsupported source text and oversized
  records fail explicitly instead of disappearing from the result set.
- Filename-review cancellation returns directly to the intact draft. Browsing
  or refreshing its directory preserves edited names, undo history and provenance.
- Directory selections follow confirmed renames through re-sorting and name
  reuse. Stale path completions and transferred LSP navigation cannot restore old
  bindings; deferred format-and-save work blocks conflicting relocation.
- Native Ex open operands remain local outside Directory buffers. Directory
  operands and completion share the captured directory namespace.
- Search bounds decoded batches, source enumeration, total result rows and
  retained row data; a small rg record cannot amplify into an unbounded batch.
- Local save/save-as and filesystem mutations serialize in both directions,
  including unresolved symlinked-parent destinations.
- Move verification and recovery require an owned post-publication version;
  pathname occupancy or a reused inode cannot authorize recovery.
- Empty-directory removal can retire validated, quiescent protocol locks without
  splitting active lock domains. Cancellation retains confirmed cleanup counts.
- Admitted effects keep their actual receipts through cancellation and cleanup
  failures; uncertain Trash publication retains its recovery metadata.
- Remote source identity stays with the filename under modeline width pressure,
  rather than disappearing with optional Git context.

## 0.30.0 — 2026-09-12

One Search workspace, replacement on demand (0053).

### Changed

- `Space /` and `Space R` enter one retained Search investigation. `Ctrl-R`
  shows/hides With without relaunching search or discarding drafts, field carets,
  modal state, selection, scope or inclusion decisions.
- One large responsive card, common source/delta rows, visible workset counts,
  filename/parent identity and distinct source-preview background in both modes.
  Tiny terminals prioritize the active field and preserve the result viewport.
- Find Enter opens the selected source; With Enter prepares an owned background
  review. Apply edits real buffers; Save remains explicit for every target.
- `Ctrl-X` and `Ctrl-D` curate one workset shared by Collect and Review.
  Same-query re-entry restores only exact witnesses and reports lost decisions.
- Query, replacement/workset and review generations are independent. Late review
  completions cannot retarget or steal newer focus; changed sources are refused.
- Full replay semantics advance for the new keyboard and owned-review contract.

### Fixed

- Stale Search hits cannot open or collect unrelated current source coordinates.
- Review preparation coalesces canonical aliases, retains dirty-buffer authority
  and reports read-only, stale and unavailable sources alongside exact diffs.
- Long captured roots cannot overwrite Search error headlines.
- Container integration gates include the Docker client and fail, rather than
  silently skip, when an explicitly required engine is unavailable.

## 0.29.0 — 2026-09-12

Whole-editor polish and one query language (0051).

### Added

- Shared `language:`, `path:`, `glob:`, `text:`, `regex:`, visibility and case
  qualifiers across file finding, grep and replacement. Filter-only file queries
  work; invalid/incomplete queries cannot silently broaden a search or apply edits.
- Parser-driven highlighting and Ctrl-Space query suggestions, shared modal field
  geometry, and separate visible hidden/ignored controls. Unignored dotfiles are
  included by default; repository internals remain excluded.
- Source-specific indentation controls (`:tab-size`, numeric/Auto forms and
  `:indent-style`) with conservative detection and explicit provenance.
- Passive source-aware delimiter highlighting through the shared cancellable
  resolver, including collection projection and stale-result rejection.
- Explicit replacement review, Apply and Save stages. `:save-change` opens an
  owned per-file persistence receipt; open and previously unopened files behave alike.

### Changed

- Collection edits publish to sources and other views while typing, with source
  syntax, context expansion, independent match counts and ordinary Insert grouping.
- Temporary outputs and jump history share complete, journal-remapped view records.
  Modelines identify the effective input owner; split identity, source settings,
  Unicode clipping and full logical-row selection share display-cell geometry.
- Replacement rows and review buffers use source identities and exact diff roles.
  Shell output preserves command/cwd, both streams and the completion/failure stage.
- Ranking coalesces updates while one snapshot is in flight. The 100k-result probe
  fell from roughly 2 GB peak live heap to 51 MB, rather than queueing a snapshot for every stream batch.
- Source-to-view publication uses exact journal edits, preserving collection
  carets, marks and jump history through undo and structural source refreshes.
- Oversized collection, renderer, LSP and regression modules are split by responsibility.

### Fixed

- Dirty source previews refresh on picker re-entry; cancelled/failed reads are
  retryable without relabeling old content as a new source.
- Replacement checks complete line witnesses, including regex context and empty
  matches. Edited review buffers cannot apply a hidden older proposal.
- Collection save/close tracks admitted source writes, including remote receipts;
  unrelated completions, failures and newer edits cannot close the view.
- Grouped collection history preflights every source's authority and revision capacity.
  Formatter warnings survive persistence, and stale formatting cannot save newer edits.
- Late hover replies cannot consume typing; query diagnostics remain visible without
  overlapping titles or advertising controls that the active field does not own.

Migration: old `-t`/`-g` picker syntax is now ordinary literal text; use the named
qualifiers and `:help query`. In-buffer Vim search is unchanged. Replacement values
remain literal, including `$1`. Older unversioned semantic captures refuse replay.

## 0.28.0 — 2026-09-11

Picker visual polish (0050) and the multibuffer's missing paint.

### Added — picker rows rebuilt per kind (0050)

- **Symbols**: fixed-width quiet kind chips (all names share one left
  edge across `fn`/`field`/`variant`), container in the secondary role,
  location right-aligned. Four quiet kind families (callables/types/
  data/modules); chips are passive type info, never bright buttons.
- **Files**: basename first and bright, the parent path secondary at the
  right edge, middle-elided without dropping the disambiguator; query
  matches emphasize in whichever field they hit.
- **Grep**: two-line hits — filename + directory, then a code window
  built around the REAL `rg` submatch (never the first 80 chars of the
  line), with the match amber/bold. Line numbers in the secondary role.
- **Selection is one band**: the whole allocated row — marker, fields,
  blanks — carries the selection background; query evidence survives on
  top of it.
- **Honest counts and states**: filtered lists show `visible / total`;
  an empty filter explains itself (`No symbols match “zzz”` + the way
  out); errors stay actionable.
- **Responsive layout**: the decision list takes ~60% (65% for grep) of
  the card; narrow terminals stack a short preview below instead of two
  slivers; the scrollbar column is reserved before text budgets and
  never overwrites evidence. Preview headers identify `file:line` first.

### Added — multibuffer paint (0049 §6 remainder)

- **Syntax highlighting in excerpts**: body rows project the source
  document's own analysis spans into the view — never a synthetic
  combined parse.
- **Query hits paint in excerpt bodies** (amber/bold), sourced from the
  picker's real submatch geometry; LSP/symbol navigation payloads never
  fabricate a one-byte match.
- **Focused card**: the caret's card brightens its border and path.
- **`]f` / `[f`** walk file cards (next/previous), recorded in the
  jumplist.

The picker renderer split into `render/picker/{mod,rows,preview}.rs` by
responsibility (0050 §9).
## 0.27.0 — 2026-09-11

The multibuffer gets its presentation (0049 §6), and picker rows gain
structure coloring.

### Added

- **Collection cards**: one rounded card per source file — top border
  with the path in accent, language and modified badges, excerpt bodies
  guttering their SOURCE line numbers, a `⋮ N source lines omitted` gap
  row between disjoint excerpts of one file, and a full-width bottom
  border. Cards present in path order. The title row reports matches,
  files and dirty sources. Chrome rows are typed, addressable and
  protected (edits refuse and the view refreshes) — structure is data
  (`CollectionRow`), never parsed back from text.
- **Picker locator dimming**: file rows dim the directory portion and
  keep the name bright; grep/jump/remote hits dim the `path:line`
  locator — computed from payload fields, not text parsing.

## 0.26.0 — 2026-09-11

### Fixed

- `gb`/`gB` work in Visual mode: occurrence seeding enters Visual, so
  the repeat key must dispatch there — the visual walker now runs
  visual-section Leaf rows (with the path replayed into the grammar on
  fall-through, so `gg` & friends parse whole), and keymap rows declare
  their modes (`sections`), letting one binding live in both.

### Added

- The symbol picker renders a colored kind chip before each row
  (`fn`, `struct`, `enum`, `mod`, …) — the icon column without an icon
  font. Rows slim to name · container · line.

## 0.25.0 — 2026-09-11

The multibuffer becomes trustworthy (0049 §§5–8 core): collections undo,
redo, save, navigate and never show stale text — plus occurrence
selection, reviewable changes, indent inference and format-on-save.

### Added

- **Occurrence selection** (0049 §7): `gb` selects the word under the
  caret, then the next occurrence per press (wraps once, exhaustion
  named); `gB` selects all. A visual selection seeds its literal text.
  `:select-next|:select-all|:select-skip|:select-pop` for help and
  completion. Selections are real anchor/head ranges through motions,
  `c`/`d`/`y`, insert and undo — one edit group per action. In a
  collection, only editable excerpt bodies can match or seed.
- **Reviewable changes** (0049 §8): multi-file rename/code-action plans
  open a real-buffer diff review first — per-file unified diffs, named
  refusals, pinned base revisions. `:apply-change` applies exactly what
  was shown (a source edited since is refused by name; nothing is
  recomputed silently), `:cancel-change` discards. Single-document plans
  keep applying directly. The review buffer stays as the receipt.
- **Indent inference and style config** — `indent_style = "spaces"|"tabs"`,
  `indent_detect = true` (per-document detection from content on open),
  `tab_size` as the fallback width. Tab in insert mode now inserts the
  document's indent unit; `>>`/`<<`, auto-indent, guides, display width
  and the LSP format request all follow the document.
- **Format on save** (helix parity): `auto_format = true` formats through
  the language server before a plain `:w`; a formatter failure or
  refusal never blocks the write. Local documents.

### Fixed — the multibuffer correctness contract (0049 §5)

- A relative startup path no longer drops collection hits — excerpt
  identity uses the owner-aware `matches_target`/`file_identity` rule
  like ordinary open dedup.
- Plain `u`/`Ctrl-R` in a collection undo/redo the collection's own edit
  group across its actual sources (scoped receipts; the global
  `:undo-change` tail is not consulted). Preflight refuses by name when
  a source moved on; the receipt is never consumed on refusal. Redo
  preflights history depth — a monotonic revision cannot name an undone
  position.
- Every source edit — pane, undo/redo, LSP, reload — refreshes dependent
  collection views immediately (single-excerpt splice, full re-render at
  span edges), preserving the logical caret; unsynced user input is
  never regenerated away. No stale text survives an acknowledged undo.
- `:w` in a collection saves the dirty sources through their own save
  paths with per-file outcomes; `:w PATH` refuses (the view is not a
  file); `:wq` closes only after every scoped save confirms; `:q` closes
  the view with the sources and their edits intact. The false "q
  closes" title is gone — macros are intact.
- `g<Space>`, Enter on a header row, and `:collection source` open the
  full source at the caret — the live document, unsaved edits included —
  recording the jump so `Ctrl-O` returns to the collection context.
- Collection background source loading no longer stalls: parallel loads
  no longer supersede each other, and a background open never steals
  focus from the pristine scratch.
- The 2,000-excerpt sync stall: line diffs trim common prefix/suffix
  first; the quadratic LCS only ever sees the changed middle.
- Collection views present source line numbers in the gutter, accent
  chrome on title/header rows, and a real provenance name in the
  modeline — never `[scratch]`. (Full per-source syntax projection and
  boxed cards remain on the roadmap.)
## 0.24.0 — 2026-09-10

External-header LSP continuity (0049 §4): a definition jump out of the
working tree keeps its language service.

### Fixed

- `gd` from a project file into a library/system header (e.g.
  `vector.hpp`) no longer loses the language server: the jump carries
  the replying server's context as a routing hint, `didOpen` follows
  through it, and the next `gd` inside the header answers. Verified
  against real clangd: extensionless `vector` opens with
  `languageId: cpp`.
- Extensionless and ambiguous C/C++ headers (`.h`) inherit the
  navigation's language instead of falling to plaintext or C.
- The same external header reached from two projects keeps the first
  navigation's context — no silent compile-context switch.
- A manually opened file no server covers gets a truthful route ("no
  language context for this file — reach it via gd from a served file,
  or add its root to languages.toml") instead of install advice; the
  install hint is reserved for languages with no server at all.
- Namespaces never cross: a remote jump context never binds a local
  document, and server death drops both bindings and carried contexts.

## 0.23.0 — 2026-09-10

Escape is preserved at the terminal boundary (0048), and navigation
state becomes visible (0047): document symbols, the jumplist as a
picker, and mark cards that show the marks.

### Fixed

- **Escape could be lost on legacy terminals.** Pressing Esc and typing
  immediately coalesced into one byte batch that crossterm decodes as
  Alt+key, and strop dropped the Alt bit — the mode never left Insert
  and the letters landed in the buffer. The terminal adapter now treats
  Alt as an Escape prefix consistently (strop has no Alt bindings):
  Escape, then the base key, in FIFO order. Capable terminals are
  additionally asked for unambiguous Escape encoding (kitty keyboard
  protocol `DISAMBIGUATE_ESCAPE_CODES`, popped idempotently on exit),
  and the CSI-u Control aliases (Ctrl-[/I/M) keep their legacy meanings.
  Verified on a real PTY: coalesced `ESC hkl` saves the typed text with
  the letters as Normal-mode motions.
- Code-action and symbol pickers whose items arrive after the initial
  ranking now re-rank — the list no longer renders empty until the
  first keystroke.
- Grep and symbol hits from a picker now record a jumplist entry
  (quickfix jumps enter the jumplist in vim), so `Ctrl-O` returns to
  where the picker was accepted — remote hits included.

### Added

- **Document symbols** (0047 §1): `Space s` or `:symbols` opens the
  current file's symbols as a streaming picker — flat rows with the
  container path, kind and line; fuzzy-matches against the container.
  Both LSP reply shapes (hierarchical and flat) flatten to the same
  rows. Works over `ssh://` through the workspace URI seam. `Space S`
  is reserved for workspace symbols.
- **Jumplist picker** (0047 §2): `Space j` or `:jumps` — vim `:jumps`
  as a menu: past newest-first, the current position marked, dead
  documents filtered; Enter jumps and records the spot for `Ctrl-O`.
- **Mark cards** (0047 §3): `m`, `'` and `` ` `` which-key cards label
  the absorb key as `a-z` and list the live marks with their landing
  lines — for the jump cards the list is the menu.

## 0.22.1 — 2026-09-10

Field-report fixes from a 0.21.0 review against real pyright and remote
hosts.

### Fixed

- pyright (and any server that discovers project config through the
  workspace) now sees it: `initialize` carries `workspaceFolders`
  alongside the deprecated `rootUri` — rootUri alone has been
  insufficient since LSP 3.6, so `pyrightconfig.json`'s `extraPaths` /
  `venvPath` never applied and every non-relative import failed.
- The languages.toml `[language-server.NAME.config]` block is no longer
  inert for servers that read settings the standard way: strop
  advertises `workspace.configuration` and answers
  `workspace/configuration` pulls from the block, section-scoped.
- The remote destinations picker keeps `Add a host…` visible under
  filtering (pinned row), and Enter on filter text that matched no
  listed destination carries the text into the address box as the
  draft — typed hostnames are no longer swallowed.
- `--log-content` traces now carry LSP frame bodies (`payload` on
  `lsp_message` events), so initialize params and diagnostics are
  readable in a capture instead of requiring a hand-rolled client.

## 0.22.0 — 2026-09-10

The engine extraction (0046): one `strop-engine`, the terminal as a consumer.

### Changed

- The full editor orchestration — documents, grammar dispatch, services,
  sessions, replay — lives in `strop-engine` with no Ratatui/Crossterm in
  its production dependency graph (verified with `cargo tree`). The binary
  keeps the physical terminal, cell rendering, CLI, bench and headless
  frame output. Zero behavior change: the whole suite (839 tests across 29
  suites), the nvim differential corpus, and the forensic replay oracle pass
  unchanged.
- Trace frame capture is injected at the composition root: the engine
  records logical observations; cell grids are the frontend's. A GUI can
  attach to the same engine later without terminal types — no GUI work is
  in this release.

### Added

- Collections v2 (unreleased under 0.21.x): multi-region write-back, async
  background loading of unopened sources, remote sources gated on 0040
  write permits.

## 0.21.0 — 2026-09-10

Containers become real workspaces (0037 DC1b), and directory listings scale.

### Added

- Language servers run inside attached containers: `:containers` → browse →
  open a file, and the server's LSP session rides `docker exec` stdio —
  no SSH daemon, no tools required inside (distroless-safe), no local-path
  fallback. Attach discovery uses XDG/embedded layers; in-container project
  layers join the trust gate when they're read.
- Git in containers: repository discovery (`rev-parse`) and context inside
  the container through the same bounded exec boundary; per-commit diffs
  inside containers refuse by name this round.
- Container directory listings stream: retention is direct-children only, so
  a 114 MiB image root lists instantly instead of refusing at the 16 MiB
  archive cap. `strop-core` gained the supervised streaming primitive
  (`stream_with`) behind it.

### Decided

- Container write policy: read-only. `docker cp` into a container is not an
  atomic conditional save; `:w`/`:w!`/`:wq` on container documents refuse
  with the policy named, never a local-path fallback.

## 0.20.1 — 2026-09-10

Interaction fixes from hands-on field reports, plus the verified kernel.

### Fixed

- A hover or blame card landing mid-insert no longer eats the next key:
  transient overlays dismiss AND forward in insert mode (the "Esc needs a
  second press" report). Elsewhere they consume as before.
- Syntax highlighting no longer blanks for a frame after each edit: the
  previous analysis frame serves the interim, spans clipped to the live text.

### Added

- `:qa` / `:qall` (`:qa!` to discard) quit the editor across all buffers;
  unsaved buffers refuse without the bang, per vim.
- The input dispatch is now a computed `InputOwner` (editor/dispatch.rs):
  owner priority and insert-mode policy are data, not if-chain order.

### Verified

- The anchor-mapping kernel (`strop-core/src/editmap.rs`, called by
  `editor/transact.rs` for every mark/cursor/selection remap) carries its
  proof in-tree: spec equivalence, monotonicity, in-bounds — verified by the
  checksum-pinned Verus image (`docker compose run --build --rm verify`,
  now a CI job). Proof work already paid: the no-overflow precondition and
  `start <= new_end` invariant are now explicit where they were implicit.

## 0.20.0 — 2026-09-10

Shared workspace identity, semantic editing, editable collections, and
existing-container browsing (plans 0042/0043/0044, 0037 DC1a).

### Added

- `strop-workspace` owns resource identity for every consumer: remote address
  forms moved out of the transport, one `Filesystem` namespace type, one
  `ResourceLocation`, and a checked `ContainerId`. The editor binds a
  workspace context per filesystem in use, with incarnation counters across
  reconnects.
- `:explain` renders the editor's actual decision records: workspace bindings,
  the current document's routing and LSP binding, server readiness and attach
  refusals with their actionable reasons, and effective configuration.
- Semantic editing through shared change plans: `:format`, `:rename NEW`,
  `Space a` code actions, and `:undo-change` grouped undo. One plan, one
  revision-checked gateway application, one receipt; unbound, stale or
  conflicting targets are named refusals. Verified against real
  rust-analyzer. `ChangePlan.tla` models the lifecycle with mutants killed
  and witnesses reached.
- Editable code collections (0044): `ctrl-o` in a references/diagnostics/grep
  picker opens the hits as one real buffer of source excerpts; editing an
  excerpt writes back to its source through the change-plan gateway. Headers
  are protected, boundary-crossing edits refuse, sources that moved on refuse
  by name.
- Existing containers (0037 DC1a): `:containers` attaches to a running local
  Docker container — no SSH daemon, no provisioning, no tools required inside
  (distroless works). Read-only listings and bounded file reads stream through
  supervised `docker cp`; restarts and same-name recreations are detected as
  stale identities. Detach never touches the container's lifecycle.
- WORD text objects: `ciW`/`diW`/`daW` and full nvim-faithful word-object
  semantics (punct runs, blank-run objects, around-blank rules), arbitrated
  by new differential cases against nvim.
- Trace schema 3: oversize forensic values chunk with digest and completeness
  checks; replay assembles them; metadata exports stay payload-free.
- Bench stress fixtures: 100k-result picker stream, 1 MiB line, large project
  replace, cancel/reopen, dropped stale results.

### Fixed

- Word objects are nvim-faithful where they previously deviated: `aw` includes
  trailing (or leading) blanks, `iw` on punctuation selects the punct run, and
  blank runs are selectable objects. One cursor-only divergence on a refused
  command is recorded in `KNOWN_DIVERGENCES` with its reason.

## 0.19.1 — 2026-09-09

Enterprise-remote fixes from the first RHEL/NFS field report.

### Fixed

- Bracketed paste now reaches picker and popup inputs (the `:remote` chooser,
  the connect-to-remote address field, replace fields): it edits the focused
  field instead of being silently dropped. Multi-line pastes are refused with
  a message; paste into the buffer and `:` line is unchanged.
- `:remote edit` and remote saves accept paths with symlinked ancestor
  directories (the NFS-mounted-home norm, e.g. `/home/user -> /home24/user`).
  Intermediate links are resolved component-wise under a bounded no-follow
  walk; a symlink as the final component, non-regular targets and hard links
  stay refused.
- Saving into an NFS directory no longer fails at cleanup: the stage handle is
  closed before unlink and a transient silly-rename ENOTEMPTY is retried, so a
  committed save reports committed and the staging directory is removed.
- Language servers whose startup sends `window/logMessage` (pyright does,
  unconditionally) are no longer killed as "unhandled notification". Server
  notifications a client need not handle are traced and ignored,
  `window/showMessage` reaches the status line, and attach failures now name
  the real reason (initialize refusal/timeout, protocol error, stderr)
  alongside the install hint.
- `strop ssh://host/path/file.txt:LINE` accepts the same `:LINE` suffix as
  local files; `--help` now points at the remote command surface (`:help`).

## 0.19.0 — 2026-09-09

Explicit remote editing and conflict-aware saving (plan 0040).

### Added

- `:remote edit` verifies a complete remote snapshot and grants per-document write
  authority. Existing insert/operators/undo and ordinary `:w`/`:wq` use that same
  buffer. Read-only remains the default, and no remote path becomes a local save.
- Owned remote saves with content/metadata conflict checks, stable cooperative locks,
  protected 0700 staging directories, atomic replacement and file/directory syncing.
  Modes, ownership, mtime and extended attributes are preserved or the save refuses.
- `:remote verify` reconciles unconfirmed outcomes without blind retry or rollback.
  Newer local edits remain dirty when an older snapshot finishes saving.
- Borrowed-chunk stdin delivery retains the SSH lifetime lease after upload; fixed
  helpers use the selected isolated Python interpreter, including configured and
  versioned-only installations.
- A bounded remote-save protocol model, deliberate faulty variants, progress and
  reachability witnesses, plus filesystem, ownership and real SSH acceptance oracles.

### Fixed

- Pending edit admission cannot enter follow mode, and a late grant rechecks the
  snapshot/follow state. Cancelling admission revokes even an already-queued grant.
- `:wq` carries its destination through save validation instead of silently ignoring
  it. Remote save-as is refused rather than overwriting the original remote file.
- Reopening an existing remote file preserves its edits. Successful explicit refresh
  restores clean read-only state; failed refresh does not strand an edited buffer.
- Normal-mode Escape requests remote cancellation; graceful shutdown retains accepted
  Save/Verify work. Forced close revokes the document's pending authority.

### Safety boundary

Locks coordinate remote-save protocol participants, not arbitrary external writers.
There is no universal CAS guarantee in the final comparison/rename window.
Symlinks, hard links, non-owned files, noncanonical path spellings and unsupported
metadata preservation refuse writable admission. Git mutations, directory mutations,
save-as, elevation and arbitrary remote commands remain outside this release.
Cancellation or loss after commit begins is unconfirmed until a receipt or explicit
verification establishes the durable current state.

## 0.18.0 — 2026-09-09

Remote browsing, responsive large-workspace editing, and broader static syntax
coverage (plans 0038/0039).

### Added

- `Space o` / `:remote` opens a host chooser with explicit connection, host entry,
  and privately remembered successful destinations. New hosts begin at the remote
  root; `:remote home` and `:remote root` remain explicit navigation actions.
- Remote directory rows show file kind, POSIX permissions and server-reported byte
  size. Missing attributes are visibly unknown, not confused with zero; parent
  navigation restores the selected child.
- Structural indentation rails follow real nesting transitions rather than
  marking every whitespace tab stop or continuation alignment column.
- Ten more detected languages: CMake, Markdown, Java, C#, Ruby, PHP, TOML, YAML,
  HTML and CSS. The binary now contains 23 detected languages and Markdown's
  additional inline grammar. Markdown emphasis, links and fenced languages, plus
  HTML script/style injections, share the native highlighter and palette.
- Discoverable headless directives, bounded `settle [MS]`, explicit `wait MS`,
  local/headless file locations, and documented remote-directory CLI usage.
- Explicit headless project trust and configured/versioned remote Python support.
  `STROP_REMOTE_PYTHON` selects an absolute remote interpreter; an invalid override
  fails rather than silently choosing another executable.

### Fixed

- File pickers no longer re-score, clone and sort the accumulated workspace on
  each source batch or keystroke. An owned ranking actor publishes immutable
  results; superseded queries cannot overwrite the current selection.
- Large grammar reads, syntax/injection parsing, search summaries, indentation
  analysis and long-line layout preparation run on persistent CPU owners.
  Accepted commands preserve typeahead, repeat and macro ordering through replay.
- Sparse grapheme checkpoints avoid repeated whole-prefix walks when navigating
  or typing near the end of a long line. LSP requests capture owned rope slices
  instead of materializing entire source lines.
- Git workers prepare diff text, row indexes, gutters, intra-line emphasis and
  commit file trees. Rendering and file stepping borrow those projections instead
  of reconstructing entire hunks or sidebars. Added-line emphasis uses its own
  byte coordinates, including unequal-length Unicode replacements.
- Remote home expansion decodes OpenSSH's documented NAME reply instead of
  expecting an extended-reply packet. Repositories without configured remotes
  retain valid Git context.
- Protocol builds pin the checksum-verified stable TLA+ release instead of a
  moving prerelease asset. Temporal fault checks verify the sole configured
  property and require a rejecting exit status; checker failures never count as
  successful fault detection.

### Scope

Remote files remain read-only in this release. Explicit writable admission and
conflict-aware atomic saving are the separately requested next release, behind
RW4's transport, metadata, cancellation and concurrency safety gate.

## 0.17.0 — 2026-09-08

Read-only SSH workspaces: bounded log following, directory buffers, remote language
services and native Git semantics (plan 0036).

### Added

- Byte ranges, bounded tails and follow mode through CLI and Ex commands. Partial
  windows identify their byte range; follow compares content overlap, observes
  same-size replacements and reports resets without guessing inode identity.
- Negotiated remote-home expansion and host/path completion without implicit
  authentication. Explicit `:remote connect`, `disconnect`, `clear` and `list`;
  per-endpoint pooled SFTP ownership, cancellation isolation and reconnect epochs.
- Real read-only remote directory buffers with entry/parent navigation, search and
  filtering.
- Owned remote process execution for Git and LSP, preserving native argv and cwd.
  Remote LSP diagnostics, hover, definition/references and source/header navigation;
  remote Git context, staged/unstaged diffs, log, blame, commit/file navigation and
  revision-pinned source links. No corresponding local path is opened or mutated.
- Connection/workspace/follow and remote-process model gates, with qualified
  progress, reachability witnesses and deliberately faulty variants. Release
  publication now requires the protocol gate as well as the platform builds.
- Remote commands and connection controls are discoverable in the searchable
  `:help` buffer.

### Fixed

- Remote refresh preserves line/column positions; EOF following does not drag marks
  and jump history to the new tail. Snapshot publication maps positions once through
  the shared mutation lease.
- Diagnostic/blame caches belong to a document incarnation and revision, not a path
  shared by different snapshots. Git surfaces retain their own repository context.
- Language-server trust and retirement use endpoint plus workspace root. Shutdown
  signals owned groups before reaping, including unresponsive servers.
- Live and replayed server attachment perform the same document-open transition,
  preserving diagnostics and the recorded native-call sequence.
- Historical diff permalinks use source coordinates, not display rows. Header/deleted
  rows refuse invalid locations; partial windows refuse full-file coordinates.
  Repository SSH aliases are evaluated on the machine that owns the repository.

### Scope

Remote content stays read-only. Writes, Git mutations, arbitrary remote shell jobs,
Dev Containers and additional transports remain prioritized roadmap work. SFTP
reading needs OpenSSH; remote Git/LSP also require a POSIX environment, `python3`
and their respective tools. Process cleanup is conditional on disconnect detection
and process-group membership, not a guarantee across partitions or escaped sessions.

## 0.16.0 — 2026-09-07

Trustworthy diagnostics and the first verified SSH log-reading milestone
(plans 0033/0034). The broader remote workspace work is tracked separately in 0036.

### Added

- `strop-remote`, an independent crate for validated remote identities and owned
  read-only SSH/SFTP transport. Open `ssh://[user@]host[:port]/absolute/path` from
  the CLI, `:e`, `:view` or a path-bearing split.
- Real remote buffers support existing search/navigation/selection/yank. Escape
  cancels a pending read; `:e!` refreshes a snapshot without losing split positions.
  Authentication uses existing OpenSSH configuration noninteractively, with strict
  host-key checking. Native Unix path bytes survive the wire; snapshots are bounded.
- `+LINE FILE` and local `FILE:LINE` CLI locations, with checked line numbers and
  `--` for literal colon-suffixed filenames.
- Bounded SFTP/lifecycle TLA+ models, fairness-qualified progress checks,
  non-vacuity witnesses and deliberate fault variants, tied to Rust and real SSH
  interoperability checks. This is not an unbounded proof of the implementation.

### Fixed

- Permalinks retain full hosts, schemes, ports and nested repository paths.
  OpenSSH evaluates aliases (including dotted aliases); unresolved failures cannot
  copy guessed URLs. Native source paths remain separate from display labels.
- Malformed language configuration reaches both modeline and structured trace.
  Missing executables report their command and a useful installation/configuration
  hint; startup no longer leaves orphaned version-probe processes.
- Invalid completed normal input no longer disappears into pending state.
  First-nonblank insert retains one command identity for macro/repeat behavior.
- Closing the last read-only surface no longer reads a dead current document.
- Full replay preserves remote provenance rather than decoding an SSH URI as a
  legacy local path. Release publication follows actual workspace dependencies.

## 0.15.1 — 2026-09-07

Modeline and Git-surface polish, separately from the 0.15.0 correctness release
(plan 0032).

### Changed

- A quieter, segmented modeline with workspace-relative directory context,
  prominent filenames and display-cell-aware priorities. Long paths no longer
  crowd out live preview/status or position; the last content line reads 100%.
- Historical Git views identify their commit and actual file, not today's branch.
  Commit subjects carry the emphasis, author/age metadata is quieter, and the
  current log/file row has a restrained highlight below search/selection overlays.
- Diff headers distinguish old/new ranges; the sidebar has clearer hierarchy,
  stronger current-file/focus cues and grapheme-safe label clipping.
- Sidebar structure is built once per pane render. Geometry measurements do not
  build trees, and native file indices replace lossy display-string lookups.

### Fixed

- Git changed-file paths use NUL-delimited native records, including Unicode,
  non-UTF-8 Unix names and rename destinations. Binary-file rows remain visible.
- Commit deltas treat their path as a literal filename, not a glob. Native
  selection survives identical lossy labels; control-bearing filenames remain
  one printable buffer row while navigation retains the real path.
- Completed Git dives no longer leave a stale loading status, and admission
  failures cannot be overwritten by that status.
- Headless frame text skips cells covered by wide glyphs instead of printing
  stale hidden characters or duplicate glyphs from TestBackend.

### Verification

- In the 240-file review fixture, median traced debug-frame rendering fell from
  106.9 ms to 5.8 ms (12 frames, same workstation). This is measured fixture
  behavior, not a portable timing guarantee.
- Layout, native-path navigation, control/Unicode labels and frame-text round trips
  have behavioral regressions; grammar and keybindings remain unchanged.

## 0.15.0 — 2026-09-07

The complete P1/P2 correctness roadmap (0031).

### Fixed

- LSP replies carry their initiating request, server, document incarnation,
  revision and negotiated encoding. Reordered replies and revision zero cannot
  bypass ownership checks; closing and reopening a file starts a fresh lifecycle.
- Session and trust updates use private exclusive staging and atomic replacement.
  Failures preserve the old snapshot and are reported. Native filenames round-trip
  without opening a lossy Unicode alias; ambiguous legacy paths are rejected.
- Counted incremental searches retain every cursor's original selection and view.
  Prompt edits, acceptance and cancellation share one reducer. Block selection,
  yank and paste use configured tab/display-cell geometry; edits preserve CRLF.
- Search uses a bounded Vim-magic regex dialect with explicit unsupported-syntax
  errors and actual match ranges. Unicode collections retain complete ranges.
- File opens, saves, session persistence and native Git work run off input dispatch.
  Delayed results cannot steal focus, overwrite newer edits or mark them saved.
  Each pane keeps its own horizontal display-cell viewport and aligned overlays.
- Every worker result is owned and terminal, including failure, panic and
  cancellation. Failed or cancelled previews no longer masquerade as empty files
  or perpetually loading content. Git index mutations are serialized.
- Hunk discard replaces the matching full old/new extent without duplicating context.
  File saves retain cursor placement while unrelated anchors follow the edit journal.

### Added

- `--replay TRACE` reconstructs a complete full-content capture and injects recorded
  service events without repeating filesystem reads, shell commands or LSP traffic.
  Logical state and run-length-encoded terminal cell/style observations must agree.
- `--export-metadata TRACE` emits only event categories and sequence numbers:
  no keys, paths, content, commands, messages or arbitrary payloads. It is explicitly
  not replayable. Capture caps produce a visible terminal/incomplete marker.
- Stateful transaction/service oracles generate, shrink and replay failing recipes;
  the protocol gate checks the clean model and its deliberately stale-delivery mutant.

### Changed

- Rope/history mutation is sealed behind validated transactions with pre-edit
  coordinates, typed revision checks and whole-batch overlap validation.
- Diagnostic severity, byte/line/display/server coordinates, request identities
  and register shape use named domains at the boundaries.
- Command-table lookup is compiled once. Query parsing/emission, Git job types,
  test delivery helpers and conformance streams are split by responsibility.
- Changed async regressions receive terminal events instead of sleeping or sharing
  fixed `/tmp` files. Fixture-only drain paths are absent from production builds.

## 0.14.1 — 2026-09-07

Search/terminal correctness, diagnostic session traces, and a safety review
(plans 0027–0030).

The 0.14.0 tag stopped before publication: the strengthened macOS verification
correctly ran but its allowlist omitted Apple's system zlib. This release accepts
that system library while still rejecting non-system dependencies; tags were not
moved. All application changes below are included in 0.14.1.

### Fixed

- Search typing and Backspace resolve from the same origin as Enter; edits at
  the prompt caret update the match. Backward searches get the same card.
  Plain search text no longer triggers find/operator overlays.
- CRLF rows no longer emit raw carriage returns. Control bytes in text or UI
  metadata cannot become terminal commands; physical-terminal regressions cover
  shrinking lines, filler rows and escape-bearing content.
- Operator-search previews use the same counted/multicursor resolver as execution.
  Literal matching streams rope chunks instead of copying whole documents.
- Tiny popup geometry survives resize/restore. Ctrl-L requests a full repaint.
- Saves and updater installation use exclusive private staging. Save-as without
  force cannot clobber an existing destination.
- Delayed shell results validate UTF-8 boundaries before slicing. Shell and
  ranged Ex deletion now use transaction-owned anchor/history/syntax updates.
- Git diff text materialization runs on its worker, not on the render path.
- Legacy LSP terminal logging is removed; release library checks explicitly
  reject forbidden dependencies instead of relying on inverted-pipeline errexit.

### Added

- `strop-trace`: one opt-in asynchronous JSONL sink shared by core, LSP and editor.
  `--log`, `--log=ALL`, `--log-file PATH`, `--log=PATH`, and `STROP_LOG` select capture.
  It records input, state, immediate mutations, history, frames, job decisions,
  actual bidirectional LSP traffic and failures without disk I/O on input→render.
- `--log-content` enables sensitive full document/paste/cell capture;
  `--replay-script TRACE` extracts an inspectable headless input reproducer.
  Existing logs are refused, files are private, and incomplete capture is reported.
- A prioritized editor critique/roadmap (0028) and a separate research-backed
  hardening proposal (0030). The broader hardening redesign is **plan-only**.

### Changed

- Separate client transport, CLI, terminal, trace and keymap-query responsibilities;
  renderer tests no longer inflate the production renderer.
- Restored omitted smart-indent coverage and script tokens. Headless now keeps
  a persistent terminal and draws the real feed path after each scripted key.

## 0.13.0 — 2026-09-06

PathBuf paths end to end (plan 0026) + the file-size split wave.

### Fixed

- **Non-UTF-8 filenames work end to end**: the argv file operand comes
  from `args_os`, `open_document`/`open_buffer`/`save_as`/`for_path`
  take `Path`, and the LSP/picker `display().to_string()` roundtrips are
  gone — a `b"\xff.rs"` file opens, highlights, saves, and a gd into it
  lands (regression test pins it).

### Changed

- File-size discipline wave (no behavior change, public APIs
  unchanged): `strop-core` lib.rs → buffer.rs + range.rs;
  `strop-grammar` resolve.rs → resolve/{mod,motions,objects,search};
  `strop-git` lib.rs → {diff,repo,revision}; `strop-lsp` lib.rs →
  {caps,client,convert}; `editor/picker.rs` → picker/{mod,drain,accept,
  replace,preview,tests}; `editor/tests.rs` → tests/ one file per
  module. Keymap table exempt per AGENTS.md.

## 0.12.0 — 2026-09-06

The 1.0 perf gate (plan 0025) + jumplist fixes.

### Fixed

- **gd/gr now record the jumplist** — `ctrl-o` returns to the origin
  after an LSP jump (and after accepting a grep/locations hit). Dead
  entries (closed buffers) are skipped without corrupting the stacks.

### Added

- **`strop --bench [scenario|all]`** — the perf gate suite
  (1/10/100MB buffers, 100k-line navigation, 1k cursors, p50/p95/p99
  input-to-frame) on the production feed+render path, synthetic
  deterministic data, `docker compose run bench`. Baseline in
  `plans/0025-perf-gate.md`: input-to-frame p99 1.5ms, edits flat to
  80MB, no cursor superlinearity. Perf claims now need these numbers.

## 0.11.0 — 2026-09-06

The transaction gateway + verified state machine (plan 0024).

### Added

- **The gateway**: `apply(document, base_revision, changeset)` — typed
  validation (stale revision, readonly, invalid range, missing
  document), one undo unit, and every side effect (history, anchors,
  tree bridge, clock) in one place. Project replace and git discard
  flow through it; the typing path flows through the same commit seam.
- **`specs/EditorProtocol.tla`** — the editor's document/pane/
  transaction/service protocol model-checked by TLC: NoStalePane,
  NoMisapply, NoPartialCommit, monotonic clock. The kept mutant (an
  unguarded Deliver) is caught by the gate — the invariants have teeth.
  In the docker gate (`compose run model`) and CI.
- **The conformance harness** — a String reference model and the real
  editor run the same generated streams through the production path;
  text equality + invariants asserted every step (found vim's
  insert-Esc cursor move and the welcome card's first key on day one).

## 0.10.3 — 2026-09-06

The consolidation round (plan 0023): review 4's 18 contract probes ship
in the repo as the acceptance suite (`editor/contract_probes.rs`) — all
green.

### Fixed

- **Split from scratch no longer strands the pane** (panes rebind before
  the scratch drops).
- **Clipboard replies retain their destination document** — a switch
  mid-read drops the paste with a message instead of inserting into the
  wrong buffer.
- **Saving through a symlink writes through** (vim's rule: the link
  survives).
- **More panes than cells renders** instead of panicking.
- **`df2` deletes through `2`** (a digit after `f` is the target).
- **`:1y` fills the register `p` reads.**
- **Stale replacement ranges over Unicode edits report stale**, never
  panic; search previews never start mid-char.
- **Unicode picker rows match** (the ASCII-only scorer input was library
  misuse); match columns are char indices.
- **Tab glyph and caret read one layout** (config's tab width drives
  both; one LineLayout per line, not per grapheme).

### Changed (architecture)

- **`epoch` is THE text clock** — syntax invalidation, the tree bridge,
  and LSP freshness all read the counter that moves on every mutation,
  including mid-insert-session and through undo. Anchor mapping runs on
  undo/redo too, and its watermark is per-document.
- **Git gutter results carry their document id** — a snapshot can't
  populate the wrong buffer.
- **The release target builds from the test stage** — a tag that fails
  the gate can't ship. The installer's checksum verification is
  mandatory, matching the updater.
- **Preview claims are precise**: composition windows (search, replace,
  git) preview live; instant operator+object chords execute at the
  completing key. The site says so.
- The scorebench example measures the real `Picker::refilter` path.

## 0.10.2 — 2026-09-06

### Fixed

- **A crash (and a release-build garbage-read) in incremental syntax
  highlighting**: the rope-chunk parse callback assumed tree-sitter
  requests bytes monotonically. On error recovery in large
  template-heavy files it backtracks; `byte - offset` underflowed and
  panicked in debug, and could feed garbage slices in release. Repro:
  gd into `/usr/include/c++/13/optional` and back. The callback now
  uses ropey's random-access `chunk_at_byte`. Regression test pins
  backtracking-heavy inputs.

## 0.10.1 — 2026-09-06

The 1.0-hardening remainder (plan 0022): incremental tree-sitter and
the nucleo decision.

### Changed

- **Syntax highlighting parses incrementally**: the highlighter keeps
  the parse tree; every transaction (typing, undo, redo, git discard,
  ex edits) applies its ops as tree-sitter InputEdits at commit time
  — a cheap pointer walk — and the reparse runs from rope chunks
  against the old tree, never a from-scratch parse and never a
  materialized document String. Correctness is property-pinned:
  incremental spans equal a fresh parse across edit scripts.
- **The picker's scorer is nucleo-matcher** (docs/nucleo-decision.md):
  42–50ms → 12ms on a 100k-item refilter, identical hit sets,
  boundary-preferred match columns for the accent render. Adopted on
  numbers, not principle — the bench lives at
  `cargo run -p strop-picker --example scorebench --release`.

## 0.10.0 — 2026-09-06

Document identity and the last 0018 seams (plan 0021). No new
user-visible features — the document model is formalized and the render
path is clean.

### Changed (architecture)

- **The gutter never diffs on the render path**: edits mark the hunk
  snapshot stale; a worker computes against a shared rope clone and
  posts the revision-keyed result. Stale snapshots drop and re-enqueue;
  signs clear honestly for the frame instead of painting wrong lines.
- **Every interactive LSP reply is stale-droppable by construction**:
  goto/locations answers carry the asking document's revision; a reply
  against another edit state never navigates.
- **`Buffer.path` is `PathBuf`** (0020 review): the filesystem model
  isn't UTF-8 — a file with non-UTF-8 bytes in its name opens, edits,
  and round-trips (test-pinned).
- **`DocumentSource`** (File / Scratch / Surface / Output): readonly
  and save refusal derive from the source at construction — no more
  `readonly`/`name`/path conventions kept in sync by callers. The
  document layer splits into `document/{mod,surfaces}.rs`; the git
  surface model lives with the payload, and `:w` on a readonly buffer
  names it.

## 0.9.2 — 2026-09-05

The structural half of plan 0020.

### Changed (architecture)

- **Universal anchor mapping**: every committed transaction emits its
  ops through one ChangeMap applied to marks, jumplists, and every
  OTHER pane's selections of the document (the active pane's cursors
  remain each command's own job; a watermark guarantees an op never
  shifts an anchor twice, even across multi-commit revisions).
- **Project-config trust gate**: a project's `.strop/languages.toml`
  that supplies the server `command`/`args` is executable content —
  attach is refused until `:trust` (once, remembered per project root
  in the state dir). Init-options-only configs (pythonPath-style) stay
  free.

## 0.9.1 — 2026-09-05

The third review round (plan 0020): fourteen contract fixes, each
with its regression test.

### Fixed

- **`:w {path}` honors overwrite policy** — an existing target needs
  `:w!`; identity adopts only after a successful write; a failed write
  changes nothing.
- **Streaming pickers no longer die on the second keystroke** (a 0.9.0
  regression): respawned rg workers forward to the same event source,
  tagged (picker id, query generation); stale streams are dropped.
- **Project replace is byte-exact past multibyte text** (Ropey's
  char-indexed slice was being fed byte offsets).
- **`d/foo<Enter>` works in normal mode** (motion text is literal —
  spaces stay spaces, Enter is `\r`), and search composition previews
  its target as you type, from the typed plan.
- **Syntax highlighting invalidates on the document revision**, not a
  len+first+last-byte hash that kept stale colors on same-length edits.
- **LSP diagnostics compare against the server's own version clock**
  (the buffer's edit epoch was the wrong counter); position encoding is
  read per event, not captured possibly pre-negotiation.
- **Git hunk discard is one committed undo transaction** (`u` restores
  byte-exact), restoring from the hunk's own CRLF/newline-precise lines.
- **Unopened files in project replace become real buffers** — one
  transaction model, one atomic writer, real undo, permissions kept.
- **Grep rows are never fuzzy-filtered by the regex query** — rg's
  matches are the apply set, exactly.
- **UTF-8 boundaries**: charwise paste and repeat-search step whole
  chars; charwise visual spans whole chars (three panic classes closed).
- **A failed `:e` leaves the current document intact** (I/O before any
  ownership change).
- **Resize events reach the event loop**; an idle terminal redraws.
- **Sessions persist for every launch mode**, including `strop file.rs`.
- `strop-picker` is a workspace member.

## 0.9.0 — 2026-09-05

Revision-native git and services (plan 0018): git content is
byte-precise, index mutation is structured, and every async result
wakes the UI.

### Changed (architecture)

- **Byte-precise git**: `DiffLine` holds raw bytes + a newline flag;
  git's "\\ No newline at end of file" marker is data now, never
  text that leaks into a staged blob.
- **Structured index mutation**: staging/unstaging edits the index
  blob directly through libgit2 — no hand-serialized patches, no
  shell-outs, no path-quoting or CRLF hazards. Stage/unstage round-trips
  a missing final newline exactly (new tests pin it).
- **`GitRevision` spans the four states**: Head, Commit, Index,
  Worktree, MergeBase — with byte-level readers; permalinks resolve
  merge-bases.
- **Unified event source**: one app channel; a reader thread translates
  terminal input; every job's results forward the moment they land.
  The 500ms idle poll is gone — hover/diagnostics/shell/git results
  paint immediately.
- **Per-workspace language config**: the process-global OnceLock is
  gone; `languages.toml` merges are cached per workspace root (a second
  project no longer reads the first project's config).
- **Stale-answer guards**: diagnostics carry the server's document
  version (older batches are dropped, not misplaced); a hover that
  arrives after an edit never opens over changed text.

## 0.8.0 — 2026-09-05

Text and terminal correctness (plan 0017): one layout layer owns the
byte↔cell seam, and the editor is honest on real human text.

### Added

- **`LineLayout`** (strop-core): per-visible-line grapheme spans with
  byte↔display-cell maps — the single translation seam every
  visible-line consumer now reads.
- **Visual block mode** (`ctrl-v`): rectangle select on CELL columns
  (wide chars and tabs can't skew the columns apart), `x`/`d`/`y` on
  the rectangle, `c`/`I`/`A` with per-row text replication at Esc.
- **Bracketed paste**: pastes insert as one undo unit of TEXT — no key
  interpretation, no `:` puns; normal-mode paste behaves like `p`.
- **The caret is cell-accurate**: wide chars and tabs place it right,
  and splits place it in the RIGHT pane (the pane origin was never
  applied).

### Fixed

- The paint loop walks graphemes with byte offsets — syntax, search,
  selection, diagnostic, and preview overlays no longer drift after
  the first multibyte char on a line.
- `l`/`h` step char boundaries (a byte step from a multibyte lead
  clamped straight back — the "stuck at é" bug).
- `r` counts characters, not bytes (`2rX` over ü is two chars).
- `*`/`#` classify word chars by Unicode, not ASCII — café, münchen,
  and 変数 are words.

## 0.7.0 — 2026-09-05

One input machine (plan 0016, landed fully). Every normal-mode key
event — letters, arrows, ctrl keys, Enter, Tab — traverses a single
typed state machine whose trie IS the command table; the machine emits
typed actions (a table row with count/register, or a grammar Command)
and never an assembled string.

### Added

- **Macros**: `q{reg}` records, `@{reg}` replays (counts work,
  `@@` repeats) — replay feeds the same machine, so a macro is exactly
  as capable as hands on the keyboard.
- **vim Enter**: `[count]` lines down to the first non-blank (blame
  gutter keeps its dive).
- **`strop --dump-compat`**: the vim-compatibility report, generated
  from the command table; `docs/vim-compat.md` is pinned fresh by a
  test. 106 live bindings listed.

### Changed (architecture)

- The walker is table-driven: prefixes derive from BINDINGS, never a
  hardcoded list; `Command.count` is `Option<usize>` — bare `G` vs `1G`
  is typed now, and the digit-sniffing hack is gone.
- Aliases are semantic: `D`/`C`/`Y`/`S` map to grammar commands with
  the walker's count/register merged — nothing replays through input.
- Model-based tests pin the machine's invariants: every live row
  completes or pends VISIBLY; junk never poisons the next count; counts
  cap under adversarial input.
- The dead string-token dispatch path is deleted (clean cutover).

## 0.6.1 — 2026-09-05

The trust release (plan 0015): the second review round's destructive
paths close, and the vim canon fills in.

### Fixed (safety)

- **ctrl-c is a quit intent, not a hidden force-quit** — dirty work
  warns once ("unsaved — ctrl-c again to force-quit"); a second press
  exits. No exit path silently discards buffers anymore.
- **A pathless `:w` errors** ("no file name — :w {path}") instead of
  reporting "written"; `:wq` on a dirty scratch stays open; `:w {file}`
  names and adopts a path.
- **A failed shell filter never touches the source** — `| false` used
  to erase the selection; now stderr explains itself in the statusline
  and the text stands.
- **`:wq` closes the window, not the shared document** — the
  stale-DocumentId panic path with one document in two panes is gone.
- **Session undo histories carry a content identity** — a history
  captured against dirty text never replays onto changed disk content.
- **`didClose` completes the LSP lifecycle** — close/reopen in one
  process no longer leaves the server holding stale text.
- **`Buffer::byte()`** no longer panics on an empty rope.

### Fixed (vim canon)

- `d0` is a motion again (contextual zero); counts cap at 99 999
  instead of wrapping; arrows ride the walker (`2 <Right> x` moves
  twice, deletes one); aliases keep their counts (`2D` ≡ `2d$`).
- Edit cascades no longer stack a phantom second cursor on the
  primary's landing.
- The pending-keys display shows the full structural state
  (`"a2d3`), never a blank.

### Added

- **Viewport canon**: `ctrl-d/u/f/b` (a count is the scroll size),
  `zz/zt/zb`, `H/M/L` (counts are line offsets), `ZZ`, `ctrl-^`
  alternate buffer, `gv`, `gi`, and `g;`/`g,` over a changelist
  derived from the undo history.
- **Grammar motions**: `{`/`}` paragraphs and `ge`/`gE` — they compose
  with operators and preview like every other motion.
- **Ex ranges**: `:N` goto, `%`/`N,M` with +/- offsets, ranged `:d`
  (yanks) and `:y`, and literal `:[range]s/a/b/[g]` as one undo unit.
- **LSP navigation**: `gr` references, `gI` implementation, `gy` type
  definition, `gD` declaration — many results land in a picker with
  previews, one jumps directly; pre-init requests queue and flush.
  `]d`/`[d` traverse diagnostics with the message in the statusline.
- **Commit-viewer file sidebar is a tree**: directories group as dim
  header rows, files indent by depth.

## 0.6.0 — 2026-09-05

The input layer lands (plan 0008, fully): key events walk a typed
state machine, and the doc table IS the dispatch table.

### Changed (architecture)

- **The input walker** (`editor/input.rs`): counts, registers,
  operators, and prefixes are typed parser state — pending strings
  survive only as free-text line content (`:` `/` `?` `|`, the modal
  text fields of 0003 §1) and as the grammar's assembly interchange.
- **One command table**: every BINDINGS row carries a stable `id` plus
  its dispatch handler — `Space ?`, which-key cards, and dispatch read
  the same rows. Parameterized rows (`r<c>`, `m<a>`) match by
  placeholder; the coverage tests tokenize exactly like dispatch.
- **Panes own their selections and scroll** (the ViewModel split):
  `Pane { doc, sels, view_top }` — switching panes never copies state
  back and forth; the active pane's state IS the editor's.

### Fixed

- Found by the new dispatch-coverage tests: `,` didn't reverse the
  find (shared row handlers ignored the completing key — `;`/`N`/`#`/
  `[c`/`P` all key-aware now); `ctrl-w` pane keys route through the
  walker; counts reach leaf commands through the table (2x, 3rx, 2p).

## 0.5.0 — 2026-09-05

The restructure release. All four waves of `plans/0014` landed: the
editor's centre is identity-typed and selection-unified, the input layer
is becoming data, and git is a data model, not a sidebar.

### Changed (architecture)

- **Generational document ids** (`strop_core::id::Arena`): buffers,
  panes, marks, jumplist, surfaces, hunk origins, picker payloads all
  hold stable `DocumentId`s — closing a buffer can never alias another.
  The parallel-vectors alignment invariant is one `Document` struct now.
- **One selection model** (`strop_core::selection::SelectionSet`):
  normal = collapsed primary, visual = stretched primary, multicursor =
  extras. The three old fields could disagree; the set owns the
  invariants.
- **`MotionShape`** replaces `Range { linewise: bool }`:
  `Characterwise { inclusive }` carries what dfx-vs-dtx need; Blockwise
  is the enum's extension point for visual block.
- **LSP server pool**: one client per (workspace root, server) — Rust +
  Python + C++ in one session, each with its negotiated encoding.
- **Leaf commands are data** (`editor/registry.rs`, plan 0008 stage 1):
  44 normal-mode leaves dispatch from a static table; a parity test
  fuses dispatch and docs. Caught a dormant bug on day one: `W`/`B`/`E`
  never moved the cursor (the grammar's cursor_after lacked BigWord
  arms).
- **`editor/mod.rs` split** (1817 → ~400 lines): document, cursor,
  diagnostics, registers modules; tests live beside the behavior they
  pin. git_memory split into dive/blame/permalink.

### Fixed

- **Paste lands the cursor on the last pasted char** (vim), found by the
  new differential harness.
- **`f`/`t` find multibyte chars** (`f é` works; found bytes before).
  All dynamic command args are `char`, never `u8`.

### Added

- **The nvim differential harness** (0006 tier 1): 40 cases drive strop
  headless and pinned nvim over the same keys; text + cursor must agree.
  Runs in the docker gate.
- **Semantic dot-repeat**: `.` re-resolves the parsed command from the
  current position instead of replaying a key string.
- **ActionPlan**: `strop_grammar::plan(buf, cursors, cmd)` is the single
  object preview renders and execute applies — multicursor previews
  highlight every cursor's target now.
- **Git as four states**: HEAD → index → worktree → live document are
  separate diffable edges. The gutter shows staged lines in the
  committed-adjacent tint; `Space g s` stages (live→index), `Space g S`
  unstages (index→HEAD), `Space g u` discards unstaged (restore from
  index, not HEAD).
- **Selection history**: visual mode `Space g h` = `git log -L` on the
  selected lines. Permalinks from commit surfaces pin that commit.

## 0.4.0 — 2026-09-04

The safety release. An external architecture review (now `plans/0014`)
audited the mutation and protocol boundaries; every confirmed P0 is
fixed and pinned by a failing-first test.

### Fixed — safety

- **`:wq` could close after a failed save** — disk error, full
  filesystem, or an externally modified file meant silent data loss.
  A failed save now keeps the buffer open and dirty; `:w!`/`:wq!`
  force past an external change.
- **Saves are atomic** (temp file + rename in the same directory,
  permissions preserved) and refuse to overwrite a file that changed
  on disk since load.
- **Readonly is enforced at the mutation boundary**, not by caller
  discipline: `Buffer::insert`/`delete` refuse on readonly buffers;
  job-owned surfaces refresh through an explicit `replace_all_system`.
- **Staging a hunk no longer silently saves the buffer** (writing every
  unrelated unsaved edit to the worktree): dirty buffer →
  "unsaved changes — :w first".
- **Sessions persist on exit**, not only on `:w`.
- **rg failures surface**: a bad `-t`/`--glob` filter posts rg's stderr
  to the picker instead of looking like "no matches".

### Fixed — protocol

- **LSP document versions** strictly increase per document (was: `2`
  forever — pyright rejects stale versions).
- **LSP position encoding** is negotiated (utf-8 offered, utf-16
  honored, the spec default) with one tested conversion module —
  hover/goto/diagnostics land on the right column with emoji,
  combining marks, and astral-plane chars before the point.

### Changed (breaking)

- **`|` is vim's column motion again**; pipe-through-shell moved to
  `Space |` (normal and visual). Restored before the deviation became
  muscle memory — see `plans/0014` §"compatibility policy".

## 0.3.9 — 2026-09-04

Headless QA sweep (the harness now drives the real binary across
60+ scenarios); every crash class found is fixed and pinned by a test.

### Fixed

- **Unicode crash**: word motions classified *bytes*, not chars — `w`
  could park the cursor inside a multibyte char and the next `x`
  panicked ropey. Word classes are char-aware now (é is a word char,
  🦀 isn't), and `x`/`a`/`~` round to char boundaries. Root cause was
  deeper: ropey's `try_byte_to_char` maps mid-char bytes silently, so
  the old `clamp_boundary` never clamped anything — it now verifies via
  the byte↔char roundtrip.
- **Arrow keys did nothing anywhere**: the crossterm translation dropped
  `KeyCode::Up/Down` at the catch-all. Arrows now speak hjkl in normal,
  visual, insert, and on read-only git surfaces; in pickers Up/Down walk
  results and Left/Right move the caret.
- **Picker navigation**: after Esc (normal mode on the field) `j`/`k`
  walk the results instead of editing the query; the prompt glyph shows
  the mode (`❯` insert, `▮` normal).
- **`0` went to line-start nowhere** — the count parser ate the bare
  zero (vim: leading `0` is a motion, later digits are counts).
- **Empty `/` / `?`** repeat the last search (vim) instead of erroring
  with a raw `\r` in the message.
- **Flaky pane tests**: parallel tests shared `/tmp` fixture files;
  fixtures are per-test tempdirs now.

### Added

- **`gs` switches source ↔ header** via clangd's
  `textDocument/switchSourceHeader` — the C/C++ header jump. No server
  or no counterpart says so in the modeline, never silent.

## 0.3.8 — 2026-09-04

### Fixed

- **The lingering welcome screen**: the untouched initial scratch
  buffer is replaced by the first real thing you open (vim's
  `[No Name]` rule) — no more welcome card reappearing mid-quit, no
  keep-quitting to exit.

### Added

- **Readonly mode** for real: `strop -R file` (vim's `-R`), `:view`
  marks the current buffer readonly, `:view file` opens readonly.
  Modeline shows `[RO]`. (Research note: no editor — vim, nvim, helix —
  opens goto-definition targets readonly by default; editing the
  destination is intentional. `:view`/`-R` is the standard answer.)
- **The modeline grows up**: mode chip · git branch (`*` marks a dirty
  worktree) · file · `[RO]` · cursor count (2×) · error/warning chips ·
  line:col · percent.

## 0.3.7 — 2026-09-04

### Added

- **Jumplist** (vim's ctrl-o / ctrl-i — and ctrl-i is Tab in a
  terminal, same as vim): jumps record on `gg`/`G`/`%`, searches, `n`/`N`,
  marks, buffer switches, `:N`, and every surface dive; ctrl-o walks
  back across buffers, ctrl-i/Tab forward; a new jump truncates the
  forward path. On commit-diff surfaces Tab keeps its sidebar-focus job.

### Website

- `what's new` links removed (the changelog page serves it);
  docs/changelog content no longer hides under the fixed topbar;
  footers unified with the homepage's.

## 0.3.6 — 2026-09-04

Input boxes get modal, replace gets vscode-grade exclusion, and the LSP
wire learns its manners.

### Fixed

- **didOpen raced initialize** (found while verifying a pyright
  override): the first document opened could hit the wire before
  initialize completed — rust-analyzer tolerates it, strict servers
  (pyright) drop the document. Opens now queue until Initialized; the
  wire reads initialize → initialized → didOpen, textbook.

### Changed

- **Grep is a popup card again**; global **replace keeps the full
  frame** — the quick-lookup and the power-tool get different shapes.

### Added

- **Modal input boxes** (rootle's): picker fields and the `:` `/` `|`
  line land in insert mode; Esc enters vim normal mode *on the field*
  (h/l/0/$/w/b move, x/X delete, i/a/A return), the cursor changes
  shape, Esc again closes. One shared `LineEdit`, no forks.
- **Replace exclusion per file**: ctrl-x excludes a match, ctrl-d
  toggles the row's whole file (vscode's file toggle); the count chip
  counts both; the hint line documents the `-t rs` / `--glob` filters.
- **strop.dev/docs + strop.dev/changelog**: how to configure
  `languages.toml` (project `.strop/` over XDG, helix-shaped, the
  pyright venv+extraPaths recipe) and `config.toml`, plus the full
  per-release changelog.

## 0.3.5 — 2026-09-04

The first-external-review release: a week of real use, seven confirmed
bugs, all fixed.

### Fixed

- **Counts on non-operator commands** never abort anymore: `2x`, `3p`,
  `2u`, `4.`, `3rx`, counted inserts (`3iX` types X three times, `2o`
  repeats the opened line) — vim's multiply rule. (Highest-ranked by
  the reviewer: silent keystroke loss is the worst kind.)
- **`{count}G`** jumps to that line instead of the end of file; bare
  `G` still goes to the end. The two used to disagree silently.
- **`cc`/`S`** clear the line's content and keep the newline + indent
  — no more merging with the next line; counted `2cc` collapses N
  lines into one fresh line (vim semantics).
- **`C`** enters insert at the deletion start, not one column early
  (typed text used to land before the last surviving char).
- **Permalinks with ssh host aliases** (`bbgithub:org/repo.git`)
  resolve via `~/.ssh/config` Host blocks, with a bare-host fallback.
- **Permalink errors say what happened**: not a repo / no remote
  configured / `unsupported remote URL: <it>` — the old
  `no remote / not a repo` conflated all three.
- **`--headless` with a missing script** prints a clean error (exit 2)
  instead of panicking.

### Added

- **`^`** (first non-blank, works with operators: `d^`, `y^`), **`I`**
  (insert there), **`~`** (toggle case, advances), **`S`** (= `cc`).
- **Unknown bare keys are loud**: `not an editor command: <key>` —
  silent swallowing made absent features indistinguishable from broken
  ones.
- **Release attestation**: every release tarball now gets signed
  build provenance (`gh attestation verify <file> -R stropdev/strop`),
  ported from gripsack's pipeline.

### Notes

- The reviewer's https-enterprise permalink failure (their row 5) does
  not reproduce on 0.3.4 — verified with the exact release artifact and
  their exact URL shape. If it still fails for them, the actual remote
  string is the next datum needed.

## 0.3.4 — 2026-09-04

Crash fix and a vim-gap sweep.

### Fixed

- **Replace-picker crash** (`index out of bounds, len 0`): typing in
  `Space R` respawns rg per keystroke; the respawn cleared items but
  not rows, and the renderer indexed a stale row. Rows clear with the
  respawn now, plus defensive lookups (regression test included).
- **Sidebar `│` alignment**: non-current file rows were one column
  wider than the current row — the divider wobbled in and out.
- **`:30`** jumps to a line (clamps to the last content line, never the
  phantom past a trailing newline); **`:noh`** clears the persistent
  search highlight.
- **`30j`-style counts**: `0` after a count digit is a digit, not the
  line-start motion — counts above 9 work now.
- **Visual `<` / `>`** indent and dedent the selection (one undo unit).
- **Visual pending no longer swallows keys**: invalid sequences clear
  with a message instead of accumulating forever (which also made later
  keys vanish).

### Verified

- `.` repeats deletes and change+insert (dot-repeat tests pinned).

## 0.3.3 — 2026-09-04

The git-flow and command-line round, plus a vim-fidelity sweep.

### Added

- **Tab focus-cycle in commit diffs** (tuicr's model): Tab/Shift-Tab
  hops between the file sidebar and the diff content; focused j/k steps
  files in place; the current file wears rootle's `▸` when focused.
- **Syntax highlighting in diff views**: commit deltas highlight code
  under the origin tint (delta's look); the highlighter follows `]f`
  file steps.
- **`:` autocomplete**: ex candidates render under the command card
  with doc strings; Tab cycles them.
- **`:!cmd`**: run a shell command in a job, output opens as a real
  readonly buffer (search it, yank it, q closes).
- **`|cmd` (helix's pipe)**: visual selections pipe through a command
  and get replaced by stdout (one undo unit, never-clobber verified);
  bare `|cmd` pipes the current line.
- **`*` / `#`**: whole-word search for the word under the cursor,
  wrapping; `;` / `,` repeat f/F/t/T finds (`, ` inverts).
- **Persistent search highlight**: matches stay lit after the search
  commits (rootle rule); the current match is underlined. Works on
  readonly surfaces too, with n/N.

### Fixed

- **Undo**: a lone paste never committed its revision — `u` after
  yank+paste claimed "already at oldest change". Every command now
  commits exactly one undo unit (nvim's rule).
- **Ctrl-W on some terminals**: keys that arrive as raw control bytes
  (`\x12`/`\x17`/`\x18`/`\x03`) now map to Ctrl-R/W/X/C — C-w pane
  cycling works on Windows Terminal → WSL.

## 0.3.2 — 2026-09-04

The finish-line polish round: dots, gaps, hues, and a diff that reads
like delta's.

### Added

- **Intra-line emphasis in diffs** (delta-style, two-tier): del/add
  runs pair line-by-line within a hunk, shared prefix/suffix trims, and
  the changed span gets a brighter background + bold over the row tint.
  Pure adds/deletes keep the quiet full-row tint.
- **Blame gaps** (rootle rule): a commit's gutter cell prints only on
  the first line of its run — the blame column breathes.
- **Diagnostics**: severity `●` dot in the gutter (color reads faster
  than letters), colored underline on the offending span
  (`underline_color`; wavy undercurl lands when ratatui bumps to 0.30),
  multiline messages join with ` · ` in the EOL note.
- **`:help` palette**: section-hued key columns (blue normal, purple
  visual, green insert, amber leader, cyan git, yellow ex), section
  headers with a trailing rule, bold keys.

### Fixed

- **Demo hiccup**: the multicursor tape section typed `strop
  proj/demo.rs` into the still-open editor (the splits `:q` closes a
  pane, not the app) and mangled line 1. The tape continues in the
  existing buffer now.

### Decided (research)

- Side-by-side diff (JetBrains-style) is rejected for now — it pairs
  two logical rows into one display row, breaking the surface-as-buffer
  contract (cursor/search/yank mirror). git-delta and tuicr made the
  same call; the run pairing built for emphasis is the alignment engine
  if a split view ever lands (0010 amendment).

## 0.3.1 — 2026-09-04

Polish round: the demo is clean again, help wears color, and the E now
tells you what it is.

### Added

- **Diagnostics UX**: the cursor line shows its worst diagnostic as an
  end-of-line note (severity-colored, italic, scoped to one line — no
  inline-hints machinery); severity colors unified across the gutter
  and the note.
- **`:help` decoration**: section headers and key columns in accent,
  planned `(soon)` rows muted.
- Seeded key-soup fuzz test (12k keystrokes across buffer shapes + a
  frame render per shape) — it pays rent immediately (see fixes).

### Fixed

- **async-lsp panic in the demo** ("Sender is alive"): quitting dropped
  the client socket while the server mainloop was still running. The
  runtime thread is now joined on quit (with a leak-not-panic timeout
  fallback).
- **Byte/char units in rope mutations** (found by the fuzz): `insert`,
  `delete`, and history replay passed byte offsets to ropey's char-index
  APIs — any multibyte content (our own undo-tree buffer uses ↵/←/⑂)
  could panic. `delete` also clamps stale ranges instead of panicking.
- **Paste mutated readonly buffers** (found by the fuzz): `p` on a
  git surface or the undo tree now refuses like every other edit.
- Multiline diagnostic messages join with ` · ` in the EOL note.

## 0.3.0 — 2026-09-04

Multicursor lands, help becomes a buffer, the demo's LSP section is
real again.

### Added

- **Multicursor** (plan 0013, nvim-0.13 interaction over a cascade
  executor): `Q` toggles a cursor at point, `Space c` stacks one onto
  the next line (helix's `C`). Motions, `n`/`N`, operators, yank, paste,
  and insert mode all cascade — deletes apply bottom-up, mirrored edits
  shift-remap, stacked cursors edit once. Normal-mode Esc collapses to
  the primary cursor; `u` reverts a whole cascade as one unit. Secondary
  cursors render as solid blocks. v1 deferrals (visual-mode multi-range,
  mouse placement, select-next-match) are documented in 0013.
- **`:help`** — the keybinding table as a real readonly buffer: `/`
  searches it, motions walk it, `q` closes. `Space ?` opens the same.
  The floating keybinds popup is gone (a buffer you can search beats a
  card you can only scroll).
- Headless `state` now reports `message` and `extra_cursors`.

### Fixed

- **Demo LSP section**: the vhs image now installs a rustup toolchain
  with the `rust-analyzer` + `rust-src` components (apt's rust lacks
  rust-src; the standalone binary half-worked and then errored).
- **Graceful LSP shutdown**: quit sends the `shutdown`/`exit` sequence —
  every session used to end with the server dying "client exited
  without proper shutdown" and a fake failure on the statusline.
- **vim fidelity: `cw`/`cW`** resolve like `ce`/`cE` — the trailing
  whitespace is no longer eaten, and at a word's last char only that
  word changes (pinned in the grammar contract tests).
- Commit-diff sidebar width fits the file list (clamped 12–24) instead
  of a fixed 28 columns.

## 0.2.2 — 2026-09-03

Hardening + daily-driver release. The crash-on-quit class is dead, the
editor opens directories, the system clipboard works, and the git
surfaces got the rootle-grade navigation treatment.

### Fixed (trust)

- **Quit crash**: `:q`/`:q!`/`:wq` on the last buffer with an LSP
  attached panicked in the post-feed drain (`lsp_sync_changed` indexed
  an emptied buffer list). The TUI breaks on `should_quit` before the
  drains now, and the sync is empty-list-safe. This was visible in the
  demo tape.
- Panic hook restores the terminal (raw mode + alt screen) on any crash.
- Hunk-restore underflows at file top (`Space g u` on a hunk at line 0).
- Undo cursor lands at the start of the undone change (vim semantics),
  not the tail of the replayed op list; redo distinguishes insert/delete
  placement. History replay clamps both bounds to char boundaries.
- `n`/`N` actually work now — the keymap advertised search repeat with
  no dispatch behind it (found by the new coverage test).

### Added

- **Directory open**: `strop dir/` cds and lands on the file picker
  (helix's `hx .`) instead of dying on EISDIR.
- **System clipboard**: `Space y` / `Space p` / `Space P` (helix-style)
  on top of vim's `"+` register — yank stages OSC52 (works over ssh),
  paste reads via wl-paste/xclip/xsel/pbpaste off the input path.
- **Global replace** (plan 0007): `Space R` — two fields, live
  replacement preview per row, `ctrl-x` excludes a match, Enter applies
  with one undo revision per buffer, span-verified and mtime-guarded,
  atomic file writes. Grep queries take rg filters (`-t rs`,
  `--glob '!target/*'`). Grep and replace render full-frame.
- **Undo-tree browser**: `Space u` — the revision tree as a real
  readonly buffer; Enter restores any revision (branches included), q
  closes.
- **Blame gutter** (0011): `Space g b` toggles a left-margin blame
  column (`sha · author · age`); Enter on a line dives into that line's
  commit. The blame card stays as the loading fallback.
- **Commit diff sidebar**: a commit's file delta shows the changed-files
  list in a left sidebar (tuicr-style); `]f` / `[f` step through the
  commit's files in place.
- **Surface stack** (0011): q/close on any git surface restores the
  origin buffer unconditionally, works in splits, and stale job results
  are generation-guarded.
- **Project LSP config** (0012): `.strop/languages.toml` over XDG
  `languages.toml` over the embedded registry — helix-flavored
  `[language-server.NAME.config]` passthrough (pyright `extraPaths`
  works), absolute commands skip the PATH probe, server capabilities now
  gate hover/goto.
- **Syntax**: fish, lua, sql grammars + vendored highlight queries; cpp
  uses the vendored query now; extensionless shell scripts resolve by
  basename (`.bashrc`, `PKGBUILD`) and shebang.
- **Commit graph lanes**: the log surface colors each graph lane
  distinctly, nodes bold in their lane color.

### Changed

- The keybinds popup (`Space ?`) and all which-key cards render from the
  one `keymap.rs` table; a coverage test pins every dispatchable
  sequence to a row (0003 §5.7). "(soon)" rows render muted as planned,
  never as live.
- Picker previews read files on worker threads — no more blocking IO in
  the render path (0001 §3).

### Plans

- New: 0011 surface stack, 0012 project config, 0013 multicursor
  (nvim-0.13 interaction over helix machinery — the next big rock).
- Amended: 0005/0009 (config filename reconciliation), 0007 (status +
  form-factor notes).
