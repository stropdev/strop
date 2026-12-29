//! strop-picker: the one picker component (0001 pillar 1, 0003 §2).
//! Model + scoring + streaming sources. Rendering lives in the binary;
//! this crate never draws.
#![deny(unreachable_pub)]

mod catalog;
pub use catalog::Catalog;
pub mod query;
pub use query::{ItemFacts, SymbolRow};
pub mod rank;
pub use rank::{FilterRequest, Ranking, RankingEvent, RankingWorker, Row};
mod evidence;
pub mod io;
pub use evidence::{ProjectFacts, SymbolEvidence};
mod jumps;
pub use jumps::JumpRow;
mod line_edit;
mod open;
pub use open::OpenRow;
mod replacer;
pub use replacer::{replace_span, Replacer};
mod score;
mod source;
mod workset;
pub use workset::WorksetSnapshot;

pub use line_edit::LineEdit;

pub use score::fuzzy_score;
pub use source::catalog::{GitBoundary, Project, WarmHint, WarmProject, FAMILIES};
pub use source::{
    display_path, row_bytes, BatchError, BatchProgress, DiskShard, Flow, InventoryGuard,
    InventoryRoot, ItemBatch, PickerMsg, SearchHost, SelectionPolicy, SourceSink, SourceSnapshot,
    StreamSender, BACKLOG_BYTES, RG_PROTECTED_ARGS,
};

use std::path::PathBuf;

/// A syntax outline reports byte columns; a server reports columns in
/// its negotiated encoding. Keep that distinction until the target opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SymbolColumn {
    Byte(strop_core::id::ByteColumn),
    Server {
        server: strop_lsp::ServerId,
        encoding: strop_lsp::PositionEncoding,
        column: strop_lsp::ServerColumn,
    },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Payload {
    /// A file path relative to the working directory.
    #[serde(with = "strop_core::path_serde")]
    File(PathBuf),
    /// An open document (stable generational id, 0014 wave 2).
    Buffer(strop_core::id::DocumentId),
    /// A content hit with resolved namespace identity and 1-based source coordinates.
    Grep {
        location: strop_core::workspace::ResourceLocation,
        line: usize,
        col: usize,
        match_len: usize,
        line_text: std::sync::Arc<str>,
    },
    /// A declaration's exact target (zero-based).
    Symbol {
        location: strop_core::workspace::ResourceLocation,
        line: strop_core::id::LineIndex,
        column: SymbolColumn,
    },
    /// A location on a validated remote endpoint. The native path can never
    /// be previewed or opened as an analogous local file.
    Remote {
        endpoint: strop_core::workspace::RemoteEndpoint,
        #[serde(with = "strop_core::path_serde")]
        path: PathBuf,
        line: usize,
        col: usize,
    },
    /// Select an exact project root in its existing filesystem namespace.
    WorkspaceRoot(strop_core::workspace::ResourceLocation),
    /// Explicitly chosen SSH directory, never an analogous local path.
    RemoteDirectory(strop_core::workspace::RemoteFile),
    /// Connect directly to a parsed destination (`Some`), or switch the
    /// same modal picker to its new-address field (`None`, `Add a host…`).
    RemoteConnect(Option<strop_core::workspace::RemoteLocation>),
    /// Index into the editor's captured `Space a` list (its typed owners
    /// never cross the picker).
    Action(usize),
    /// A jumplist entry: document + byte offset (0047 §2).
    Jump {
        document: strop_core::id::DocumentId,
        offset: usize,
    },
    /// A `:tab-size` selector row (0051 R08).
    IndentChoice(IndentChoice),
    /// A `:theme` selector row (0.42.0): one compiled-in palette.
    ThemeChoice(strop_core::theme::ThemeId),
    /// An engine-appended per-project status row (0063 §2): the
    /// absolute project root. Informational chrome, never a symbol
    /// candidate; accepting opens the root as a directory.
    ProjectStatus(#[serde(with = "strop_core::path_serde")] PathBuf),
    /// A `Space g b` row: a branch to switch to, or the pinned
    /// "create from the typed name" row.
    Branch(BranchChoice),
}

/// What a branch-picker row does when accepted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BranchChoice {
    /// `git switch <name>`.
    Switch(String),
    /// `git switch -c <the typed filter text>`.
    Create,
}

/// A `:tab-size` selector row's action (0051 R08): the width/style
/// override the row applies to the current buffer, or Auto to clear it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum IndentChoice {
    /// A common width in spaces.
    Width(usize),
    /// Clear the width override (detect/configure).
    AutoWidth,
    /// Force spaces.
    Spaces,
    /// Force tabs.
    Tabs,
    /// Clear the style override (detect/configure).
    AutoStyle,
    /// The width typed into the filter field, validated on accept.
    CustomWidth,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Item {
    /// What the results list renders.
    pub text: String,
    pub payload: Payload,
    /// A short visual chip rendered before the text (symbol kind, e.g.
    /// `fn`/`struct`) — plain text, colored by the renderer; None for
    /// ordinary rows. A symbol's chip is the kind table's own text, so a
    /// symbol row allocates none.
    pub badge: Option<std::borrow::Cow<'static, str>>,
    /// What filters judge besides the text (0109): a row's path, kind
    /// and the parts of its text that name it.
    #[serde(default)]
    pub facts: query::ItemFacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The jumplist as a menu (0047 §2).
    Jumps,
    /// A language server's document symbols (0047 §1).
    Symbols,
    /// Every declaration in the opened scope: syntax-fallback tier now
    /// (0063 §2), language servers merge in as they warm up.
    WorkspaceSymbols,
    Files,
    Buffers,
    /// One content-search workspace with an optional replacement facet.
    Search,
    /// Editor-computed items (LSP diagnostics, 0009 §3).
    Diagnostics,
    /// LSP location lists (references/implementation/…): same
    /// payload shape as grep rows, title set per request.
    Locations,
    RemoteHosts,
    RemoteAddress,
    /// `Space a`: one list of typed owners — feedback recoveries,
    /// terminal controls, filesystem operations and code actions (0043).
    Actions,
    /// The `:tab-size` indent selector (0051 R08).
    TabSize,
    /// The `:theme` palette selector (0.42.0).
    Theme,
    /// `Space g b`: local and remote branches.
    Branches,
}

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Kind::Files => " files ",
            Kind::Buffers => " buffers ",
            Kind::Search => " search ",
            Kind::Locations => " locations ",
            Kind::Diagnostics => " diagnostics ",
            Kind::RemoteHosts => " remote host ",
            Kind::Jumps => " jumps ",
            Kind::TabSize => " tab size ",
            Kind::Theme => " theme ",
            Kind::Branches => " branches ",
            Kind::Symbols => " symbols ",
            Kind::WorkspaceSymbols => " workspace symbols ",
            Kind::RemoteAddress => " connect to remote ",
            Kind::Actions => " actions ",
        }
    }
}

/// The pickers `Editor::open_picker` builds itself: each one opens from
/// the editor's own state or from a stream it launches. Every other
/// [`Kind`] opens through its own entry point (the jumplist, the tab-size
/// and theme selectors, branches, actions, diagnostics, location lists,
/// remote destinations), so the argument type cannot name a picker the
/// opener has no way to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    Files,
    Buffers,
    Search,
    Symbols,
    WorkspaceSymbols,
}

impl Listing {
    pub const ALL: [Listing; 5] = [
        Listing::Files,
        Listing::Buffers,
        Listing::Search,
        Listing::Symbols,
        Listing::WorkspaceSymbols,
    ];

    pub fn kind(self) -> Kind {
        match self {
            Listing::Files => Kind::Files,
            Listing::Buffers => Kind::Buffers,
            Listing::Search => Kind::Search,
            Listing::Symbols => Kind::Symbols,
            Listing::WorkspaceSymbols => Kind::WorkspaceSymbols,
        }
    }
}

/// Which text field owns input in the Search workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Search,
    Replace,
}

/// A ranking normally transfers its vector to the picker. An unchanged
/// document outline instead borrows its precomputed empty-query listing.
#[derive(Debug)]
pub enum Rows {
    Ranked(Vec<Row>),
    Prepared(std::sync::Arc<Vec<Row>>),
}

impl std::ops::Deref for Rows {
    type Target = [Row];
    fn deref(&self) -> &[Row] {
        match self {
            Self::Ranked(rows) => rows,
            Self::Prepared(rows) => rows,
        }
    }
}

/// Picker input and immutable catalog ownership. Scoring is worker work; the UI
/// installs a checked ranking and renders only its visible rows.
pub struct Picker {
    pub kind: Kind,
    pub input: LineEdit,
    /// Replacement is a presentation/edit-intent facet, not another dataset.
    pub replace_input: LineEdit,
    pub replacement_visible: bool,
    pub field: Field,
    workset: workset::Workset,
    pub items: Catalog,
    pub rows: Rows,
    match_columns: Vec<u32>,
    pub selected: usize,
    /// True once the user has moved the bar for the current query. Until
    /// then every installed ranking leaves the bar on its resting row —
    /// the top one — so a streaming catalog can never slide a different
    /// file under Enter (0093 §3.1). A moved bar follows its item.
    selection_moved: bool,
    /// The resting row while the query is empty. Files skips non-file
    /// rows when there is no previous file to put first.
    pub resting_row: usize,
    /// First logical result in the viewport, independent of replacement visibility.
    pub scroll_top: usize,
    /// Streaming sources: true while the worker may still send.
    pub streaming: bool,
    /// A source error (rg's stderr, a dead worker): sticky in the card —
    /// the transient modeline clears on the next keystroke, this doesn't.
    /// An error blocks accepting results.
    pub error: Option<String>,
    /// A successful source's advisory (rg's exit-0 stderr chatter, e.g.
    /// a malformed ignore line): displayed like the error headline, but
    /// the streamed results remain valid and accepting stays possible
    /// (0051 §3: named boundaries, not blocked operations).
    pub warning: Option<String>,
    /// Leading catalog items that filtering never hides and always rank
    /// first (e.g., RemoteHosts' synthetic `Connect to ssh://<target>` row).
    pub pinned_head: usize,
    /// Trailing catalog items that filtering never hides (pinned_tail).
    pub pinned_tail: usize,
    /// The pinned tail's owned rows (0063 §2 project statuses): every
    /// append re-seats them at the catalog end so late source rows never
    /// bury them, and clearing results preserves them.
    pinned: Vec<Item>,
    /// The ranking needle when it differs from the raw input (0051:
    /// qualifiers never fuzzy-match paths — only the free text ranks).
    pub rank_query: Option<String>,
    pub rank_mode: rank::MatchMode,
    /// The query whose filters the ranking pass applies to each row
    /// (0109 §3.2d); None when the source already applied them.
    pub filter: Option<std::sync::Arc<query::SearchQuery>>,
    /// What the user reached for lately, best first (0093 §3.4): open
    /// buffers, then frecent files. It orders the empty query and nudges
    /// equal matches; it never admits a row the query rejects.
    pub priors: rank::Priors,
    open: open::Open,
    jumps: Vec<JumpRow>,
}

impl Picker {
    pub fn new(kind: Kind, items: Vec<Item>, streaming: bool) -> Self {
        let mut p = Self {
            kind,
            input: LineEdit::default(),
            replace_input: LineEdit::default(),
            replacement_visible: false,
            field: Field::Search,
            workset: workset::Workset::default(),
            items: Catalog::default(),
            rows: Rows::Ranked(Vec::new()),
            match_columns: Vec::new(),
            selected: 0,
            selection_moved: false,
            resting_row: 0,
            scroll_top: 0,
            streaming,
            error: None,
            warning: None,
            pinned_head: 0,
            pinned_tail: 0,
            pinned: Vec::new(),
            rank_query: None,
            rank_mode: rank::MatchMode::default(),
            filter: None,
            priors: rank::Priors::default(),
            open: open::Open::default(),
            jumps: Vec::new(),
        };
        p.append(items);
        p
    }

    pub fn search(items: Vec<Item>, streaming: bool, replacement_visible: bool) -> Self {
        let mut picker = Self::new(Kind::Search, items, streaming);
        picker.replacement_visible = replacement_visible;
        picker
    }

    /// Presentation-only: both parked editors retain text, caret and modal state.
    pub fn toggle_replacement(&mut self) {
        debug_assert_eq!(self.kind, Kind::Search);
        self.replacement_visible = !self.replacement_visible;
        self.field = if self.replacement_visible {
            Field::Replace
        } else {
            Field::Search
        };
    }

    pub fn reveal_selected(&mut self, visible: usize) {
        self.scroll_top = strop_kernel::viewport::follow(
            self.scroll_top,
            self.selected,
            visible,
            self.rows.len(),
        );
    }

    pub fn push_char(&mut self, c: char) {
        self.input.insert_char(c);
    }

    pub fn pop_char(&mut self) {
        self.input.backspace();
    }

    /// Replace-mode second field input.
    pub fn push_replace_char(&mut self, c: char) {
        self.replace_input.insert_char(c);
    }

    /// Bracketed paste into the focused field at its caret — one text
    /// payload, never keystrokes, and valid in either field mode (the
    /// ex line's pending reducer pastes the same way). Returns true
    /// when the search field changed, so the glue refreshes results.
    pub fn paste(&mut self, text: &str) -> bool {
        let search = self.field == Field::Search;
        self.active_field().insert_str(text);
        search
    }

    pub fn pop_replace_char(&mut self) {
        self.replace_input.backspace();
    }

    /// The focused field's edit state — the engine's field machine
    /// drives normal-mode grammar through this handle.
    pub fn active_field(&mut self) -> &mut LineEdit {
        match self.field {
            Field::Search => &mut self.input,
            Field::Replace => &mut self.replace_input,
        }
    }

    /// Esc in a picker field enters normal mode (rootle's input boxes);
    /// Esc again closes — the editor calls picker_normal() to decide.
    pub fn enter_normal(&mut self) {
        self.active_field().normal = true;
    }

    pub fn input_normal(&self) -> bool {
        match self.field {
            Field::Search => &self.input,
            Field::Replace => &self.replace_input,
        }
        .normal
    }

    /// Arrow-key caret moves work in both modes, on the focused field.
    pub fn caret_left(&mut self) {
        self.active_field().move_left();
    }

    pub fn caret_right(&mut self) {
        self.active_field().move_right();
    }

    /// Field movement never moves either editor's parked caret.
    pub fn toggle_field(&mut self) {
        self.field = match self.field {
            Field::Search => Field::Replace,
            Field::Replace => Field::Search,
        };
    }

    /// Exclude/include the selected row from the apply set (0007 §2).
    pub fn toggle_excluded(&mut self) -> bool {
        self.rows
            .get(self.selected)
            .is_some_and(|row| self.workset.toggle_row(&self.items[row.item].payload))
    }

    /// File exclusion preserves each match's individual decision.
    pub fn toggle_file_excluded(&mut self) -> bool {
        self.rows
            .get(self.selected)
            .is_some_and(|row| self.workset.toggle_file(&self.items[row.item].payload))
    }

    /// True when the item is out of the apply set (row or file).
    pub fn is_excluded(&self, item: usize) -> bool {
        self.workset.is_excluded(&self.items[item].payload)
    }

    /// The included, currently published workset shared by Collect and Review.
    pub fn accepted(&self) -> impl Iterator<Item = &Item> {
        self.rows
            .iter()
            .filter(|row| !self.is_excluded(row.item))
            .map(|row| &self.items[row.item])
    }

    pub fn filter_request(&self) -> FilterRequest {
        FilterRequest {
            catalog: self.items.clone(),
            query: self
                .rank_query
                .clone()
                .unwrap_or_else(|| self.input.text().to_string()),
            upstream_filtered: self.kind == Kind::Search,
            pinned_head: self.pinned_head,
            pinned_tail: self.pinned_tail,
            mode: self.rank_mode.clone(),
            filter: self.filter.clone(),
            paths: self.kind.schema().bare == query::Bare::FuzzyPath,
            priors: self.priors.clone(),
        }
    }

    pub fn install_ranking(&mut self, ranking: Ranking) -> bool {
        if ranking.item_count() != self.items.len() {
            return false;
        }
        let rows = ranking.rows;
        let last = rows.len().saturating_sub(1);
        if self.selection_moved {
            let selected = self.rows.get(self.selected).map(|row| row.item);
            let top = self.rows.get(self.scroll_top).map(|row| row.item);
            let locate = |item: Option<usize>, fallback: usize| {
                item.and_then(|item| {
                    rows.get(item)
                        .filter(|row| row.item == item)
                        .map(|_| item)
                        .or_else(|| rows.iter().position(|row| row.item == item))
                })
                .unwrap_or_else(|| fallback.min(last))
            };
            self.selected = locate(selected, self.selected);
            self.scroll_top = locate(top, self.scroll_top);
        } else {
            self.selected = if let Some(index) = self.open.after_close {
                index.min(last)
            } else if self.input.text().is_empty() {
                self.resting_row.min(last)
            } else {
                0
            };
            self.scroll_top = 0;
        }
        self.rows = Rows::Ranked(rows);
        self.match_columns = ranking.columns;
        true
    }

    /// Put the bar on a row on the user's behalf (a restored view): it
    /// then follows that item across re-ranks like any moved bar.
    pub fn select(&mut self, row: usize) {
        self.selected = row;
        self.selection_moved = true;
    }

    pub fn match_columns(&self, row: &Row) -> &[u32] {
        &self.match_columns[row.matches.clone()]
    }

    pub fn clear_results(&mut self) {
        self.rows = Rows::Ranked(Vec::new());
        self.match_columns.clear();
        self.selected = 0;
        self.selection_moved = false;
        self.scroll_top = 0;
    }

    pub fn clear_items(&mut self) {
        self.clear_catalog();
        self.workset = workset::Workset::default();
    }

    /// Refresh the same query without transferring index-based decisions.
    pub fn refresh_items(&mut self) {
        self.clear_catalog();
        self.workset.begin_refresh();
    }

    /// Results clear; the pinned tail (0063 §2 project statuses) is
    /// chrome owned by the engine, not results — it survives.
    fn clear_catalog(&mut self) {
        let pinned_from = self.items.len().saturating_sub(self.pinned.len());
        self.items = self.items.split_off(pinned_from);
        self.pinned_head = 0;
        self.jumps.clear();
        self.clear_results();
    }

    pub fn finish_workset_refresh(&mut self) -> usize {
        self.workset.finish_refresh()
    }

    pub fn excluded_count(&self) -> usize {
        self.workset.count()
    }
    /// Distinct Search files with at least one included hit.
    pub fn included_file_count(&self) -> usize {
        self.workset.included_file_count()
    }
    pub fn file_match_count(&self, item: usize) -> Option<usize> {
        self.workset.file_count(&self.items.get(item)?.payload)
    }
    pub fn workset_snapshot(&self) -> WorksetSnapshot {
        self.workset.snapshot()
    }

    pub fn append(&mut self, items: Vec<Item>) {
        // Source rows never bury the pinned tail (0063 §2): pop it,
        // append, re-seat.
        if !self.pinned.is_empty() {
            let unpinned = self.items.len().saturating_sub(self.pinned.len());
            self.items.truncate(unpinned);
        }
        for item in &items {
            self.workset.observe(&item.payload);
        }
        self.items.append(items);
        if !self.pinned.is_empty() {
            self.items.append(self.pinned.clone());
        }
    }

    /// Remove the previous semantic tier, retaining syntax rows and chrome.
    pub fn truncate_results(&mut self, len: usize) {
        self.clear_results();
        self.items.truncate(len);
        if !self.pinned.is_empty() {
            self.items.append(self.pinned.clone());
        }
    }

    /// Replace the pinned tail (0063 §2 per-project status rows):
    /// engine-owned chrome that filtering never hides and later source
    /// appends never bury. Replaces, never stacks — the caller rebuilds
    /// the full set from its own map on every change. Installed rows are
    /// invalidated synchronously because their indices may not address
    /// the replacement catalog; the caller schedules the next ranking.
    pub fn set_pinned(&mut self, items: Vec<Item>) {
        self.clear_results();
        let unpinned = self.items.len().saturating_sub(self.pinned.len());
        self.items.truncate(unpinned);
        for item in &items {
            self.workset.observe(&item.payload);
        }
        self.pinned_tail = items.len();
        self.pinned = items;
        self.items.append(self.pinned.clone());
    }

    /// Replace or clear the single pinned head item (e.g., RemoteHosts'
    /// synthetic `Connect to ssh://<target>` row). Installed rows are
    /// invalidated synchronously; the caller schedules the next ranking.
    pub fn set_pinned_head(&mut self, item: Option<Item>) {
        if self.pinned_head > 0 {
            for _ in 0..self.pinned_head {
                self.items.pop_front();
            }
            self.pinned_head = 0;
            self.clear_results();
        }
        if let Some(item) = item {
            self.items.push_front(item);
            self.pinned_head = 1;
            self.clear_results();
        }
    }

    pub fn move_by(&mut self, delta: i32) {
        if self.rows.is_empty() {
            return;
        }
        let n = self.rows.len() as i32;
        self.selected = ((self.selected as i32 + delta).rem_euclid(n)) as usize;
        self.selection_moved = true;
    }

    pub fn current(&self) -> Option<&Item> {
        self.rows.get(self.selected).map(|r| &self.items[r.item])
    }
}

#[cfg(test)]
mod tests;
