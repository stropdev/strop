//! Shared editor world state and pure cross-feature types (#501, RFC D3).
//!
//! `world` sits strictly below `editor` and every feature reducer: it owns
//! shared data types and invariants and imports zero feature modules.

pub(crate) mod analysis;
pub(crate) mod cmdline;
mod core;
pub mod diagnostics;
pub mod document;
pub mod draft;
pub mod git;
pub mod input;
pub mod jumps;
pub mod matching;
pub mod observation;
pub mod panes;
pub(crate) mod privacy;
pub mod registers;
pub mod scope;
pub mod search;
pub mod snippet;
pub(crate) mod status;
pub(crate) mod structural_indent;
pub(crate) mod substitute;
pub mod tabs;
pub(crate) mod trace;
pub mod transact;
pub mod workspaces;

pub use diagnostics::DocumentDiagnostics;
pub(crate) use diagnostics::{CursorDiagnostic, DiagnosticsState};
pub use observation::Observation;

/// Session persistence policy (`Automatic` or `Disabled`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SessionPolicy {
    Automatic,
    Disabled,
}

/// Disjoint shared editor world state (`#501`, RFC D3).
///
/// Owns documents, panes, tabs, MRU, cwd, workspaces, mode, config,
/// session policy, viewport height, ephemeral message, diagnostics,
/// forensic tape, and monotonic session counters. Knows nothing about
/// feature reducers (`picker`, `git`, `lsp`, `completion`, `collect`,
/// `files`, `shell`, `editing`).
pub struct World {
    pub(crate) docs: strop_core::id::Arena<strop_core::id::DocumentKind, document::Document>,
    pub(crate) panes: Vec<panes::Pane>,
    pub(crate) active_pane: usize,
    pub(crate) tabs: tabs::Tabs,
    pub(crate) mru: Vec<strop_core::id::DocumentId>,
    pub(crate) cwd: std::path::PathBuf,
    pub(crate) workspaces: workspaces::WorkspaceRegistry,
    pub(crate) mode: Mode,
    pub(crate) config: crate::config::Config,
    pub(crate) state_dir: Option<std::path::PathBuf>,
    pub(crate) session_policy: SessionPolicy,
    pub(crate) view_rows: usize,
    pub(crate) message: String,
    pub(crate) diagnostics: DiagnosticsState,
    pub(crate) tape: std::rc::Rc<strop_core::trace::replay::Tape>,
    pub(crate) focus_epoch: u64,
    pub(crate) finishing: bool,
    pub(crate) generation: u64,
    pub(crate) should_quit: bool,
    pub(crate) needs_repaint: bool,
    pub(crate) in_session: bool,
    pub(crate) ctl_socket: Option<std::path::PathBuf>,
}

/// Editing mode of the active document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
    /// ctrl-v: the rectangle selection (0017).
    VisualBlock,
}

impl Mode {
    pub fn chip(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "V-LINE",
            Mode::VisualBlock => "V-BLOCK",
        }
    }
}

/// Who consumes the next key. Priority is fixed by `input_owner`'s
/// evaluation order: pending fields, pickers, transient cards, document.
/// A late hover/blame reply never steals a modal field's input or paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOwner {
    /// An open command line (`: / ? |`).
    Cmdline,
    /// An open `:s///c` question: the next key is its answer.
    SubstituteConfirm,
    /// The LSP hover card — a transient overlay.
    HoverCard,
    /// The Git hunk preview card — a transient under-line overlay (#1057).
    HunkCard,
    /// The blame card or its in-flight request — a transient overlay.
    BlameCard,
    /// An open picker (its fields are their own modal input).
    Picker,
    /// The recovery offer for a file with an earlier session's draft:
    /// modal until answered.
    RecoveryOffer,
    /// The undo-tree browser.
    UndoBrowser,
    /// The document itself: mode dispatch (insert/visual/normal).
    Document,
}

impl InputOwner {
    /// Transient overlays dismiss themselves and FORWARD the key in
    /// insert mode: an async reply can land mid-insert, and the next
    /// keystroke (Esc most painfully) must still land. Everywhere else
    /// overlays consume the key that dismisses them.
    pub(crate) fn forwards_in_insert(self) -> bool {
        matches!(self, Self::HoverCard | Self::HunkCard | Self::BlameCard)
    }
}

/// A remembered place (`gv` area, `gi` position) as Vim keeps it: a line
/// that follows line inserts and deletes, and a column that does not
/// move with edits on its line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinePos {
    row: usize,
    col: usize,
}

impl LinePos {
    pub(crate) fn at(buf: &strop_core::Buffer, offset: usize) -> Self {
        let (row, col) = buf.point_of(offset);
        Self { row, col }
    }

    /// The byte offset now, the column held within its line and its break.
    pub(crate) fn offset(self, buf: &strop_core::Buffer) -> usize {
        let start = buf.line_start(self.row);
        let next_row = self.row.saturating_add(1);
        let next = if next_row < buf.len_lines() {
            buf.line_start(next_row)
        } else {
            buf.len_bytes()
        };
        start.saturating_add(self.col).min(next)
    }

    /// Follow one edit's rows (before its own line numbers shift).
    /// `opens_lines`: the edit only inserted whole lines at column 0 of
    /// row `old_end`, so the line that was there is now below them.
    pub(crate) fn through_edit(&mut self, old_end: usize, new_end: usize, opens_lines: bool) {
        self.row = if self.row > old_end || (opens_lines && self.row == old_end) {
            // `row > old_end`, so the difference is at least one.
            self.row.abs_diff(old_end).saturating_add(new_end)
        } else {
            self.row.min(new_end)
        };
    }
}
