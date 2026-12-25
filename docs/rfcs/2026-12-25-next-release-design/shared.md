# A. Shared structure

Part of [the next release design](../2026-12-25-next-release-design.md).

Each piece below is used by more than one issue. Build each piece once, in the pull request the [order](../2026-12-25-next-release-design.md#d-order-of-pull-requests) names, and let the later issues use it. All paths are relative to the repository root. Type sketches show the shape, not the final names of every field; where a sketch names something that was not read in the code, it says **unverified**.

Two rules hold for every piece:

- **The engine decides, the paint model carries, the view draws.** A decision (which keys to show, which row is `here`, where a card sits) is made in `strop-engine` or as a pure function in `strop-paint`. `strop-view` only turns the result into cells. The GPUI window (GUI 3) paints the same cell grid, so nothing here may be decided inside `strop-view` from terminal-only facts.
- **A change to painted cells or to what the reducer records raises the tape's semantic version** ([tape.md](../../specs/tape.md), D-040). The golden tapes in `crates/strop/tests/tapes/` are recorded again with `STROP_BLESS_TAPES=1`, never merged by hand.

## A1. The bottom row: one key-hint surface

**Used by:** #1038, #1039, #1041, #1042, #1049, #1054, #1055, #1056, #1060, #1062, #1064, #1065, and the message rows of A10.

**Today.** Key hints are built in four places: `crates/strop-view/src/picker/hints.rs` (`for_picker`, per picker kind), card footers (`Card::hints` in `crates/strop-view/src/card.rs`), `StatusLine.hints` (terminal only, built in `crates/strop-engine/src/editor/paint_view/status.rs::terminal_hints`), and the echo row's fixed `space a actions` text (`crates/strop-view/src/echo.rs`). Each has its own dropping rule.

**Target.** One value says what the bottom row shows. The engine builds it from the input owner. The view draws it.

Owner crates: the types and the fitting function in `strop-paint` (new module `crates/strop-paint/src/keyrow.rs`); the table of hints in `strop-engine` (new module `crates/strop-engine/src/editor/paint_view/keyrow.rs`); drawing in `crates/strop-view/src/statusline/`.

```rust
// strop-paint/src/keyrow.rs
pub struct KeyHint {
    pub keys: Cow<'static, str>,   // "enter", "alt-v", "ctrl-x", "]c [c"
    pub label: Cow<'static, str>,  // "split right"; may carry a value: "review 7"
    pub short: Option<&'static str>, // "right": used when the row is too narrow
    pub rank: u8,                  // 0 never leaves; higher leaves first
}

pub struct KeyRow<'a> {
    pub chip: &'static str,        // "FILES", "BUFFERS", "SEARCH", "REVIEW", "UNDO", ...
    pub context: Option<Cow<'a, str>>, // "sh in tally" (terminal)
    pub hints: Vec<KeyHint>,
    pub right: Option<Cow<'a, str>>,   // "19:22", "main*  3:3"
}

pub enum BottomRow<'a> {
    Status(StatusLine<'a>),        // the modeline
    Keys(KeyRow<'a>),              // a surface's keys
}

/// Pure. The cells of a key row at this width.
pub fn fit(row: &KeyRow, width: u16) -> Vec<Piece>;
```

`View.status` becomes `View.bottom: BottomRow`. `StatusLine.hints` is deleted.

**Who owns the row.** The engine's `key_row(&self) -> Option<KeyRow>` matches on `Editor::input_owner()` (`crates/strop-engine/src/editor/dispatch.rs`) and returns a row for: an open picker (by `strop_picker::Kind`, and the replace review), the undo browser, the `:s///c` question, terminal input, the folder view, and Insert mode while the completion menu is open. Everything else returns `None` and the modeline is drawn. Hover, blame and the hunk card do not take the row: they are cards under a line (A5) and keep one footer line of their own.

**Fitting.** `fit` tries in order: full labels; short labels for every hint that has one; then drops hints from the highest `rank` down. The chip, `right` and rank-0 hints stay. `context` leaves before any rank-0 hint (the terminal's name goes before the keys, #1062). Gaps are three cells between hints, one between key and label, as in the mocks.

**Spelling of chords.** The row spells chords `ctrl-x` and `alt-v`, as the code does today (`strop_paint::chords`). Round one's mocks write `^x`; round two's write `ctrl-x`. See [difference 4](mocks.md#differences-between-mocks-and-accepted-text) and decision F3.

**Invariants.**

| ID | Statement | Held by |
|---|---|---|
| `KEYROW-1` | Every key in a key row is a key the owner accepts in that state | engine test: for each owner and state, feed each hinted key and assert it is not refused or ignored |
| `KEYROW-2` | `fit` never returns more cells than `width`, and never drops the chip or a rank-0 hint | property test in `strop-paint` |
| `KEYROW-3` | No other code draws key hints for a surface that owns the row | `for_picker` and the picker cards' footers are deleted; a grep test in `strop-view` for `.hints(` outside `under_card` |

**Replaces.** `crates/strop-view/src/picker/hints.rs`, the footer of picker cards, `StatusLine.hints`, the `Part` entries for hints in `crates/strop-view/src/statusline/layout.rs`.

**The modeline itself** (#1038) keeps `StatusLine` and its drop-order table in `statusline/layout.rs`. The table is rewritten to the accepted order: folder, branch, outer scope, `Spaces:N`, search count, diagnostics leave in that order; chip, position, name, pending keys and `LSP!` stay.

**GUI 3.** The row is cells in the grid. No new bridge field is needed.

## A2. List layout: a pure function of content and size

**Used by:** #1039, #1041, #1043 (`Space d`), #1049, #1054, #1055, #1056 (actions), #1060.

**Today.** `crates/strop-paint/src/geometry.rs` has `picker_owns_frame`, `picker_card` (84% by 70% floating card), `picker_split_inner` (preview below only when the card is under 64 cells wide) and `measure_picker`. The preview takes the right side at 100 columns and cuts the paths.

**Target.** One function in the same file. It replaces `picker_card` and `picker_split_inner`. `prepare_picker` keeps its role and calls it.

```rust
pub struct ListSpec {
    pub rows: usize,          // rows after filtering (display lines, D-048)
    pub head_rows: u16,       // title and prompt lines: 2, or 3 for Find and With
    pub preview: bool,        // this kind has a preview
    pub docked: bool,         // false: the list owns the frame; true: it docks to the bottom
}
pub struct ListLayout {
    pub head: Rect,
    pub list: Rect,
    pub preview: Option<(Rect, Side)>,   // Side::Below or Side::Right
    pub preview_rule: Option<Rect>,      // the titled rule above a preview below
}
pub fn list_layout(spec: ListSpec, area: Rect) -> ListLayout;
```

**Rules**, read from the mocks and the accepted text of #1039:

1. `area` is the frame without the bottom row. A list has no side borders and no loose rules (#1036).
2. A list **with** a preview owns the frame. Head on top, one rule, then list and preview.
3. Below 130 columns the preview is below the list. `avail = area.height - head_rows - 2` (the two rules). `cap = avail * 45 / 100`. `list.height = min(rows + 1, cap)`. The preview gets the rest. If the preview would have fewer than 4 rows, there is no preview and the list takes `min(rows + 1, avail + 1)`.
4. At 130 columns and wider the preview is at the right, as today (list 55%).
5. A list **without** a preview (branches, themes, actions, tab size, diagnostics without room) is docked: a titled rule, then `min(rows, area.height / 2)` rows, directly above the bottom row. It reserves nothing else.
6. Checked against the mocks: at 100×30, `find-1` gives 11 list rows and 14 preview rows; `open-1` gives 8 and 17; at 80×24, `open-7` gives 8 and 11. `jumps-1` (11 rows) gives 11 and 14. These four are unit tests of `list_layout`. The mocks were drawn by hand and do not all follow one formula: `replace-2` has a three-line head and shows 12 list rows where this rule gives 10. The rule is the contract; see [difference 11](mocks.md#differences-between-mocks-and-accepted-text).

**Invariants.**

| ID | Statement | Held by |
|---|---|---|
| `LIST-1` | The rectangles do not overlap and lie inside `area` | property test in `strop-paint` |
| `LIST-2` | The selected row is inside `list` after any resize | existing picker scroll tests, extended to the new layout |
| `LIST-3` | A click hits the row the painter drew (D-048 holds) | `strop_paint::results` keeps one source for display lines; mouse test in `crates/strop/tests/terminal_editor/mouse.rs` |

**Replaces.** `picker_card`, `picker_split_inner`, the 84%/70% constants, and the "help lines cut to half of an empty box" behaviour of the Search picker.

## A3. One row model for files, buffers, terminals and places

**Used by:** #1039, #1054, #1055.

**Today.** `strop_picker::Item { text, payload, badge, facts }` carries one string per row. Buffers are built in `crates/strop-engine/src/editor/picker/open.rs::open_picker` and jumps in `jump_items` and `jump_row`, each formatting its own text (`{marker}{name}:{line}  {48 chars}`). The jump list adds a stored entry and a synthetic live row, which is why the current place can appear twice (#1055).

**Target.** A row says what it is in fields. One function lays the fields out in columns.

```rust
// strop-picker/src/lib.rs (model crate): carried on Item
pub struct PlaceRow {
    pub lead: Option<String>,   // jumps: "here", "2 back", "1 ahead"
    pub name: String,           // file name, "[scratch]", "sh"
    pub folder: String,         // "crates/strop-view/src/", "terminal in strop", "not saved anywhere yet"
    pub line: Option<u32>,      // the line you will land on
    pub text: Option<String>,   // jumps: the text of that line
    pub marks: Marks,           // open, last, here, dirty, running
}

// strop-paint/src/rows/place.rs
pub struct PlaceColumns { pub lead: u16, pub name: u16, pub folder: u16, pub line: u16, pub text: u16, pub marks: u16 }
pub fn place_columns(rows: &[PlaceRow], width: u16, kind: PlaceKind) -> PlaceColumns;
```

`Item` gains `place: Option<PlaceRow>`. `Item.text` stays the text that is matched (the name and folder for files and buffers; name only for rows that are not files, #1054). Whether the existing `facts` field can carry this instead was not checked (**unverified**): use it if it fits, do not add a second carrier.

**Column rules.** Name column: the longest name, capped at 30 cells (files) or 18 (buffers). Marks are right-aligned: `open`, `open · last`, `last`, `here`, `running`, with `●` for unsaved. `:line` is right-aligned in its column. When narrow, the folder gives way first for files and buffers; for jumps the text gives way first (#1055). A name is never cut before the folder is gone.

**Jump rows come from one walk.** `jump_items` is replaced by one function that walks the trail once and yields each place once: newer places `N ahead`, the current place `here`, older places `N back`. `N` is the count `Ctrl-O` or `Ctrl-I` needs. The synthetic live row is gone: when the cursor is not on a stored entry, `here` is the live place and no stored entry is marked.

**Invariants.**

| ID | Statement | Held by |
|---|---|---|
| `PLACE-1` | No place is listed twice at any point of the trail | property test in `strop-engine` over random sequences of jumps, `Ctrl-O`, `Ctrl-I` |
| `PLACE-2` | Row `N back`, then `N` times `Ctrl-O` from `here`, lands on the same place as Enter on the row | conformance journey |
| `PLACE-3` | The line shown on an open row is the line Enter lands on | conformance journey; depends on A4 |

**Replaces.** `jump_row`, the buffer row formatting in `open_picker`, and the per-kind row drawing for these three kinds in `crates/strop-view/src/picker/`.

## A4. A remembered position per buffer and pane

**Used by:** #1052, #1054 (the line on each row), #451 ("Last here"), `:ls`.

**Today.** `Editor::switch_to` (`crates/strop-engine/src/editor/document/mod.rs:475`) resets `sels`, `view_top`, `hscroll` and `desired_column` on every real switch. `JumpRecord { document, offset, view_top, hscroll, anchor, extras }` (`crates/strop-engine/src/editor/jumps.rs`) already holds a full place, is remapped by every edit through `map_navigation_records`, and documents already have a `return_point` of that type (`crates/strop-engine/src/editor/document/remote.rs:68`).

**Target.** Reuse `JumpRecord`. No new place type.

```rust
// crates/strop-engine/src/editor/panes/mod.rs
pub struct Pane {
    // ... existing fields
    pub seen: Vec<JumpRecord>,   // one per document this pane has shown; newest last; cap 64
}
// each document
last_view: Option<JumpRecord>,   // where the last pane that showed it left it
```

**Data flow.**

1. *Leaving.* `switch_to` writes the pane's current place (`self.jump_record()`) into `pane.seen` (replacing the entry for that document) and into the document's `last_view`.
2. *Arriving.* If the caller names a place (`:e +N`, a search hit, a jump, a picker row with a line, LSP navigation), that place wins, as today. Otherwise the pane's own record for the document; otherwise the document's `last_view`; otherwise the top.
3. *Clamping.* A record's offsets are clamped to the document's length and to a character boundary; `view_top` is moved to the start of its line. This is needed after a reload from disk, which may not pass through the edit mapping (**unverified**).
4. *Edits.* `map_navigation_records` also visits `pane.seen` and `last_view`. Add them where it visits jump entries and return points (`jumps.rs:62`).
5. *Closing a buffer.* Its records are removed from every pane.
6. *Session.* `strop_engine::session::capture` writes `line`, `col` and `view_top` of `BufferState` for **every** buffer from `last_view`, not only the active one. The fields exist, so `FORMAT` stays 1. Restore must read them for every buffer; whether it does today was not checked (**unverified**).
7. *`:ls`* prints the line from the same record instead of `line 0` (`crates/strop-engine/src/editor/ex/listing.rs:81`). Vim prints `line 0` for a buffer no window has shown; keep that only for a buffer with no record.

**Invariants.**

| ID | Statement | Held by |
|---|---|---|
| `SEEN-1` | Every stored offset is at most the document's length and on a character boundary | property test: random edits, switches and reloads, then check every record |
| `SEEN-2` | Leaving a buffer and coming back by any switch that names no place restores cursor, selection and scroll | conformance journeys per way of switching (#1052) |
| `SEEN-3` | A switch that names a place lands on that place | existing journeys for `:e +N`, search hits and jumps stay green |

**Tape.** `Pane` is in the tape's seed (it derives serde), and recorded switches end somewhere else. Semantic version bump. `tauten-persisted.lock` changes if `Pane` or `BufferState` is a declared persisted shape (TAU R005): run the baseline script the repository documents, do not edit the lock by hand.

**Replaces.** The reset in `switch_to`. `remember_directory_view`, `remember_terminal_view` and `restore_terminal_view` stay as they are unless they turn out to be the same thing; folding them in is not required for 0.83.0.

## A5. A card under a line

**Used by:** #1043 (hover), #1057 (hunk preview), #1042 (the menu and its documentation use the placement only).

**Today.** `Cards { recovery, blame, hover: Option<String>, welcome }` in `strop-paint`. `crates/strop-view/src/hover_card.rs` draws the raw Markdown text in a bordered box a quarter down the frame, over the code. The hunk preview replaces the buffer with a read-only document (`crates/strop-engine/src/editor/git_memory/mod.rs`, `git.rs`).

**Target.**

```rust
// strop-paint
pub struct UnderCard<'a> {
    pub line: usize,              // the buffer line it explains
    pub column: u16,              // the screen column it starts at
    pub title: Option<(Cow<'a, str>, Cow<'a, str>)>, // rule text and right text: ("unstaged · hunk 1 of 3", "+1")
    pub head: Vec<CardLine<'a>>,  // hover: the signature, coloured as code
    pub body: Vec<CardLine<'a>>,  // rendered rows: prose, code, diff rows
    pub footer: Vec<KeyHint>,     // one line: "enter open as a page   any key close"
    pub more: usize,              // rows that did not fit: "6 more rows"
}
pub struct CardLine<'a> { pub spans: Vec<(Cow<'a, str>, Role)> }

// strop-paint/src/geometry.rs — pure
pub fn under_line(line_row: u16, column: u16, wanted: Size, pane: Rect) -> Rect;
```

`Cards.hover: Option<String>` becomes `Cards.under: Option<UnderCard>`. `Role` is a closed enum of paint roles (text, secondary, muted, code classes, added, removed, heading), resolved to colours by `Tokens` in the view, so the engine never names a colour.

**Placement.** `under_line` puts the card on the rows below `line_row`, from `column` to the pane's right edge, at most `pane.height / 2` rows. If fewer than 4 rows are free below, it goes above the line. It never covers the line it explains. No border; a ground one step above the page (`surface`); a rule between `head` and `body`.

**Overlay, not inserted rows.** The card covers the rows under the line. It does not push them down. The mock `hunk-1` shows the rows pushed down; see [difference 10](mocks.md#differences-between-mocks-and-accepted-text) and decision F5. Inserting rows needs virtual rows in the view-row map, the mouse hit test and scrolling, which is a larger change than this release needs.

**Content.** The engine renders hover Markdown to `CardLine`s. Completion documentation is already rendered somewhere on the way to `CompletionView` (`crates/strop-engine/src/editor/completion/presentation.rs:251`, `CompletionDocumentation`); reuse that renderer for hover. How far it renders Markdown today was not read (**unverified**). Code blocks are highlighted with `strop-syntax` by language tag; an unknown tag is plain.

**Keys.** The card does not take the bottom row. `InputOwner::HoverCard` keeps its rule: any key closes, and in Insert the key is forwarded. A hunk card adds its own keys (A1's `KeyHint` in the footer) and closes when the cursor moves.

**Invariants.**

| ID | Statement | Held by |
|---|---|---|
| `UNDER-1` | The card never covers its own line and lies inside the pane | property test of `under_line` |
| `UNDER-2` | A late reply never takes input from a modal field | existing rule of `input_owner`; keep its test |
| `UNDER-3` | No Markdown fence or marker reaches the screen for a supported construct | golden of a hover with a fence, a heading, a list and inline code |

**Replaces.** `crates/strop-view/src/hover_card.rs`'s box, `Cards.hover: Option<String>`, and the whole-buffer hunk preview as the default answer to `Space g p` (it stays reachable as the "full view").

## A6. Accent roles that a test can list

**Used by:** #1036, #1061, #1035 (the new palettes), every later redraw.

**Today.** `Tokens.accent` is a public field in `crates/strop-view/src/style.rs`, read 44 times in 23 non-test files.

**Target.**

```rust
// strop-view/src/style.rs
pub enum AccentRole {
    CurrentLineNumber, BlockBracket, Caret, SelectedRowBar,
    ActiveTab, PositionText, ActivePaneBar,
}
impl AccentRole { pub const ALL: [AccentRole; 7] = [...]; }
impl Tokens { pub fn here(&self, role: AccentRole) -> Style; }
```

`accent` becomes private. Every one of the 44 uses either calls `here(role)` or moves to another token (secondary text, bold, the pair plane).

**Tests.** (1) A test in `crates/strop-view/src/theme_tests.rs` pins `AccentRole::ALL` by name, so a new role is a visible change to that test. (2) A grid test paints a busy frame (list open, tabs, splits, a search) on Copper and asserts that every cell whose foreground or background is the accent is at a position one of the roles accounts for. The second test is what catches a use that goes around `here`, for example a colour copied out of the theme.

**The mode chips.** Insert, Visual, Pending and the others keep their fills; those fills are mode colours of the theme, not the accent. Normal has no fill.

**Replaces.** `Tokens::source_position()` (the filled position block), direct reads of `t.accent`.

## A7. Syntax classes and tie-breaking

**Used by:** #1037, #1043 (code in hover), #1035 (which inks exist).

**Today.** `crates/strop-syntax/src/spans.rs::flatten` picks the winner of overlapping captures by `(injected, shortest length, index in the captures vec)`. The index is the order the query cursor yields captures (`crates/strop-syntax/src/lib.rs:365`), not the order of patterns in the query. The vendored Helix queries (`crates/strop-syntax/queries/<lang>/highlights.scm`) assume the later pattern wins: in Rust, `(identifier) @variable` is on line 9 and the `@function` patterns are on lines 338 to 368. This is the likely cause of #1037. It was read in the code, not reproduced in a test (**unverified**).

**Target.**

1. `LayeredSpan` gains `pattern: u32`, filled from the match's pattern index where captures are pushed. `flatten`'s key becomes `(injected, shortest length, pattern, index)`: for two captures on the same node the later pattern wins.
2. `Class` gains `FunctionDefinition` and `TypeDefinition`. `Class::from_capture` maps a capture whose name ends in `.definition` (`function.definition`, `type.definition`) to them. Where a vendored query has no such capture, add a small strop-owned pattern after the vendored ones, in a file beside it, so the vendored file stays a clean copy (the queries' provenance rule was not read: **unverified**).
3. `Tokens::syntax` draws both definition classes **bold in text ink**. A call is plain text ink. The ink does not change with bold, because some terminals draw bold as bright.

**Tests.** One table test per vendored language (20) in `strop-syntax`: a small source with a definition, a call, a variable and a type definition; assert the four classes. A regression test for the tie: two captures on one node, later pattern wins. The highlight benchmark (`crates/strop/src/bin/strop-dev/bench`) is run before and after; the key grows by one integer compare.

**Invariants.** `SYN-1`: for captures of equal range and layer, the one from the later pattern wins. `SYN-2`: the class of a span never depends on the order the cursor returned matches.

## A8. Conflicts: parsing and the staging rule

**Used by:** #1053, #1056.

**Today.** `strop_git::status::Section::Conflicts` and `Change::Conflicted` exist; `strop-git-io` sets them from the porcelain flags. No code parses conflict markers. `crates/strop-engine/src/editor/git_work/keys.rs::decide(view, line, key, pending: Option<Step>) -> Action` is a pure function with `Step::{Discard, Commit}`; a hunk in Conflicts is already refused, a file row is not. No conflict-aware `]c` was found, although #1056 says it exists (**the issue and the code disagree**; see the card).

**Target.**

```rust
// strop-git/src/conflict.rs (model crate, pure)
pub struct Conflict {
    pub start: usize,              // line of <<<<<<<
    pub ours: Range<usize>,
    pub base: Option<Range<usize>>,// diff3: between ||||||| and =======
    pub theirs: Range<usize>,
    pub end: usize,                // line of >>>>>>>
    pub ours_label: String,        // "HEAD"
    pub theirs_label: String,      // "voided"
}
pub fn scan(text: &str) -> Vec<Conflict>;

pub enum Operation { Merge, Rebase, CherryPick, Revert }
pub struct InProgress { pub operation: Operation, pub ours: String, pub theirs: String }
```

`scan` accepts only a well-formed sequence at line starts: `<<<<<<<`, optional `|||||||`, `=======`, `>>>>>>>`, each seven characters followed by a space or the end of the line. A lone `=======` is not a conflict.

**The staging rule lives in the model.** `StatusEntry` gains `marker_line: Option<usize>`: the first conflict line of a file Git lists as unmerged, filled by the status job in `strop-git-io` (it reads only unmerged files, so the cost is bounded by their number). `decide` gains `Step::StageMarked { rel }`:

- `s` on a row with `marker_line = Some(n)` returns `Await(Step::StageMarked)` and the refusal text of the mock.
- A second `s` on the same row with that step pending stages it.
- Any other key drops the step, as `Discard` does today.
- A visual selection or "stage all" that includes such rows stages the others and refuses these, naming the first.
- `cc` is refused while the Conflicts section is not empty.

`InProgress` is read by `strop-git-io` from the repository's state files (`MERGE_HEAD`, `rebase-merge/`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`) and carried on the status snapshot for the head line (`Merging voided into main · 1 file to resolve`).

**In the buffer.** The engine calls `scan` on a document Git lists as unmerged, when it is opened and after each transaction that touches a marker line (cheap: marker lines are found by their first byte). The result feeds three things: the grounds of the two sides and the labels on the marker lines (paint), `]c`/`[c` (walk hunks and conflicts in one order), and `Space a` (three actions that are ordinary transactions: Keep ours, Keep theirs, Keep both). `u` restores the markers because the action is one undo step.

**Rebase.** In a rebase "ours" is the branch being rebased onto. The labels come from the marker lines themselves, so the text is right; only the words "ours" and "theirs" can mislead. Decision F8.

**Order with #532.** PR #1024 (the Git port) changes 82 files in `strop-git` and `strop-git-io`. It merges before any of this.

## A9. Wall-clock time on revisions

**Used by:** #1067, #1049 (display), #1045 (recovery card: "when it was saved").

**The issue is out of date on one point.** #1067 says the time "has to arrive with the action and be on the tape". It already does: `strop_trace::replay::Tick { monotonic_ms, unix_seconds }` is on every action, `Tape::now()` returns it, and the engine reads it today for recovery and the flash. Nothing new is needed on the tape.

**Target.**

```rust
// strop-core/src/history.rs
struct Revision {
    // ... existing fields
    #[serde(default)]
    at: Option<i64>,       // unix seconds when the revision was committed; None in old files
}
impl History { pub fn commit_pending(&mut self, at: Option<i64>); }
pub struct RevisionRow { /* existing */ pub at: Option<i64> }
```

`Editor::close_step` (`crates/strop-engine/src/editor/transact.rs:503`) passes `Some(self.tape.now().unix_seconds)`. A group of typing closes once, so it takes the time of its last edit.

**Rules.** Order always comes from the tree. `at` is display only: a time earlier than its parent's is shown as it is and changes nothing. `strop-core` reads no clock.

**Session file.** `HistoryState` holds revisions (**unverified** whether it stores `Revision` itself or its own shape; `BufferState.undo` and `undo_hash` exist). The field is optional with a default, so an old file loads and shows no time. Whether `FORMAT` must rise depends on whether an older strop reading a newer file ignores unknown fields; check the reader before choosing (decision F9). `undo_hash` must not include `at`, or every old file's history would be thrown away.

**Tape.** The seed can hold histories; a replay computes the same `at` from the recorded ticks. Bump the semantic version, because observations and frames that show times change.

## A10. Typed status: messages with key hints

**Used by:** #1045, #1063, #1064, #1065, #1041, #1055, #1053, #1057, #1040, #451, and #501 group 3.

**Today.** `Editor.message: String` is written at about 670 production sites. `FeedbackStore` (`crates/strop-engine/src/editor/feedback/mod.rs`) holds failures; `message_failed()` is true when the message equals the stored failure text. `EchoView { kind, text, actions }` reaches the view; `crates/strop-view/src/echo.rs` draws a glyph by `EchoKind` and a fixed hint.

**Target** ([state.md](../../specs/state.md), group `E-status`): a `Status` sub-state owns the message. This release needs one part of it early: a message that carries its keys.

```rust
// strop-engine/src/editor/feedback/notice.rs
pub struct Notice {
    pub kind: NoticeKind,          // Info, Done, Warning, Failed, Question, Trail
    pub text: String,
    pub hints: Vec<KeyHint>,       // drawn right-aligned on the message row
    pub right: Option<String>,     // "3 of 7"
    pub second: Option<String>,    // a second line: "s again stages it as it is"
}
impl Editor { pub(crate) fn say(&mut self, notice: Notice); }

// strop-paint
pub struct EchoView<'a> { pub kind: EchoKind, pub text: &'a str, pub hints: &'a [KeyHint], pub right: Option<&'a str>, pub second: Option<&'a str> }
```

**Slice a (early, small).** `say` stores the notice and sets `message` to its text. `echo_view` shows the notice's hints only while `message` still equals the notice's text. This is the pattern `message_failed()` already uses, so a later plain write of `message` drops the hints without any site having to know. The fixed `space a actions` hint becomes a `KeyHint` on failure notices. `EchoView.actions` goes.

**Slices b to d (the rest of group 3).** `message` becomes a private field of `Status`; the ~670 writes become `status.set(text)` or `say(notice)`, in three pull requests by module family as [state.md](../../specs/state.md) says. Tests keep asserting the rendered text through `Editor::message()`. These slices change no behaviour and touch every feature module, so they must not run beside visible work in the same family. See [architecture](architecture.md#501-split-editor).

**Drawing.** The message row is painted over cleared cells: the row's style is reset before the text is drawn, which also fixes the first item of #1046. Hints are right-aligned and fitted with A1's `fit` rules (short labels, then drop by rank); the text is never cut to make room for a hint.

**Invariants.** `STATUS-1`: a hint is never shown beside a text it was not created with. `STATUS-2`: `Editor::message()` returns the same string as before for every existing test.

## What is deliberately not built

- **No general layout engine.** `list_layout`, `under_line` and `fit` are three small pure functions. They share no framework.
- **No inserted virtual rows** for cards (A5).
- **No second place type.** `JumpRecord` serves jumps, return points and remembered views.
- **No new bridge fields.** Everything above reaches the window as cells. #1032 changes how cell colours are typed, not what is sent.
- **No signature-help surface.** `completion-4` is marked "Later: parameters" and is out of scope.
- **No time-travel commands.** `:earlier` and `:later` are named by #1067 as later work.
- **No conflict resolution view of its own.** Conflicts are edited in the file; the status page only reports them.
