//! The command line (plan 0110 §3.1): while a `: / ? |` line is open it
//! is the bottom row — the modeline's own row. The mode chip keeps its
//! ten cells, the typed line takes the path's place, and the right side
//! says one thing, muted: an error (in error ink), the `:s` summary, the
//! `/` match count, or the command's usage. The menu hangs above the row
//! (`menu.rs`). Nothing here parses or ranks: it reads the engine.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_paint::CmdlineView;

use super::style::Tokens;
use strop_paint::clip::{clip_end, width};

mod menu;
#[cfg(test)]
mod tests;

/// Cells between the chip and the line, and before the right side.
const GAP: usize = 2;

/// Draw the row (and the menu above it). Returns nothing when no line is
/// open; the modeline draws instead.
pub(super) fn render(
    view: Option<&CmdlineView>,
    t: &Tokens,
    frame: &mut Frame,
    area: Rect,
    cursor: &mut Option<(u16, u16)>,
) {
    let Some(view) = view else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }
    let row = Rect {
        y: area.bottom().saturating_sub(1),
        height: 1,
        ..area
    };
    let cells = usize::from(row.width);
    let (chip, chip_color) = super::statusline::chip::chip(&view.chip, t);
    let chip_cells = width(&chip).min(cells);
    let mut spans = vec![Span::styled(
        clip_end(&chip, chip_cells).into_owned(),
        Style::default()
            .fg(t.on_accent)
            .bg(chip_color)
            .add_modifier(Modifier::BOLD),
    )];
    let text = view.text.as_str();
    let sigil_len = text.chars().next().map_or(0, char::len_utf8);
    let body = &text[sigil_len..];
    let caret = view.cursor.saturating_sub(sigil_len).min(body.len());
    let field_x = chip_cells.saturating_add(GAP).min(cells);
    let field_cells = cells.saturating_sub(field_x);
    // the right side gives way before the typed line is ever cut
    let (note, error) = (view.note.as_str(), view.error);
    let typed = width(body).saturating_add(2);
    let note_cells = width(note);
    let show_note =
        !note.is_empty() && typed.saturating_add(GAP).saturating_add(note_cells) < field_cells;
    let field_width = if show_note {
        field_cells
            .saturating_sub(GAP)
            .saturating_sub(note_cells)
            .saturating_sub(1)
    } else {
        field_cells
    };
    spans.push(Span::raw(" ".repeat(field_x.saturating_sub(chip_cells))));
    let mut caret_x = None;
    if field_width > 0 {
        spans.push(Span::styled(
            text[..sigil_len].to_owned(),
            Style::default().fg(t.accent),
        ));
        let highlights = if matches!(view.sigil, Some('/' | '?')) {
            strop_picker::query::highlight::buffer_search(body)
        } else {
            Vec::new()
        };
        let field = super::field::project(
            t,
            "",
            body,
            caret,
            true,
            u16::try_from(field_width.saturating_sub(1)).unwrap_or(u16::MAX),
            super::field::FieldInk {
                literal: Style::default().fg(t.text),
                highlights: &highlights,
            },
        );
        caret_x = field.cursor.map(|column| {
            row.x
                .saturating_add(u16::try_from(field_x.saturating_add(1)).unwrap_or(u16::MAX))
                .saturating_add(column)
        });
        spans.extend(field.line.spans);
    }
    if show_note {
        let used: usize = spans.iter().map(Span::width).sum();
        let pad = cells.saturating_sub(used.saturating_add(note_cells).saturating_add(1));
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(
            note.to_owned(),
            Style::default().fg(if error { t.error } else { t.muted }),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface)),
        row,
    );
    menu::render(view, t, frame, area, field_x.saturating_add(1));
    if let Some(x) = caret_x.filter(|&x| x < row.right()) {
        super::place_cursor(frame, cursor, (x, row.y));
    }
}
