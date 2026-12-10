//! The which-key and completion cards' data.

use super::super::cards::{pending_card, Card};
use super::super::{scope_cells, Editor};

/// The rows of the completion list the card shows at most.
const MENU_ROWS: usize = 6;

/// The pending-key card, unless a picker owns the frame.
pub fn which_key(editor: &Editor) -> Option<Card> {
    if editor.picker_open() {
        return None;
    }
    pending_card(editor)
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

pub fn completion_view(editor: &Editor) -> Option<CompletionView> {
    let menu = editor.completion_menu()?;
    let len = menu.len();
    let selected = menu.selected();
    // the window `first_visible` picks for the tallest card; a shorter card
    // starts later and ends no later
    let first = selected
        .map_or(0, |index| index.saturating_sub(MENU_ROWS.saturating_sub(1)))
        .min(len.saturating_sub(MENU_ROWS));
    let item = |row: super::super::CompletionRow<'_>| CompletionItem {
        label: row.label.to_owned(),
        kind: row.kind,
        source: row.source,
        detail: row.detail.to_owned(),
        unsupported: row.unsupported,
    };
    let widest = (0..len)
        .filter_map(|index| menu.row(index))
        .map(|row| {
            let detail = row.unsupported.unwrap_or(row.detail);
            scope_cells(row.label).saturating_add(if detail.is_empty() {
                0
            } else {
                scope_cells(detail).saturating_add(2)
            })
        })
        .max();
    let prefix: String = menu.prefix().chars().collect();
    Some(CompletionView {
        len,
        selected,
        prefix_cells: strop_core::layout::RopeGraphemes::new(menu.prefix(), 1)
            .map(|(span, _)| span.width)
            .sum(),
        prefix,
        widest,
        first,
        rows: (first..first.saturating_add(MENU_ROWS))
            .filter_map(|index| menu.row(index))
            .map(item)
            .collect(),
        note: menu.action_status().or(if menu.incomplete() {
            Some("incomplete")
        } else if menu.limited() {
            Some("limited")
        } else {
            None
        }),
        providers: menu
            .providers()
            .into_iter()
            .map(|provider| ProviderLine {
                source: provider.source,
                state: provider.state,
                explanation: provider.explanation.to_owned(),
            })
            .collect(),
        documentation: menu.documentation().map(|doc| DocumentationView {
            text: doc.text.to_owned(),
            spans: doc.spans.to_vec(),
            truncated: doc.truncated,
        }),
    })
}
