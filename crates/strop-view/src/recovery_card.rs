//! The recovery offer (0090 §3, vim's `ATTENTION` baseline): a file just
//! opened has an unsaved draft an earlier session left. The card names the
//! draft and offers the four answers as keycaps; it owns input until one
//! is chosen.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_paint::RecoveryOffer;

use super::card::{card_width, keycap, Card, Hint};
use super::file_name;
use super::style::Tokens;
use strop_paint::clip::{clip_start, width};

const CHOICES: [(&str, &str); 4] = [
    ("r", "recover the draft into this buffer"),
    ("o", "open the file read-only"),
    ("d", "delete the draft"),
    ("e", "edit the file anyway"),
];

const HINTS: &[Hint<'static>] = &[Hint {
    key: "esc",
    desc: "edit anyway",
}];

pub(super) fn render(offer: Option<&RecoveryOffer>, t: &Tokens, frame: &mut Frame) {
    let Some(offer) = offer else {
        return;
    };
    let area = frame.area();
    let summary = "an earlier session left an unsaved draft";
    let note = format!("r{} · {} B", offer.revision, offer.bytes);
    let changed = "the file changed on disk since the draft";
    let choices = CHOICES
        .iter()
        .map(|(key, desc)| width(key).saturating_add(4).saturating_add(width(desc)))
        .max()
        .unwrap_or(0);
    let content = width(summary)
        .max(width(&offer.path))
        .max(if offer.source_changed {
            width(changed).saturating_add(2)
        } else {
            0
        })
        .max(choices)
        .saturating_add(4);
    let card_w = card_width(content, area.width);
    let body = usize::from(offer.source_changed)
        .saturating_add(3)
        .saturating_add(CHOICES.len());
    let height = u16::try_from(body)
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .min(area.height.saturating_sub(2));
    if card_w < 12 || height < 5 {
        return;
    }
    let rect = Rect {
        x: area
            .width
            .saturating_sub(card_w)
            .checked_div(2)
            .unwrap_or(0),
        y: area
            .height
            .saturating_sub(height)
            .checked_div(3)
            .unwrap_or(0),
        width: card_w,
        height,
    };
    let inner = Card::new("recovery draft")
        .note(Some(&note))
        .hints(HINTS)
        .render(frame, rect, t);
    let cells = usize::from(inner.width);
    // the card's subject in the heading idiom (0088 §2 "File names")
    let path = clip_start(&offer.path, cells);
    let mut lines = vec![
        Line::from(file_name::spans(&path, file_name::Role::Heading, t).to_vec()),
        Line::from(Span::styled(
            strop_paint::clip::clip_end(summary, cells).into_owned(),
            Style::default().fg(t.secondary),
        )),
    ];
    if offer.source_changed {
        lines.push(Line::from(vec![
            Span::styled("▲ ", Style::default().fg(t.warning)),
            Span::styled(
                strop_paint::clip::clip_end(changed, cells.saturating_sub(2)).into_owned(),
                Style::default().fg(t.warning),
            ),
        ]));
    }
    lines.push(Line::from(""));
    for (key, desc) in CHOICES {
        lines.push(Line::from(vec![
            keycap(key, t),
            Span::styled(format!("  {desc}"), Style::default().fg(t.text)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}
