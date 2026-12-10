//! The command line's data: the typed line, the right-hand note and the
//! menu, so that `strop-view` only lays them out.

use super::super::{Editor, MenuKind, SubstitutePreviewState};
use super::{chip, Chip};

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
