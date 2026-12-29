//! Wrap once, in source byte ranges: syntax spans and the omitted-row
//! count then describe exactly the same display rows.

use std::ops::Range;

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_core::layout::printable_text;
use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::DocumentationView;
use unicode_segmentation::UnicodeSegmentation;

use crate::style::Tokens;

pub(super) struct Documentation<'a> {
    lines: Vec<Line<'a>>,
    more: usize,
    truncated: bool,
}

impl<'a> Documentation<'a> {
    pub(super) fn layout(doc: &'a DocumentationView, columns: u16, rows: u16, t: &Tokens) -> Self {
        let cells = usize::from(columns.saturating_sub(3));
        let limit = usize::from(rows.saturating_sub(1)); // rule
        let mut lines = Vec::new();
        let mut more = 0usize;
        wrapped(&doc.text, 0, cells, |range| {
            if lines.len() < limit {
                lines.push(styled_line(doc, range, t));
            } else {
                more = more.saturating_add(1);
            }
        });
        Self {
            lines,
            more,
            truncated: doc.truncated,
        }
    }

    pub(super) fn height(&self) -> u16 {
        u16::try_from(self.lines.len())
            .unwrap_or(u16::MAX)
            .saturating_add(1)
    }

    pub(super) fn render(self, frame: &mut Frame, area: Rect, t: &Tokens) {
        let rule = Rect { height: 1, ..area };
        for x in rule.x..rule.right() {
            frame.buffer_mut()[(x, rule.y)]
                .set_symbol("─")
                .set_fg(t.guide);
        }
        if self.more > 0 || self.truncated {
            let note = if self.more == 0 {
                "truncated".to_owned()
            } else {
                let unit = if self.more == 1 { "row" } else { "rows" };
                let suffix = if self.truncated { " · truncated" } else { "" };
                format!("{} more {unit}{suffix}", self.more)
            };
            let label = if width(&note).saturating_add(2) <= usize::from(rule.width) {
                format!(" {note} ")
            } else {
                clip_end(&note, usize::from(rule.width)).into_owned()
            };
            frame.render_widget(
                Line::from(Span::styled(label, Style::default().fg(t.muted))).right_aligned(),
                rule,
            );
        }
        let body = Rect::new(
            area.x.saturating_add(2),
            area.y.saturating_add(1),
            area.width.saturating_sub(3),
            area.height.saturating_sub(1),
        );
        frame.render_widget(
            Paragraph::new(self.lines).style(Style::default().fg(t.secondary)),
            body,
        );
    }
}

/// Visit the exact ranges used by both overlays, including blank lines.
pub(super) fn wrapped(
    text: &str,
    mut byte: usize,
    cells: usize,
    mut visit: impl FnMut(Range<usize>),
) {
    for raw in text.split_inclusive('\n') {
        let mut rest = raw.trim_end_matches(['\r', '\n']);
        let end = byte.saturating_add(rest.len());
        loop {
            let start = end.saturating_sub(rest.len());
            let split = row_end(rest, cells);
            visit(start..start.saturating_add(split));
            rest = rest.split_at(split).1.trim_start();
            if rest.is_empty() {
                break;
            }
        }
        byte = byte.saturating_add(raw.len());
    }
}

/// Prefer a word boundary, but split long words between whole graphemes.
fn row_end(text: &str, cells: usize) -> usize {
    let mut used = 0usize;
    let mut space = None;
    let mut in_word = false;
    for (byte, grapheme) in text.grapheme_indices(true) {
        if in_word && grapheme == " " {
            space = Some(byte);
        }
        in_word = grapheme != " ";
        used = used.saturating_add(width(grapheme));
        if used > cells && byte > 0 {
            return space.unwrap_or(byte);
        }
    }
    text.len()
}

pub(super) fn styled_line<'a>(
    doc: &'a DocumentationView,
    range: Range<usize>,
    t: &Tokens,
) -> Line<'a> {
    let mut spans = Vec::new();
    let piece = |start, end| {
        let text = doc.text.get(start..end);
        debug_assert!(text.is_some(), "documentation spans are UTF-8 byte ranges");
        printable_text(text.unwrap_or_default())
    };
    let mut offset = range.start;
    let first = doc.spans.partition_point(|span| span.end <= offset);
    for syntax in doc
        .spans
        .iter()
        .skip(first)
        .take_while(|span| span.start < range.end)
    {
        let start = syntax.start.max(offset);
        let end = syntax.end.min(range.end);
        if start > offset {
            spans.push(Span::raw(piece(offset, start)));
        }
        if end > start {
            spans.push(Span::styled(piece(start, end), t.syntax(syntax)));
            offset = end;
        }
    }
    if offset < range.end {
        spans.push(Span::raw(piece(offset, range.end)));
    }
    Line::from(spans)
}
