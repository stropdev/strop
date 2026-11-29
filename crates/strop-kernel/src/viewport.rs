//! Viewport geometry (measured-performance RFC, 0.79 amendment): which
//! buffer lines a pane shows, where a pane's top may sit, which list rows a
//! picker shows, which cells of a glyph fall inside the horizontal window,
//! and whether one rectangle hides another. Frame preparation admits
//! analysis for exactly the lines `rows` names and paint walks the same
//! window; every glyph, overlay and caret projects through `clip`.
//!
//! Proved (proofs/Kernel/Viewport.lean):
//!
//! - `rows` is `(min top lines, min (top + height) lines)`, and painting
//!   that window equals painting the whole document and cropping it to the
//!   pane;
//! - `clamp_top` keeps a pane's top at or above the last full screen of its
//!   document and never moves it down;
//! - `follow` keeps the selection on screen and leaves an on-screen
//!   selection's window where it is;
//! - `clip` gives the intersection of a glyph's cells with the window; over
//!   a row of glyphs laid end to end the clipped cells are exactly the row's
//!   cells inside the window, moved to its origin, and a glyph cut by an
//!   edge is never drawn whole;
//! - `covers` holds exactly when every cell of one rectangle is a cell of
//!   the other.

fn least(a: usize, b: usize) -> usize {
    if a < b {
        a
    } else {
        b
    }
}

/// The buffer lines a pane of `height` rows shows from `top`: `first..end`.
pub fn rows(top: usize, height: usize, lines: usize) -> (usize, usize) {
    (least(top, lines), least(top.saturating_add(height), lines))
}

/// The top a pane of `height` rows keeps over a document of `content`
/// rows: never past the top of the document's last full screen.
pub fn clamp_top(top: usize, height: usize, content: usize) -> usize {
    least(top, content.saturating_sub(height))
}

/// The first row a list of `len` rows shows in `visible` rows (at least
/// one) so that `selected` stays on screen, moving from `top` as little as
/// it can.
pub fn follow(top: usize, selected: usize, visible: usize, len: usize) -> usize {
    let visible = if visible == 0 { 1 } else { visible };
    let mut first = top;
    if selected < top {
        first = selected;
    } else if selected - top >= visible {
        first = selected - visible + 1;
    }
    least(first, len.saturating_sub(1))
}

/// The visible part of one glyph.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Clip {
    /// Leftmost visible cell, relative to the window's origin.
    pub x: usize,
    /// Visible cell count.
    pub width: usize,
    /// The whole glyph is visible; otherwise its visible cells are drawn
    /// as blanks, never half a glyph.
    pub complete: bool,
}

/// The cells of a glyph at `cell..cell + width` that fall in the window
/// `origin..origin + columns`; `None` when it has no cell there.
pub fn clip(cell: usize, width: usize, origin: usize, columns: usize) -> Option<Clip> {
    let left = if cell > origin { cell } else { origin };
    let end = cell.saturating_add(width);
    let right = least(end, origin.saturating_add(columns));
    if left < right {
        Some(Clip {
            x: left - origin,
            width: right - left,
            complete: left == cell && right == end,
        })
    } else {
        None
    }
}

/// A rectangle of cells: columns `x..x + width`, rows `y..y + height`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Whether `a` holds every cell of `b`.
pub fn covers(a: Rect, b: Rect) -> bool {
    if b.width == 0 || b.height == 0 {
        return true;
    }
    a.x <= b.x
        && a.y <= b.y
        && b.width <= a.width
        && b.height <= a.height
        && b.x - a.x <= a.width - b.width
        && b.y - a.y <= a.height - b.height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_stops_at_the_last_line() {
        assert_eq!(rows(0, 10, 100), (0, 10));
        assert_eq!(rows(95, 10, 100), (95, 100));
        assert_eq!(rows(120, 10, 100), (100, 100));
        assert_eq!(rows(usize::MAX, 10, 100), (100, 100));
    }

    #[test]
    fn a_top_past_the_last_screen_comes_back() {
        assert_eq!(clamp_top(90, 20, 100), 80);
        assert_eq!(clamp_top(10, 20, 100), 10);
        assert_eq!(clamp_top(10, 20, 5), 0);
    }

    #[test]
    fn the_selection_stays_on_screen() {
        assert_eq!(follow(0, 3, 5, 10), 0);
        assert_eq!(follow(0, 7, 5, 10), 3);
        assert_eq!(follow(6, 2, 5, 10), 2);
        assert_eq!(follow(4, 4, 0, 10), 4);
        assert_eq!(follow(9, 0, 5, 0), 0);
    }

    #[test]
    fn a_glyph_cut_by_an_edge_is_never_whole() {
        let cut = |x, width| {
            Some(Clip {
                x,
                width,
                complete: false,
            })
        };
        assert_eq!(clip(4, 2, 5, 4), cut(0, 1));
        assert_eq!(clip(4, 2, 3, 2), cut(1, 1));
        assert_eq!(
            clip(4, 2, 3, 3),
            Some(Clip {
                x: 1,
                width: 2,
                complete: true
            })
        );
        assert_eq!(clip(4, 0, 0, 10), None);
        assert_eq!(clip(4, 2, 6, 10), None);
    }

    #[test]
    fn a_rectangle_covers_what_lies_inside_it() {
        let r = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        assert!(covers(r(0, 0, 10, 10), r(2, 2, 8, 8)));
        assert!(!covers(r(0, 0, 10, 10), r(2, 2, 9, 8)));
        assert!(!covers(r(1, 0, 10, 10), r(0, 0, 1, 1)));
        assert!(covers(r(5, 5, 0, 0), r(0, 0, 0, 7)));
    }
}
