//! Merge-conflict row grounds and marker-line side annotations (0112 A8).
//! The worker already validated the markers and resolved side names on this
//! revision; paint applies the two side tints and keeps every ink readable.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use super::owner::Row;
use crate::block::Painted;
use crate::style::Tokens;
use strop_engine::view::ConflictRow;

/// Paint conflict markers and side grounds over an ordinary file row.
pub(super) fn apply(
    t: &Tokens,
    conflict: ConflictRow<'_>,
    row: &Row<'_>,
    painted: &mut Painted<'_>,
) {
    match conflict {
        ConflictRow::Start(ours_label) => {
            let bg = t.pair;
            painted.row_bg = Some(bg);
            painted.text = marker_spans(t, row.text, bg);
            let note = side_note("ours", marker_suffix(row.text, "<<<<<<<"), ours_label);
            painted.note = Some((note, Style::default().fg(t.readable(t.muted, bg)).bg(bg)));
        }
        ConflictRow::Ours => {
            painted.row_bg = Some(t.pair);
        }
        ConflictRow::Base => {
            let bg = t.surface;
            painted.row_bg = Some(bg);
            if starts_with_marker(row.text, "|||||||") {
                painted.text = marker_spans(t, row.text, bg);
                painted.note = Some((
                    "   base".into(),
                    Style::default().fg(t.readable(t.muted, bg)).bg(bg),
                ));
            }
        }
        ConflictRow::Separator => {
            let bg = painted.row_bg.unwrap_or(t.base);
            painted.text = marker_spans(t, row.text, bg);
        }
        ConflictRow::Theirs => {
            painted.row_bg = Some(t.diff.add_bg);
        }
        ConflictRow::End(theirs_label) => {
            let bg = t.diff.add_bg;
            painted.row_bg = Some(bg);
            painted.text = marker_spans(t, row.text, bg);
            let note = side_note("theirs", marker_suffix(row.text, ">>>>>>>"), theirs_label);
            painted.note = Some((note, Style::default().fg(t.readable(t.muted, bg)).bg(bg)));
        }
    }
}

fn marker_spans(
    t: &Tokens,
    text: ropey::RopeSlice<'_>,
    bg: ratatui::style::Color,
) -> Vec<Span<'static>> {
    vec![Span::styled(
        text.to_string(),
        Style::default()
            .fg(t.readable(t.diag.warning, bg))
            .add_modifier(Modifier::BOLD),
    )]
}

fn starts_with_marker(text: ropey::RopeSlice<'_>, marker: &str) -> bool {
    let line = text.to_string();
    line.strip_prefix(marker)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

fn marker_suffix(text: ropey::RopeSlice<'_>, marker: &str) -> String {
    let line = text.to_string();
    line.strip_prefix(marker)
        .map(str::trim)
        .unwrap_or_default()
        .to_owned()
}

fn side_note(side: &str, raw_marker: String, resolved: &str) -> String {
    if resolved.is_empty() || raw_marker == resolved {
        format!("   {side}")
    } else {
        format!("   {side}: {resolved}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_note_omits_duplicate_label_and_keeps_resolved_branch() {
        assert_eq!(side_note("ours", "HEAD".into(), "main"), "   ours: main");
        assert_eq!(side_note("theirs", "voided".into(), "voided"), "   theirs");
        assert_eq!(side_note("ours", String::new(), ""), "   ours");
    }
}
