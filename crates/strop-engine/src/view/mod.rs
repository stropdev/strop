//! The paint model (#502, SESS-10): everything the presentation paints,
//! as one immutable value of plain data. The engine builds it after view
//! preparation; `strop-view` paints it and reads nothing else. This crate
//! sits below both, so a test can build a [`View`] by hand.

pub mod analysis;
pub mod clip;
pub mod geometry;
pub mod git;
pub mod help;
pub mod hunks;
pub mod key_cards;
pub mod keyrow;
pub mod marks;
pub mod notation;
pub mod overlays;
pub mod pane;
pub mod picker;
pub mod prepared;
pub mod results;
pub mod rows;
pub mod source;
pub mod surface;
pub mod tabline;
pub mod tabline_fit;
pub mod undo;

pub use keyrow::{BottomRow, KeyHint, KeyRow};
pub use pane::{ConflictRow, FolderHead, PaneBody, PanePaint, PaneTitle, ShellHead};
pub use picker::{PickerView, PreviewBody, PreviewView, SuggestionsView, TabWidths};
pub use undo::{UndoDiffKind, UndoDiffLine, UndoDiffPreview, UndoView};

use strop_core::theme::ThemeId;

/// Terminal-cell geometry: the explicit viewport input a view epoch owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewGeometry {
    pub columns: u16,
    pub rows: u16,
}

/// One rectangle in terminal cells (engine domain; frontends convert to
/// their toolkit's rect type at the boundary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl CellRect {
    pub const fn new(x: u16, y: u16, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl From<ViewGeometry> for CellRect {
    fn from(geometry: ViewGeometry) -> Self {
        CellRect::new(0, 0, geometry.columns, geometry.rows)
    }
}

/// Line edits taking the opened file to the draft, not a net length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftComparison {
    Pending,
    Unavailable,
    Lines { added: usize, removed: usize },
}

/// What the frontend paints on the offer card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryOffer {
    pub path: String,
    pub saved: String,
    pub comparison: DraftComparison,
    /// The file changed on disk after the draft was checkpointed.
    pub source_changed: bool,
}

/// One card: a title and its rows, in the order they read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub rows: Vec<CardRow>,
}

/// One row: the key (or keys) and what it does. `live: false` is a
/// planned binding, shown muted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardRow {
    /// A single, unnamed group is enough for object and register cards.
    pub group: &'static str,
    pub key: String,
    pub label: String,
    pub live: bool,
}

impl CardRow {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            group: "",
            key: key.into(),
            label: label.into(),
            live: true,
        }
    }
}

/// What the menu lists: decides its title and its columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuKind {
    #[default]
    Commands,
    Paths,
    Buffers,
    Words,
    Themes,
    Topics,
}

/// Everything painted from a value rather than from the `Editor`.
#[derive(Debug, Clone)]
pub struct View<'a> {
    /// The tab line: one entry per tab page, and the current one.
    pub tab_line: TabLine,
    /// The modeline or the input owner’s keys; `None` when there is no pane or the command line has
    /// the row.
    pub bottom: Option<BottomRow>,
    /// The command line, while one is open; it has the bottom row.
    pub cmdline: Option<CmdlineView>,
    /// The live message row above the statusline.
    pub echo: Option<EchoView<'a>>,
    /// The active pane's caret cell, if it is on screen.
    pub caret: Option<(u16, u16)>,
    /// The recovery, blame, hover and welcome cards.
    pub cards: Cards,
    /// What `render` branches on before it paints a surface.
    pub focus: Focus,
    /// The pending-key card.
    pub which_key: Option<Card>,
    /// The insert-completion card.
    pub completion: Option<CompletionView>,
    /// Whether there is any pane to paint.
    pub has_panes: bool,
    /// The frame's time, in unix seconds: relative ages in the gutter and
    /// the log read it, so painting is a function of the `View`.
    pub now: i64,
    /// The open picker, borrowed.
    pub picker: Option<PickerView<'a>>,
    /// The open undo tree browser, when active in the focused pane.
    pub undo: Option<UndoView>,
    /// The prepared panes, one per window, in layout order.
    pub panes: Vec<PanePaint<'a>>,
}

/// The tab pages as the row shows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabLine {
    pub tabs: Vec<TabEntry>,
    pub current: usize,
}

/// One tab page: the number, the last component of what its current pane
/// shows, how many more panes it holds, and whether one has unsaved changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabEntry {
    pub number: usize,
    pub name: String,
    pub more: usize,
    pub unsaved: bool,
}

/// Everything the status row can show. Text is already sanitized to
/// printable cells; which part gives way under pressure is the painter's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    /// Which surface owns the keys, as the chip names it.
    pub mode_chip: Chip,
    /// `rec @a` while a macro records.
    pub rec: String,
    pub git: GitReadout,
    /// Source identity, not optional Git context.
    pub namespace: String,
    /// Secondary context, trailing separator kept.
    pub dir: String,
    /// The part that must survive truncation.
    pub name: String,
    pub dirty: bool,
    pub readonly: bool,
    /// `3×`, without its leading pad.
    pub multicursor: Option<String>,
    /// The breadcrumb's names, outermost first, and its slot's cells; `None`
    /// where the buffer has no symbol list.
    pub scope: Option<(Vec<String>, usize)>,
    /// The grammar footer (pending operator, live preview spec, walker state).
    pub spec: String,
    /// Number of lines in the active Visual selection.
    pub visual_lines: Option<usize>,
    pub failed_servers: usize,
    pub errors: usize,
    pub warnings: usize,
    pub line: usize,
    pub col: usize,
    /// The last line's number: the line field's width.
    pub lines: usize,
    /// Current and total matches.
    pub search: Option<(usize, usize)>,
    /// `Spaces:2`, only when it differs from the configured default.
    pub indent: String,
}

/// What the status row says about Git. A historical view names its commit
/// and has no working tree, so only a branch carries change marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitReadout {
    /// `@1a2b3c4d`.
    Commit(String),
    Branch {
        /// Empty outside a repository and on a remote endpoint.
        name: String,
        /// Unstaged or untracked changes (`*`).
        worktree_dirty: bool,
        /// Staged changes (`+`).
        staged: bool,
    },
}

impl GitReadout {
    pub fn label(&self) -> &str {
        match self {
            Self::Commit(label) => label,
            Self::Branch { name, .. } => name,
        }
    }

    pub fn worktree_dirty(&self) -> bool {
        matches!(
            self,
            Self::Branch {
                worktree_dirty: true,
                ..
            }
        )
    }

    pub fn staged(&self) -> bool {
        matches!(self, Self::Branch { staged: true, .. })
    }

    /// The cells the change marks take.
    pub fn mark_cells(&self) -> usize {
        usize::from(self.worktree_dirty()).saturating_add(usize::from(self.staged()))
    }
}

/// The mode chip: its label and which colour family it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chip {
    pub label: &'static str,
    pub tone: ChipTone,
}

/// The colour family of a chip; the painter maps it to a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipTone {
    Normal,
    Insert,
    Pending,
    Visual,
    Excerpt,
}

/// The open command line (`: / ? |`), which owns the bottom row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmdlineView {
    pub chip: Chip,
    /// The line with its sigil first.
    pub text: String,
    /// The caret's byte offset into `text`.
    pub cursor: usize,
    pub sigil: Option<char>,
    /// What the right side says, muted, or in error ink when `error`.
    pub note: String,
    pub error: bool,
    pub menu: Option<MenuView>,
}

/// The completion menu that hangs above the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuView {
    pub kind: MenuKind,
    pub title: String,
    pub note: Option<String>,
    /// The body offset the rows start at.
    pub anchor: usize,
    pub selected: Option<usize>,
    pub rows: Vec<MenuItem>,
}

/// One menu row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MenuItem {
    pub label: String,
    pub abbrev: String,
    pub doc: String,
    pub key: Option<&'static str>,
    /// Matched characters of the label, as a bitmask of the first 64.
    pub matched: u64,
    pub modified: bool,
}

impl MenuItem {
    /// Whether the label's `index`-th character matched what was typed.
    pub fn is_matched(&self, index: usize) -> bool {
        u32::try_from(index)
            .ok()
            .and_then(|shift| 1u64.checked_shl(shift))
            .is_some_and(|bit| self.matched & bit != 0)
    }
}

/// The one live message above the statusline: what it is, what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EchoView<'a> {
    pub kind: EchoKind,
    pub text: &'a str,
    pub second: Option<&'a str>,
    pub hints: &'a [KeyHint],
    pub right: Option<&'a str>,
}

/// Which source the echo reads, which decides its glyph and ink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoKind {
    /// A command's response, failed.
    Failed,
    /// A command's response.
    Message,
    /// Position in this pane's jump list.
    Trail,
    /// An interactive prompt expecting a key (e.g. `:s///c`).
    Question,
    Warning,
    Info,
    /// I/O activity.
    Io,
}

/// The recovery, blame, hover, hunk and welcome cards.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cards {
    /// The offer of an unsaved draft; it owns input until answered.
    pub recovery: Option<RecoveryOffer>,
    pub blame: Option<BlameView>,
    /// Prepared overlay for the current line, shared across relayouts.
    pub under: Option<std::sync::Arc<UnderCard>>,
    /// Under-line Git hunk preview overlay (#1057).
    pub hunk: Option<std::sync::Arc<HunkCard>>,
    /// First launch on an empty scratch buffer.
    pub welcome: Option<WelcomeView>,
}

/// First launch on an empty scratch buffer: borderless, no tildes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeView {
    /// Editor version shown beside the brand.
    pub version: &'static str,
    /// Optional working-tree summary shown beside `space g g` (e.g. `2 changed, 1 new`).
    pub git_summary: Option<String>,
    /// Optional previous place opened by pressing `enter`.
    pub last_here: Option<WelcomeLastHere>,
}

/// The "Last here" entry on the welcome screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeLastHere {
    /// Directory prefix ending with `/` if present, painted muted.
    pub dir: String,
    /// File name, painted in main text ink.
    pub name: String,
    /// One-based line number.
    pub line: usize,
    /// Additional buffers beyond the active one.
    pub more_buffers: usize,
}

/// An optional leading signature and prose, with byte offsets into the
/// same prepared text. Wrapping is a function of the active pane's width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnderCard {
    pub content: DocumentationView,
    pub signature_end: Option<usize>,
}

/// Under-line preview of one Git hunk (A5, #1057): title facts, diff lines
/// and display alignment. Placement and clipping happen through
/// [`geometry::under_line`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HunkCard {
    pub staged: bool,
    pub index: usize,
    pub total: usize,
    pub added: usize,
    pub deleted: usize,
    pub hunk: std::sync::Arc<strop_git::Hunk>,
    /// Active pane left inset in display cells (gutter + optional blame).
    pub inset: usize,
    /// Document tab width for expanding tabs inside diff rows.
    pub tab: usize,
}

/// The commit card for the cursor line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameView {
    pub short_sha: String,
    pub author: String,
    pub age: String,
    pub summary: String,
    pub line: usize,
    /// Whether the line is not committed yet: there is no commit to dive into.
    pub uncommitted: bool,
}

/// What `render` branches on before it paints any surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    /// The position belongs to the active source buffer, not a picker or virtual surface.
    pub source_position: bool,
    /// The geometry the view was prepared for.
    pub geometry: ViewGeometry,
    pub theme: ThemeId,
    /// The kind of picker that owns the frame, if one is open.
    pub picker: Option<strop_picker::Kind>,
    pub layout: PaneLayout,
    /// The window should route keys to a text field (an insert, the command
    /// line, a picker's query): a presentation shows its soft
    /// keyboard or input method from it, not from the mode.
    pub text_input: bool,
    /// The driven pane's document and the revision its window was prepared
    /// for; `None` without a pane.
    pub active: Option<ActivePane>,
}

/// Which pane is driven and which document it shows, as numbers a bridge can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivePane {
    /// The pane's stable identity: unique in the process, never reused.
    pub pane: u32,
    /// The document's generation and index, packed generation-high.
    pub document: u64,
    pub revision: u64,
}

/// Where the prepared panes and their dividers are, in cells.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaneLayout {
    pub active: usize,
    pub panes: Vec<CellRect>,
    pub dividers: Vec<CellRect>,
}

impl PaneLayout {
    /// The active pane's rect, if there is one.
    pub fn active_rect(&self) -> Option<CellRect> {
        self.panes.get(self.active).copied()
    }
}

/// The completion card: the window of candidates the card can show, plus
/// what its geometry depends on (the count, the widest candidate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionView {
    pub len: usize,
    pub selected: Option<usize>,
    /// The typed prefix the candidates complete.
    pub prefix: String,
    /// Display cells of `prefix`.
    pub prefix_cells: usize,
    /// The widest candidate (label plus detail), in cells, over all of them.
    pub widest: Option<usize>,
    /// Index of the first candidate in `rows`.
    pub first: usize,
    /// Candidates `first..first + rows.len()`, the most any card height
    /// can show around the selection.
    pub rows: Vec<CompletionItem>,
    /// The top-right note: a live action status, else why the list is partial.
    pub note: Option<&'static str>,
    /// What each provider is doing, shown while the list is empty.
    pub providers: Vec<ProviderLine>,
    pub documentation: Option<DocumentationView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub kind: &'static str,
    pub source: &'static str,
    pub detail: String,
    pub unsupported: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderLine {
    pub source: &'static str,
    pub state: &'static str,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentationView {
    pub text: String,
    pub spans: Vec<strop_syntax::Span>,
    pub truncated: bool,
}

impl CompletionView {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Candidate `index`, when it is inside the window.
    pub fn row(&self, index: usize) -> Option<&CompletionItem> {
        self.rows.get(index.checked_sub(self.first)?)
    }
}

/// The widest a which-key card label may be, in cells.
pub const LABEL_CELLS: usize = 18;

/// The insert completion chords, shared by the keymap's binding rows and
/// the completion key row so both always agree.
pub mod chords {
    /// Accept the chosen candidate.
    pub const ACCEPT: &str = "ctrl-y";
    /// Dismiss the card.
    pub const DISMISS: &str = "ctrl-e";
    /// Cycle candidates (indent/dedent with the menu closed).
    pub const CYCLE: &str = "tab s-tab";
}

/// The widest one segment of the modeline's scope path, in cells.
pub const SEGMENT_CAP: usize = 32;
