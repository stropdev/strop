//! Insert completion: one overlay anchored at the replacement, with the
//! candidates first and any remaining rows for their documentation.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;
use ratatui::Frame;
use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::geometry::{text_budget, under_line};
use strop_engine::view::{CompletionView, ViewGeometry};

use super::card::row_marker;
use super::style::Tokens;
use crate::documentation::Documentation;

#[cfg(test)]
mod tests;

const PANEL_WIDTH: u16 = 64;

fn render_top_rule(frame: &mut Frame, t: &Tokens, card: Rect, note: Option<&str>) {
    for x in card.x..card.right() {
        frame.buffer_mut()[(x, card.y)]
            .set_symbol("─")
            .set_fg(t.guide);
    }
    if let Some(note) = note {
        let text = clip_end(note, usize::from(card.width.saturating_sub(4)));
        let label = format!(" {text} ");
        let label_w = u16::try_from(width(&label)).unwrap_or(0);
        let x = card.right().saturating_sub(label_w.saturating_add(1));
        if x > card.x {
            frame.buffer_mut().set_string(
                x,
                card.y,
                label,
                Style::default().fg(t.muted).bg(t.surface),
            );
        }
    }
}

pub(super) fn render(
    menu: Option<&CompletionView>,
    t: &Tokens,
    frame: &mut Frame,
    pane: Rect,
    caret: Option<(u16, u16)>,
) {
    let (Some(menu), Some((caret_x, caret_y))) = (menu, caret) else {
        return;
    };
    let bounds = text_budget(crate::to_cells(pane));
    let prefix = u16::try_from(menu.prefix_cells).unwrap_or(u16::MAX);
    let column = caret_x
        .saturating_sub(prefix)
        .saturating_sub(2)
        .min(bounds.x.saturating_add(bounds.width.saturating_sub(32)));
    let columns = if menu.is_empty() || menu.documentation.is_some() || menu.note.is_some() {
        PANEL_WIDTH
    } else {
        // The measured rows include the kind; add the bar, gaps and right inset.
        let widest = u16::try_from(menu.widest.unwrap_or_default()).unwrap_or(u16::MAX);
        widest.saturating_add(5).clamp(32, PANEL_WIDTH)
    };
    // Measure the available rows, then ask the same placement rule to
    // anchor the actual height. Above the line the bottom stays fixed.
    let place = |rows| under_line(caret_y, column, ViewGeometry { columns, rows }, bounds);
    let available = place(u16::MAX);
    if available.width < 12 || available.height == 0 {
        return;
    }

    let providers = || menu.providers.iter().filter(|p| p.state != "off");
    let visible = if menu.is_empty() {
        providers().count()
    } else {
        menu.rows.len()
    };
    let top_rule = u16::from(available.height >= 2);
    let rows = u16::try_from(visible)
        .unwrap_or(u16::MAX)
        .min(available.height.saturating_sub(top_rule));
    // Crisp top hairline separates the card from the source line above (#1192);
    // any action/limit note rides right-aligned on that same hairline row.
    let note = menu.note.filter(|_| top_rule > 0);
    let header = top_rule;
    let list = header.saturating_add(rows);
    let remaining = available.height.saturating_sub(list);
    let documentation = menu
        .documentation
        .as_ref()
        .filter(|doc| remaining > 0 && !menu.is_empty() && !doc.text.is_empty())
        .map(|doc| Documentation::layout(doc, available.width, remaining, t));
    let height = list.saturating_add(documentation.as_ref().map_or(0, Documentation::height));
    let card = crate::from_cells(place(height));
    frame.render_widget(Clear, card);
    frame
        .buffer_mut()
        .set_style(card, Style::default().bg(t.surface));
    if header > 0 {
        render_top_rule(frame, t, card, note);
    }
    let row = |offset: u16| Rect {
        y: card.y.saturating_add(header).saturating_add(offset),
        height: 1,
        ..card
    };
    if menu.is_empty() {
        for (offset, provider) in (0..rows).zip(providers()) {
            let line = Line::from(vec![
                Span::styled(
                    format!(" {}  ", provider.source),
                    Style::default().fg(t.source(provider.source)),
                ),
                Span::styled(
                    clip_end(
                        &provider.explanation,
                        usize::from(card.width.saturating_sub(6)),
                    ),
                    Style::default().fg(t.secondary),
                ),
            ]);
            frame.render_widget(line, row(offset));
        }
        return;
    }
    let first = super::menu::first_visible(menu.selected, menu.len, usize::from(rows));
    for offset in 0..rows {
        render_row(
            t,
            menu,
            first.saturating_add(usize::from(offset)),
            frame,
            row(offset),
        );
    }
    if let Some(doc) = documentation {
        let area = Rect {
            height: doc.height(),
            ..row(rows)
        };
        doc.render(frame, area, t);
    }
}

fn render_row(t: &Tokens, menu: &CompletionView, index: usize, frame: &mut Frame, area: Rect) {
    let Some(row) = menu.row(index) else { return };
    let selected = menu.selected == Some(index);
    let background = if selected { t.raised } else { t.surface };
    let base = Style::default().fg(t.text).bg(background);
    let quiet = base.fg(t.readable(t.muted, background));
    frame.buffer_mut().set_style(area, base);
    let marker = if index == 0 && menu.selected.is_none() {
        Span::styled("▌", base.fg(t.faint))
    } else {
        row_marker(selected, t)
    };

    // A refusal must not disappear behind a long label or a kind tag.
    let room = usize::from(area.width.saturating_sub(3));
    let reason = row.unsupported.map(|reason| {
        if width(reason).saturating_add(5) <= room {
            reason
        } else {
            "unsupported"
        }
    });
    let reserved = reason.map_or(0, |reason| width(reason).saturating_add(1));
    let kind = width(row.kind).saturating_add(1);
    let show_kind = room >= kind.saturating_add(reserved).saturating_add(4);
    let body = if show_kind {
        room.saturating_sub(kind)
    } else {
        room
    };
    let label = clip_end(&row.label, body.saturating_sub(reserved).max(1));
    let (prefix, suffix) = label.split_at(prefix_end(&label, &menu.prefix));
    let name = if selected || index == 0 {
        base
    } else {
        base.fg(t.secondary)
    };
    let detail = reason.unwrap_or(&row.detail);
    let gap = !detail.is_empty() && !detail.starts_with(['(', ':', '[', '<', ' ']);
    let cells = body
        .saturating_sub(width(&label))
        .saturating_sub(usize::from(gap));
    let line = Line::from(vec![
        marker,
        Span::raw(" "),
        Span::styled(prefix, base.add_modifier(Modifier::BOLD)),
        Span::styled(suffix, name),
        Span::raw(if gap { " " } else { "" }),
        Span::styled(
            clip_end(detail, cells),
            if reason.is_some() {
                base.fg(t.diag.warning)
            } else {
                quiet
            },
        ),
    ]);
    frame.render_widget(line, area);
    if show_kind {
        frame.render_widget(
            Line::from(Span::styled(row.kind, quiet)).right_aligned(),
            Rect {
                width: area.width.saturating_sub(1),
                ..area
            },
        );
    }
}

fn prefix_end(label: &str, prefix: &str) -> usize {
    let mut label = label.char_indices();
    let mut end = 0usize;
    for wanted in prefix.chars() {
        let Some((byte, character)) = label.next() else {
            return 0;
        };
        if !character.to_lowercase().eq(wanted.to_lowercase()) {
            return 0;
        }
        end = byte.saturating_add(character.len_utf8());
    }
    end
}
