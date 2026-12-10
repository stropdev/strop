//! The command line's data: the typed line, the right-hand note and the
//! menu, so that `strop-view` only lays them out.

use strop_paint::{CmdlineView, MenuItem, MenuView};

use super::super::{Editor, SubstitutePreviewState};
use super::chip;

/// Whether the command line owns the bottom row and the caret.
pub(super) fn is_open(editor: &Editor) -> bool {
    !editor.picker_open() && editor.cmdline_sigil().is_some()
}

/// The command line of `editor`, when one is open.
pub fn cmdline_view(editor: &Editor) -> Option<CmdlineView> {
    if !is_open(editor) {
        return None;
    }
    let line = editor.cmdline();
    let (note, error) = right_side(editor);
    Some(CmdlineView {
        chip: chip(editor),
        text: line.text().to_owned(),
        cursor: line.cursor(),
        sigil: line.sigil(),
        note,
        error,
        menu: editor.cmdline_menu().map(|menu| MenuView {
            kind: menu.kind(),
            title: menu.title().to_owned(),
            note: menu.note().map(str::to_owned),
            anchor: menu.anchor(),
            selected: menu.selected(),
            rows: menu
                .rows()
                .iter()
                .map(|row| MenuItem {
                    label: row.label().to_owned(),
                    abbrev: row.abbrev().to_owned(),
                    doc: row.doc().to_owned(),
                    key: row.key(),
                    matched: row.matched,
                    modified: row.modified(),
                })
                .collect(),
        }),
    })
}

/// What the right side says, and whether it is an error.
fn right_side(editor: &Editor) -> (String, bool) {
    if let Some(state) = editor.substitute_preview() {
        return match state {
            SubstitutePreviewState::Ready(preview) => (preview.summary(), false),
            SubstitutePreviewState::Resolving => ("resolving…".into(), false),
            SubstitutePreviewState::NoTarget => ("pattern not found".into(), false),
            SubstitutePreviewState::Incomplete(_) => (usage(editor), false),
            SubstitutePreviewState::Invalid(error) => (format!("invalid: {error}"), true),
            SubstitutePreviewState::Unavailable(error) => (error, true),
        };
    }
    match editor.cmdline_range() {
        Some(Err(error)) => return (error.to_owned(), true),
        Some(Ok((first, last))) => {
            let count = last.saturating_add(1).saturating_sub(first);
            let (from, to) = (first.saturating_add(1), last.saturating_add(1));
            let lines = if first == last {
                format!("{from}")
            } else {
                format!("{from}–{to}")
            };
            return (
                format!(
                    "{lines} · {count} line{}",
                    if count == 1 { "" } else { "s" }
                ),
                false,
            );
        }
        _ => {}
    }
    if matches!(editor.cmdline_sigil(), Some('/' | '?')) {
        return match editor.current_search_query() {
            Ok(Some(query)) => match editor.search_summary(&query) {
                Some(Ok(summary)) => (
                    format!(
                        "{} match{}",
                        summary.count,
                        if summary.count == 1 { "" } else { "es" }
                    ),
                    false,
                ),
                Some(Err(error)) => (error.to_string(), true),
                None => ("searching…".into(), false),
            },
            Ok(None) => (String::new(), false),
            Err(error) => (error.to_string(), true),
        };
    }
    (usage(editor), false)
}

fn usage(editor: &Editor) -> String {
    editor.cmdline_usage().unwrap_or_default().to_owned()
}
