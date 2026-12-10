//! The `View`: what painting reads, as one immutable value (#502, SESS-10).
//! Built after preparation by [`View::of`], one surface at a time as
//! `strop-view` stops reading the `Editor`; a surface that is here is
//! painted from this value alone.

use super::{tabs, Editor};

mod cards;
mod cmdline;
pub use cards::{cards, BlameView, Cards};
mod echo;
mod focus;
mod keycards;
pub use echo::{active_caret, caret_cell, echo_view, EchoKind, EchoView};
pub use focus::{text_input, Focus, PaneLayout};
pub use keycards::{
    completion_view, which_key, CompletionItem, CompletionView, DocumentationView, ProviderLine,
};
mod status;
pub use cmdline::{cmdline_view, CmdlineView, MenuItem, MenuView};
pub use status::{chip, status_line, Chip, ChipTone, ServiceBadge, StatusLine};

/// Everything painted from a value rather than from the `Editor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// The tab line: one entry per tab page, and the current one.
    pub tab_line: TabLine,
    /// The modeline; `None` when there is no pane or the command line has
    /// the row.
    pub status: Option<StatusLine>,
    /// The command line, while one is open; it has the bottom row.
    pub cmdline: Option<CmdlineView>,
    /// The live message row above the statusline.
    pub echo: Option<EchoView>,
    /// The active pane's caret cell, if it is on screen.
    pub caret: Option<(u16, u16)>,
    /// The recovery, blame, hover and welcome cards.
    pub cards: Cards,
    /// What `render` branches on before it paints a surface.
    pub focus: Focus,
    /// The pending-key card.
    pub which_key: Option<super::cards::Card>,
    /// The insert-completion card.
    pub completion: Option<CompletionView>,
    /// Whether there is any pane to paint.
    pub has_panes: bool,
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

impl View {
    /// The view of `editor` as it stands after preparation.
    pub fn of(editor: &Editor) -> Self {
        Self {
            tab_line: tab_line(editor),
            status: status_line(editor),
            cmdline: cmdline_view(editor),
            echo: echo_view(editor),
            caret: active_caret(editor),
            cards: cards(editor),
            focus: focus::focus(editor),
            which_key: which_key(editor),
            completion: completion_view(editor),
            has_panes: !editor.panes().is_empty(),
        }
    }
}

/// The last `/` component of a pane title's name; a folder keeps its `/`.
fn last_component(label: &str) -> &str {
    let trimmed = label.strip_suffix('/').unwrap_or(label);
    trimmed
        .rfind('/')
        .and_then(|slash| label.get(slash.saturating_add(1)..))
        .unwrap_or(label)
}

fn tab_line(editor: &Editor) -> TabLine {
    let count = tabs::count(editor);
    let tabs = (0..count)
        .filter_map(|index| {
            let summary = tabs::summary(editor, index)?;
            let document = editor.document(summary.document)?;
            let root = document
                .buf
                .path
                .as_deref()
                .and_then(|path| {
                    editor.workspace_root_path(&strop_workspace::Filesystem::Local, path)
                })
                .unwrap_or(editor.cwd());
            Some(TabEntry {
                number: index.saturating_add(1),
                name: last_component(&document.label(root)).to_owned(),
                more: summary.panes.saturating_sub(1),
                unsaved: summary.unsaved,
            })
        })
        .collect();
    TabLine {
        tabs,
        current: tabs::current(editor),
    }
}
