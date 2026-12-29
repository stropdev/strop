//! Blame card (`Space g B`): the commit card for the cursor line.
//! Enter dives only for committed lines; any other key dismisses.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_engine::view::BlameView;

use super::card::{card_width, Card, Hint};
use super::style::Tokens;

const HINTS: &[Hint<'static>] = &[
    Hint {
        key: "enter",
        desc: "dive",
    },
    Hint {
        key: "any key",
        desc: "dismiss",
    },
];

pub(crate) fn render_blame_card(card: Option<&BlameView>, t: &Tokens, frame: &mut Frame) {
    let Some(card) = card else {
        return;
    };
    let area = frame.area();
    let author_age_raw = format!("{} · {} ago", card.author, card.age);
    let content = strop_engine::view::clip::width(&card.summary)
        .max(strop_engine::view::clip::width(&author_age_raw).saturating_add(10))
        .saturating_add(6);
    let width = card_width(content, area.width);
    // 0068 C4: fit the card to its content (a fixed 7 rows left dead
    // space under three lines), never a cut mid-word summary.
    let content_budget = usize::from(width.saturating_sub(5));
    let author_age = strop_engine::view::clip::clip_end(&author_age_raw, content_budget);
    let summary = strop_engine::view::clip::clip_end(&card.summary, content_budget);
    let height = 5u16.min(area.height.saturating_sub(4)).max(3);
    let rect = Rect {
        x: area.width.saturating_sub(width).checked_div(2).unwrap_or(0),
        y: area
            .height
            .saturating_sub(height)
            .checked_div(3)
            .unwrap_or(0),
        width,
        height,
    };
    let title = format!("blame · line {}", card.line);
    let hints = if card.uncommitted {
        HINTS.get(1..).unwrap_or_default() // dismiss only: there is no commit to dive into
    } else {
        HINTS
    };
    let inner = Card::new(&title).hints(hints).render(frame, rect, t);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {} ", card.short_sha),
                Style::default()
                    .fg(t.text)
                    .bg(t.raised)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  {author_age}"), Style::default().fg(t.muted)),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            summary.into_owned(),
            Style::default().fg(t.text),
        )),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}
