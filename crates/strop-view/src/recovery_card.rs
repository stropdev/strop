//! The recovery offer (0090 §3, vim's `ATTENTION` baseline): a file just
//! opened has an unsaved draft an earlier session left. The card names the
//! draft and offers the four answers as keycaps; it owns input until one
//! is chosen.

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_engine::view::clip::{clip_end, clip_start, width};
use strop_engine::view::{DraftComparison, RecoveryOffer};

use super::block::heading;
use super::card::{card_width, keycap, Card};
use super::file_name;
use super::style::Tokens;

const CHOICES: [(&str, &str, &str); 4] = [
    ("r", "recover the draft into this buffer", "recover draft"),
    ("o", "open the file read-only", "read-only"),
    ("d", "delete the draft", "delete draft"),
    ("e esc", "edit anyway", "edit"),
];
const CHANGED: &str = "▲ the file changed on disk since the draft";

fn comparison_line(comparison: DraftComparison, cells: usize, t: &Tokens) -> Line<'static> {
    let secondary = Style::default().fg(t.secondary);
    let status = |full: &'static str, short: &'static str| {
        let label = if width(full) <= cells { full } else { short };
        Line::from(Span::styled(clip_end(label, cells), secondary))
    };
    match comparison {
        DraftComparison::Pending => status("comparison pending", "pending"),
        DraftComparison::Unavailable => status("comparison unavailable", "unavailable"),
        DraftComparison::Lines { added, removed } => {
            let mut stats = heading::stats(t, added, removed);
            let count_cells = stats.iter().map(Span::width).sum::<usize>();
            // Drop context before a count. A partial number would misstate the diff.
            let Some(label) = ["lines vs file: ", "vs file: ", ""]
                .into_iter()
                .find(|label| width(label).saturating_add(count_cells) <= cells)
            else {
                return status("counts too wide", "too wide");
            };
            stats.insert(0, Span::styled(label, secondary));
            Line::from(stats)
        }
    }
}

pub(super) fn render(offer: Option<&RecoveryOffer>, t: &Tokens, frame: &mut Frame) {
    let Some(offer) = offer else {
        return;
    };
    let area = frame.area();
    let saved = format!("saved {}", offer.saved);
    let choices = CHOICES
        .iter()
        .map(|(key, desc, _)| width(key).saturating_add(4).saturating_add(width(desc)))
        .max()
        .unwrap_or(0);
    let content = width(&saved)
        .max(width(&offer.path))
        .max(if offer.source_changed {
            width(CHANGED)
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
        .saturating_add(3)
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
    let inner = Card::new("recovery draft").render(frame, rect, t);
    let cells = usize::from(inner.width);
    // the card's subject in the heading idiom (0088 §2 "File names")
    let path = clip_start(&offer.path, cells);
    let mut lines = vec![
        Line::from(file_name::spans(&path, file_name::Role::Heading, t).to_vec()),
        Line::from(Span::styled(
            clip_end(&saved, cells).into_owned(),
            Style::default().fg(t.secondary),
        )),
        comparison_line(offer.comparison, cells, t),
    ];
    if offer.source_changed {
        let warning = [CHANGED, "▲ file changed on disk"]
            .into_iter()
            .find(|label| width(label) <= cells)
            .unwrap_or("▲ changed on disk");
        lines.push(Line::from(Span::styled(
            clip_end(warning, cells),
            Style::default().fg(t.diag.warning),
        )));
    }
    if usize::from(inner.height) > body {
        lines.push(Line::from(""));
    }
    for (key, desc, short) in CHOICES {
        let cap = keycap(key, t);
        let room = cells.saturating_sub(cap.width());
        let label = if width(desc) <= room { desc } else { short };
        let gap = if width(label).saturating_add(2) <= room {
            "  "
        } else {
            ""
        };
        lines.push(Line::from(vec![
            cap,
            Span::styled(
                format!("{gap}{}", clip_end(label, room)),
                Style::default().fg(t.text),
            ),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}
