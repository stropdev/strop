//! The `View`: what painting reads, as one immutable value (#502, SESS-10).
//! Built after preparation by [`view`], one surface at a time as
//! `strop-view` stops reading the `Editor`; a surface that is here is
//! painted from this value alone.

use strop_paint::{TabEntry, TabLine, View};

use super::{tabs, Editor};

mod cards;
mod cmdline;
mod directory;
mod echo;
mod focus;
mod keycards;
mod keyrow;
mod marks;
mod overlays;
mod panes;
mod picker;
mod source;
mod status;
pub(crate) use status::terminal_parts;

pub use cards::cards;
pub use cmdline::cmdline_view;
pub use echo::{active_caret, caret_cell, echo_view};
pub use focus::text_input;
pub use keycards::{completion_view, which_key};
pub use keyrow::bottom_row;
pub use panes::pane_body;
pub use status::chip;

/// The view of `editor` as it stands after preparation.
pub fn view(editor: &Editor) -> View<'_> {
    View {
        tab_line: tab_line(editor),
        bottom: bottom_row(editor),
        cmdline: cmdline_view(editor),
        echo: echo_view(editor),
        caret: active_caret(editor),
        cards: cards(editor),
        focus: focus::focus(editor),
        which_key: which_key(editor),
        completion: completion_view(editor),
        has_panes: !editor.panes().is_empty(),
        now: editor.tape().now().unix_seconds,
        picker: picker::picker_view(editor),
        undo: editor.undo_view(),
        panes: panes::panes(editor),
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

/// The name of the current tab's document and whether the tab has unsaved changes: the window's
/// title (#533), from the same entry the tab line shows.
pub fn window_title(editor: &Editor) -> (String, bool) {
    let line = tab_line(editor);
    line.tabs
        .get(line.current)
        .map_or_else(Default::default, |tab| (tab.name.clone(), tab.unsaved))
}

pub(super) fn tab_line(editor: &Editor) -> TabLine {
    let count = tabs::count(editor);
    let tabs = (0..count)
        .filter_map(|index| {
            let summary = tabs::summary(editor, index)?;
            let document = editor.document(summary.document)?;
            let root = document
                .buf()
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
