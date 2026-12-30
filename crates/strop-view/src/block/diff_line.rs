//! One changed-line painter (0100 §6.1), used by the diff view and the
//! status buffer: the origin's inks, the quiet tint under a changed row,
//! the hunk header's ranges and, in the status buffer, the `+`/`-`
//! prefix. Intra-line emphasis is a byte range the row loop paints over
//! the tint (delta's two tiers).

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use super::gutter;
use crate::style::Tokens;
use strop_engine::view::rows::status::StatusRail;
use strop_git::{DiffLine, Hunk, LineOrigin};

pub(crate) fn origin_fg(t: &Tokens, origin: LineOrigin) -> Color {
    match origin {
        LineOrigin::Addition => t.diff.add,
        LineOrigin::Deletion => t.diff.del,
        LineOrigin::Context => t.text,
    }
}

/// Quiet full-row backgrounds for add/del rows — a scan signal that does
/// not shout; context rows stay on the base plane.
pub(crate) fn origin_bg(t: &Tokens, origin: LineOrigin) -> Option<Color> {
    match origin {
        LineOrigin::Addition => Some(t.diff.add_bg),
        LineOrigin::Deletion => Some(t.diff.del_bg),
        LineOrigin::Context => None,
    }
}

/// The hunk header's label: `@@` quiet, the old range in the deletion
/// ink, the new range in the addition ink. The spans concatenate to
/// exactly `Hunk::header()`, the string the buffer row holds.
pub(crate) fn hunk_header(t: &Tokens, hunk: &Hunk) -> Vec<Span<'static>> {
    vec![
        Span::styled("@@ ", Style::default().fg(t.muted)),
        Span::styled(
            format!("-{},{}", hunk.old_start, hunk.old_count),
            Style::default().fg(t.diff.del),
        ),
        Span::styled(" ", Style::default().fg(t.muted)),
        Span::styled(
            format!("+{},{}", hunk.new_start, hunk.new_count),
            Style::default().fg(t.diff.add),
        ),
        Span::styled(" @@", Style::default().fg(t.muted)),
    ]
}

/// Over the status rail's tinted planes, draw semantic inks a quarter
/// of the way toward text to keep even small digits legible (4.5:1).
pub(crate) fn over_tint(t: &Tokens, ink: Color) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(tr, tg, tb)) = (ink, t.text) else {
        return ink;
    };
    let lift = |a: u8, b| a.midpoint(a.midpoint(b));
    Color::Rgb(lift(r, tr), lift(g, tg), lift(b, tb))
}

pub(crate) fn rail_style(t: &Tokens, origin: LineOrigin) -> Style {
    match origin_bg(t, origin) {
        Some(bg) => Style::default()
            .fg(over_tint(t, origin_fg(t, origin)))
            .bg(bg),
        None => Style::default().fg(t.muted).bg(t.surface),
    }
}

/// The list mark, one space, then the old and new fields. When the
/// patch prefix scrolls off the left, keep it in the last gutter space.
pub(crate) fn hunk_gutter(
    t: &Tokens,
    sign: gutter::Sign,
    rail: StatusRail,
    origin: LineOrigin,
    numbers: [Option<usize>; 2],
    scrolled: bool,
) -> gutter::Cells {
    let mark = gutter::list_mark(t, sign);
    let style = rail_style(t, origin);
    let mut spans = Vec::with_capacity(4);
    spans.push(Span::styled(mark.symbol, mark.style));
    let digits = rail.digits;
    if digits > 0 {
        for number in numbers {
            let field = match number {
                Some(n) => format!(" {n:>digits$}"),
                None => " ".repeat(digits.saturating_add(1)),
            };
            spans.push(Span::styled(field, style));
        }
    }
    let end = if scrolled {
        prefix(t, origin)
    } else {
        Span::styled(" ", style)
    };
    spans.push(end);
    gutter::Cells::Spans(spans)
}

pub(crate) fn prefix_style(t: &Tokens, origin: LineOrigin) -> Style {
    rail_style(t, origin).add_modifier(Modifier::BOLD)
}

pub(crate) fn prefix(t: &Tokens, origin: LineOrigin) -> Span<'static> {
    let prefix = match origin {
        LineOrigin::Addition => "+",
        LineOrigin::Deletion => "-",
        LineOrigin::Context => " ",
    };
    Span::styled(prefix, prefix_style(t, origin))
}

/// Replacement edits give us the exact spans, including separate hits on
/// one line. Paint a whole grapheme even if a hit touches only part of it.
pub(crate) fn review_style(
    t: &Tokens,
    line: &strop_engine::view::rows::review::SearchLine,
    byte: usize,
    len: usize,
) -> Style {
    if byte == 0 {
        return prefix_style(t, line.origin());
    }
    let next = line.emphasis.partition_point(|span| span.end <= byte);
    if line
        .emphasis
        .get(next)
        .is_none_or(|span| span.start >= byte.saturating_add(len))
    {
        return Style::default();
    }
    match line.origin() {
        LineOrigin::Addition => Style::default()
            .fg(t.diff.add)
            .bg(t.diff.add_strong_bg)
            .add_modifier(Modifier::BOLD),
        LineOrigin::Deletion => Style::default().fg(t.diff.del).bg(t.diff.del_strong_bg),
        LineOrigin::Context => Style::default(),
    }
}

/// A status buffer's diff line: the tinted prefix remains byte zero;
/// only the rail, not the code, carries the change colour.
pub(crate) fn prefixed(t: &Tokens, line: &DiffLine) -> Vec<Span<'static>> {
    let text = if line.origin == LineOrigin::Context {
        t.secondary
    } else {
        t.text
    };
    vec![
        prefix(t, line.origin),
        Span::styled(line.text_str().into_owned(), Style::default().fg(text)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunk_header_spans_keep_the_buffer_rows_bytes() {
        let hunk = Hunk {
            kind: strop_git::HunkKind::Change,
            new_start: 41,
            new_count: 7,
            old_start: 40,
            old_count: 6,
            lines: Vec::new(),
        };
        let t = Tokens::new(strop_core::theme::ThemeId::Copper);
        let spans = hunk_header(&t, &hunk);
        let joined: String = spans.iter().map(|s| s.content.as_ref()).collect();
        // the buffer row IS Hunk::header(): byte equality keeps the
        // caret, search and yank aligned with what is on screen
        assert_eq!(joined, hunk.header());
        let ink = |text: &str| spans.iter().find(|s| s.content == text).unwrap().style.fg;
        assert_eq!(ink("-40,6"), Some(t.diff.del));
        assert_eq!(ink("+41,7"), Some(t.diff.add));
    }

    #[test]
    fn a_status_line_is_its_prefix_and_text() {
        let t = Tokens::new(strop_core::theme::ThemeId::CopperLight);
        let line = DiffLine {
            origin: LineOrigin::Deletion,
            old_lineno: Some(2),
            new_lineno: None,
            text: b"line 2".to_vec(),
            has_newline: true,
        };
        let spans = prefixed(&t, &line);
        assert_eq!(spans[0].content, "-");
        assert_eq!(spans[0].style.bg, Some(t.diff.del_bg));
        assert_eq!(spans[1].content, "line 2");
        assert_eq!(spans[1].style.fg, Some(t.text));
    }
}
