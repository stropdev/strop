//! The gutters of 0100 §3.5 as data: what each cell of a block row's
//! gutter holds. Every function paints exactly the width it is given; the
//! pane's row painter writes the cells.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::style::Tokens;
use strop_engine::view::geometry::NUMBER_GAP;
use strop_git::{DiffLine, LineOrigin};

/// What a list gutter's sign column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sign {
    Blank,
    /// The cursor row: `▌` in the accent.
    Cursor,
    /// A row nested under an expanded list row: `│` in `fg.faint`.
    Rail,
}

/// A sign column's glyph and its ink.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    pub symbol: &'static str,
    pub style: Style,
}

/// What a row's gutter cells hold.
#[derive(Debug, PartialEq)]
pub(crate) enum Cells {
    /// Blank cells.
    Blank(usize),
    /// The list gutter: the sign column and a space.
    List(Mark),
    /// A sign, the number right-aligned in `digits` cells (blank without
    /// one) in `ink`, then the number gap.
    Numbered {
        mark: Mark,
        number: Option<usize>,
        digits: usize,
        ink: Style,
    },
    /// Anything else: a diff's two numbers, a break's marks, a heading's
    /// lead.
    Spans(Vec<Span<'static>>),
}

impl Default for Cells {
    fn default() -> Self {
        Self::Blank(0)
    }
}

/// The list gutter (status, log, files): the sign column and a space.
pub(crate) fn list(t: &Tokens, sign: Sign) -> Cells {
    Cells::List(list_mark(t, sign))
}

pub(crate) fn list_mark(t: &Tokens, sign: Sign) -> Mark {
    match sign {
        Sign::Blank => Mark {
            symbol: " ",
            style: Style::default(),
        },
        Sign::Cursor => Mark {
            symbol: "▌",
            style: t.here(crate::style::AccentRole::SelectedRowBar),
        },
        Sign::Rail => Mark {
            symbol: "│",
            style: Style::default().fg(t.faint),
        },
    }
}

/// The lines and source gutters: a sign, the number right-aligned, the
/// number gap. No number (a title, a blank row) leaves the cells blank; the
/// cursor row's number is the accent.
pub(crate) fn numbered(
    t: &Tokens,
    mark: Mark,
    number: Option<usize>,
    cursor: bool,
    named: bool,
    width: usize,
) -> Cells {
    Cells::Numbered {
        mark,
        number,
        digits: width.saturating_sub(1 + NUMBER_GAP),
        ink: if cursor {
            t.here(crate::style::AccentRole::CurrentLineNumber)
        } else if named {
            Style::default()
                .fg(t.text)
                .add_modifier(ratatui::style::Modifier::BOLD)
        } else {
            Style::default().fg(t.muted)
        },
    }
}

/// A break's gutter: `⋮` in `fg.faint` in the last digit cell of each
/// number column (`columns`, in cells from the gutter's start).
pub(crate) fn jump(t: &Tokens, width: usize, columns: &[usize]) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut at = 0usize;
    for &column in columns {
        if column < at || column >= width {
            continue;
        }
        if column > at {
            spans.push(Span::raw(" ".repeat(column.saturating_sub(at))));
        }
        spans.push(Span::styled("⋮", Style::default().fg(t.faint)));
        at = column.saturating_add(1);
    }
    if width > at {
        spans.push(Span::raw(" ".repeat(width.saturating_sub(at))));
    }
    spans
}

/// The source gutter's number column ends one cell before the gap.
pub(crate) fn source_jump(width: usize) -> [usize; 1] {
    [width.saturating_sub(1 + NUMBER_GAP)]
}

/// The pair gutter's two number columns: `[sign][old] [new]` + the gap.
pub(crate) fn pair_jump(width: usize) -> [usize; 2] {
    let digits = pair_digits(width);
    [digits, digits.saturating_mul(2).saturating_add(1)]
}

/// Digits per side of a pair gutter `width` cells wide.
pub(crate) fn pair_digits(width: usize) -> usize {
    width
        .saturating_sub(2 + NUMBER_GAP)
        .checked_div(2)
        .unwrap_or(0)
}

/// The pair gutter for one diff line: origin sign + both sides' numbers,
/// right-aligned, an absent side blank (never `0`). The cursor row's
/// numbers light up in the accent.
pub(crate) fn pair(t: &Tokens, line: &DiffLine, cursor: bool, width: usize) -> Vec<Span<'static>> {
    let digits = pair_digits(width);
    // the sign column keeps one vocabulary (0088 rule 5): `▎` in the
    // origin colour
    let (marker, color) = match line.origin {
        LineOrigin::Addition => ("▎", t.diff_add),
        LineOrigin::Deletion => ("▎", t.diff_del),
        LineOrigin::Context => (" ", t.muted),
    };
    let number_ink = if cursor {
        t.here(crate::style::AccentRole::CurrentLineNumber)
    } else {
        Style::default().fg(t.muted)
    };
    let number = |n: Option<usize>| match n {
        Some(n) => Span::styled(format!("{n:>digits$}"), number_ink),
        None => Span::raw(" ".repeat(digits)),
    };
    vec![
        Span::styled(
            marker,
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        number(line.old_lineno),
        Span::raw(" "),
        number(line.new_lineno),
        Span::raw(" ".repeat(NUMBER_GAP)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::paint::RowPainter;

    /// The cells `cells` take when the row painter writes them.
    fn width(cells: Cells) -> usize {
        let area = ratatui::layout::Rect::new(0, 0, 40, 1);
        let mut buffer = ratatui::buffer::Buffer::empty(area);
        let mut row = RowPainter::new(&mut buffer, area, 0);
        row.gutter(&cells, None);
        row.at()
    }

    /// §9: each gutter paints exactly its width.
    #[test]
    fn every_gutter_paints_its_width() {
        let t = Tokens::new(strop_core::theme::ThemeId::Copper);
        for sign in [Sign::Blank, Sign::Cursor, Sign::Rail] {
            assert_eq!(
                width(list(&t, sign)),
                strop_engine::view::geometry::LIST_GUTTER
            );
        }
        for cells in [6, 7, 10, 16] {
            let largest = 10usize.pow((cells - 1 - NUMBER_GAP) as u32) - 1;
            for number in [None, Some(1), Some(largest)] {
                let sign = Mark {
                    symbol: " ",
                    style: Style::default(),
                };
                assert_eq!(width(numbered(&t, sign, number, true, false, cells)), cells);
            }
            let jumps = |columns: &[usize]| Cells::Spans(jump(&t, cells, columns));
            assert_eq!(width(jumps(&source_jump(cells))), cells);
            assert_eq!(width(jumps(&pair_jump(cells))), cells);
        }
        let jumped: String = jump(&t, 10, &pair_jump(10))
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(jumped, "   ⋮   ⋮  ", "each mark at its column's last digit");
        for digits in 3..=6 {
            let line = DiffLine {
                origin: LineOrigin::Addition,
                old_lineno: None,
                new_lineno: Some(10usize.pow(digits as u32) - 1),
                text: Vec::new(),
                has_newline: true,
            };
            let cells = 2 * digits + 2 + NUMBER_GAP;
            for cursor in [false, true] {
                assert_eq!(width(Cells::Spans(pair(&t, &line, cursor, cells))), cells);
            }
        }
    }
}
