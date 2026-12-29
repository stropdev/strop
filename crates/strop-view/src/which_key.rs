//! Which-key is a full-width, non-interactive surface. The paint model
//! groups, measures, clips and places the choices; keys differ by weight.

use ratatui::style::{Modifier, Style};
use ratatui::widgets::Clear;
use ratatui::Frame;
use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::key_cards::{layout, INSET};
use strop_engine::view::{Card, EchoView};

use crate::style::Tokens;

#[cfg(test)]
mod tests;

pub(crate) fn render_which_key(
    card: Option<&Card>,
    echo: Option<&EchoView>,
    t: &Tokens,
    frame: &mut Frame,
    caret: Option<(u16, u16)>,
) {
    let Some(card) = card else { return };
    let area = crate::to_cells(frame.area());
    let echo_rows = super::echo::rows(echo, t, area.width);
    let Some(layout) = layout(&card.rows, area, echo_rows, caret.map(|(_, y)| y)) else {
        return;
    };
    let area = crate::from_cells(layout.area);
    frame.render_widget(Clear, area);
    let buffer = frame.buffer_mut();
    buffer.set_style(area, Style::default().bg(t.surface));
    let normal = Style::default().fg(t.text);
    let label_ink = Style::default().fg(t.secondary);
    let muted = Style::default().fg(t.muted);
    let inset = area.x.saturating_add(INSET);
    let title = clip_end(&card.title, usize::from(area.width.saturating_sub(4)));
    let after = inset
        .saturating_add(u16::try_from(width(&title)).unwrap_or(area.width))
        .saturating_add(1);
    for x in std::iter::once(area.x).chain(after..area.right()) {
        if let Some(cell) = buffer.cell_mut((x, area.y)) {
            cell.set_symbol("─").set_fg(t.guide);
        }
    }
    buffer.set_string(inset, area.y, title, normal.add_modifier(Modifier::BOLD));
    for row in layout.rows {
        if let Some(heading) = row.heading {
            buffer.set_string(row.x, row.y.saturating_sub(1), heading, muted);
        }
        let key_style = if row.live { normal } else { muted };
        let desc_style = if row.live { label_ink } else { muted };
        buffer.set_string(
            row.x,
            row.y,
            row.key,
            key_style.add_modifier(Modifier::BOLD),
        );
        buffer.set_string(row.label_x, row.y, row.label, desc_style);
    }
    if layout.hidden > 0 {
        buffer.set_string(
            inset,
            area.bottom().saturating_sub(1),
            format!("+{} more", layout.hidden),
            muted,
        );
    }
}
