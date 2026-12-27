//! The which-key and completion cards' data.

use strop_paint::{Card, CompletionItem, CompletionView, DocumentationView, ProviderLine};

use super::super::cards::pending_card;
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

/// A method call supplies the receiver. The declaration in the documentation
/// keeps it, but it is not a parameter the caller has to type.
fn call_detail(kind: &str, signature: &str) -> String {
    if kind == "method" {
        for receiver in ["(&mut self", "(&self", "(self"] {
            if let Some(tail) = signature.strip_prefix(receiver) {
                if tail.starts_with(')') {
                    return format!("({tail}");
                }
                if let Some(params) = tail.strip_prefix(',') {
                    return format!("({}", params.trim_start());
                }
            }
        }
    }
    signature.to_owned()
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
    let rows: Vec<_> = (first..first.saturating_add(MENU_ROWS))
        .filter_map(|index| menu.row(index))
        .map(|row| {
            let (name, signature) = row.signature();
            CompletionItem {
                label: name.to_owned(),
                kind: row.kind,
                source: row.source,
                detail: call_detail(row.kind, signature),
                unsupported: row.unsupported,
            }
        })
        .collect();
    let widest = rows
        .iter()
        .map(|row| {
            let detail = row.unsupported.unwrap_or(&row.detail);
            scope_cells(&row.label)
                .saturating_add(scope_cells(detail))
                .saturating_add(scope_cells(row.kind))
        })
        .max();
    let prefix: String = menu.prefix().chars().collect();
    Some(CompletionView {
        len,
        selected,
        prefix_cells: strop_core::layout::RopeGraphemes::new(menu.displayed, 1)
            .map(|(span, _)| span.width)
            .sum(),
        prefix,
        widest,
        first,
        rows,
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
