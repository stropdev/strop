//! The worker has already found the indentation scopes and clipped them
//! to the window. Threadline follows just the innermost one at the cursor.

use ratatui::{buffer::Buffer, layout::Rect};
use strop_core::id::DisplayColumn;
use strop_syntax::GuideFrame;

use crate::style::Tokens;

/// A single visible rail and its replacement. A missing endpoint means
/// the block continues beyond that edge of the viewport.
struct Bracket {
    rail: DisplayColumn,
    x: u16,
    first: Option<u16>,
    last: Option<u16>,
}

impl Bracket {
    fn symbol(&self, y: u16) -> Option<&'static str> {
        if self.first.is_some_and(|start| y < start) || self.last.is_some_and(|end| y > end) {
            None
        } else if self.first == Some(y) {
            Some("╭")
        } else if self.last == Some(y) {
            Some("╰")
        } else {
            Some("│")
        }
    }
}

pub(super) fn paint(
    grid: &mut Buffer,
    text: Rect,
    t: &Tokens,
    guides: &GuideFrame,
    left: DisplayColumn,
    top: usize,
    cursor: Option<usize>,
) {
    let columns =
        |y: u16| guides.columns(top.saturating_add(usize::from(y.saturating_sub(text.y))));
    let x = |column: usize| {
        let offset = u16::try_from(column.checked_sub(left.get())?).ok()?;
        (offset < text.width).then(|| text.x.saturating_add(offset))
    };
    let bracket = cursor.and_then(|line| {
        let row = u16::try_from(line.checked_sub(top)?).ok()?;
        let y = text.y.checked_add(row).filter(|y| *y < text.bottom())?;
        let (&rail, outer) = columns(y).split_last()?;
        // Two cells before the opener, or one in a two-space indent.
        // No room before it (including horizontal clipping): keep the guides.
        let free = outer.last().map_or(0, |col| col.get().saturating_add(1));
        let column = rail.get().saturating_sub(2).max(free);
        if column >= rail.get() {
            return None;
        }
        let at = x(column)?;
        let edge = x(rail.get())?;
        let carries = |row| columns(row).binary_search(&rail).is_ok();
        // An interim analysis can end in mid-scope. Never put a cap
        // over an unrelated line, even if one cell of its text is blank.
        let indented = |row| (text.x..edge).all(|x| grid[(x, row)].symbol() == " ");
        let first = (text.y..y).rev().find(|&row| !carries(row));
        if first.is_some_and(|row| !indented(row)) {
            return None;
        }
        let after = (y.saturating_add(1)..text.bottom()).find(|&row| !carries(row));
        // Include a closing delimiter at the opener's indentation, but
        // never extend a bracket onto the next sibling or a blank line.
        let last = after.map(|row| {
            if matches!(grid[(edge, row)].symbol(), "}" | "]" | ")") && indented(row) {
                row
            } else {
                row.saturating_sub(1)
            }
        });
        Some(Bracket {
            rail,
            x: at,
            first,
            last,
        })
    });
    for y in text.y..text.bottom() {
        let replaced = bracket.as_ref().and_then(|b| {
            let symbol = b.symbol(y)?;
            let cell = &mut grid[(b.x, y)];
            if cell.symbol() != " " {
                return None;
            }
            cell.set_symbol(symbol)
                .set_style(t.here(crate::style::AccentRole::BlockBracket));
            Some(b.rail)
        });
        for &column in columns(y) {
            if Some(column) == replaced {
                continue;
            }
            if let Some(at) = x(column.get()) {
                let cell = &mut grid[(at, y)];
                if cell.symbol() == " " {
                    cell.set_symbol("│").set_fg(t.guide);
                }
            }
        }
    }
}
