//! Hover uses completion's prepared spans and line placement, but does not
//! take the modeline. The card's last row explains its own keys.
use crate::card::{hint_spans, Hint};
use crate::documentation::{styled_line, wrapped};
use crate::style::Tokens;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;
use ratatui::Frame;
use std::ops::Range;
use strop_engine::view::clip::width;
use strop_engine::view::geometry::{text_budget, under_line};
use strop_engine::view::{UnderCard, ViewGeometry};

#[cfg(test)]
mod tests;

const HINTS: &[Hint<'static>] = &[
    Hint {
        key: "enter",
        desc: "open as a page",
    },
    Hint {
        key: "any key",
        desc: "close",
    },
];

struct Rows {
    visible: Vec<Range<usize>>,
    rule: Option<usize>,
    hidden: usize,
}

impl Rows {
    fn layout(card: &UnderCard, cells: usize, capacity: usize) -> Self {
        let text = &card.content.text;
        let (head, body) = card
            .signature_end
            .and_then(|end| text.split_at_checked(end))
            .unwrap_or(("", text));
        let offset = head
            .len()
            .saturating_sub(head.trim_start_matches(['\n', '\r']).len());
        let head = head.trim_matches(['\n', '\r']);
        let body = body.trim_start_matches(['\n', '\r']);
        let body_start = text.len().saturating_sub(body.len());
        let mut visible = Vec::new();
        let mut hidden = 0usize;
        wrapped(head, offset, cells, |range| {
            if visible.len() < capacity {
                visible.push(range);
            } else {
                hidden = hidden.saturating_add(1);
            }
        });
        // A divider with no room for the first body row explains nothing.
        let rule = (!visible.is_empty()
            && !body.trim().is_empty()
            && visible.len().saturating_add(2) <= capacity)
            .then_some(visible.len());
        let budget = capacity.saturating_sub(usize::from(rule.is_some()));
        wrapped(
            body.trim_end_matches(['\n', '\r']),
            body_start,
            cells,
            |range| {
                if visible.len() < budget && (head.is_empty() || rule.is_some()) {
                    visible.push(range);
                } else {
                    hidden = hidden.saturating_add(1);
                }
            },
        );
        Self {
            visible,
            rule,
            hidden,
        }
    }
}

fn render_top_rule(frame: &mut Frame, t: &Tokens, area: Rect) {
    for column in area.x..area.right() {
        frame.buffer_mut()[(column, area.y)]
            .set_symbol("─")
            .set_fg(t.guide);
    }
    if area.width >= 14 {
        frame.buffer_mut().set_string(
            area.x.saturating_add(2),
            area.y,
            " hover ",
            Style::default().fg(t.muted).bg(t.surface),
        );
    }
}

pub(super) fn render(
    card: Option<&UnderCard>,
    t: &Tokens,
    frame: &mut Frame,
    pane: Rect,
    caret: Option<(u16, u16)>,
) {
    let (Some(card), Some((x, y))) = (card, caret) else {
        return;
    };
    let bounds = text_budget(crate::to_cells(pane));
    let column = x
        .saturating_sub(2)
        .min(bounds.x.saturating_add(bounds.width.saturating_sub(42)));
    let place = |rows| under_line(y, column, ViewGeometry { columns: 66, rows }, bounds);
    let available = place(u16::MAX);
    if available.height < 2 || available.width < 12 {
        return;
    }
    let top_rule = u16::from(available.height >= 3);
    let rows = Rows::layout(
        card,
        usize::from(available.width.saturating_sub(3)),
        usize::from(available.height.saturating_sub(1 + top_rule)),
    );
    if rows.visible.is_empty() {
        return;
    }
    let height = u16::try_from(rows.visible.len())
        .unwrap_or(u16::MAX)
        .saturating_add(u16::from(rows.rule.is_some()))
        .saturating_add(1 + top_rule);
    let area = crate::from_cells(place(height));
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(t.surface));
    let mut top = area.y;
    if top_rule > 0 {
        render_top_rule(frame, t, area);
        top = top.saturating_add(1);
    }
    for (i, range) in rows.visible.into_iter().enumerate() {
        if rows.rule == Some(i) {
            for column in area.x..area.right() {
                frame.buffer_mut()[(column, top)]
                    .set_symbol("─")
                    .set_fg(t.guide);
            }
            top = top.saturating_add(1);
        }
        let ink = if card.signature_end.is_some_and(|end| range.start < end) {
            t.text
        } else {
            t.secondary
        };
        let line = styled_line(&card.content, range, t).style(Style::default().fg(ink));
        frame.render_widget(
            line,
            Rect::new(
                area.x.saturating_add(2),
                top,
                area.width.saturating_sub(3),
                1,
            ),
        );
        top = top.saturating_add(1);
    }
    debug_assert_eq!(top.saturating_add(1), area.bottom());
    let footer = Rect {
        y: top,
        height: 1,
        ..area
    };
    let note = match (rows.hidden, card.content.truncated) {
        (0, false) => String::new(),
        (0, true) => "truncated ".into(),
        (n, cut) => format!(
            "{n} more row{}{} ",
            if n == 1 { "" } else { "s" },
            if cut { " · truncated" } else { "" }
        ),
    };
    let cells = usize::from(footer.width);
    let space = cells.saturating_sub(width(&note));
    frame.render_widget(Line::from(hint_spans(HINTS, space, t)), footer);
    if !note.is_empty() && width(&note) <= cells {
        frame.render_widget(
            Line::from(Span::styled(note, Style::default().fg(t.muted))).right_aligned(),
            footer,
        );
    }
}
