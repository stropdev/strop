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
//!
//! The pointer runs the other way (mouse RFC): `pick` finds the pane under
//! a cell, `line_at` its line, `cell_at` its text cell and `glyph_at` the
//! glyph that owns that cell; `keep` pulls a selection into a scrolled
//! window. Proved: a click on any cell `clip` gave a glyph lands in that
//! glyph; `glyph_at` answers the glyph whose cells hold the cell, never the
//! next one, monotonically, and always a boundary a cursor can sit on;
//! `line_at` is a line the window shows; `keep` answers a row of the window
//! that the next frame's `follow` leaves where it is; `pick` answers the
//! first rectangle that holds the cell.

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

/// The text cell under screen column `x` of a pane whose text starts
/// `inset` columns in and is scrolled `origin` cells; `None` in the gutter.
pub fn cell_at(x: usize, inset: usize, origin: usize) -> Option<usize> {
    if x < inset {
        None
    } else {
        Some((x - inset).saturating_add(origin))
    }
}

/// The glyph that owns text cell `cell`. `starts` holds each glyph's first
/// cell, ascending; `end` is the cell after the last glyph. Past the end
/// it is the last glyph, or `starts.len()` when `past_end` (Insert, Visual).
pub fn glyph_at(starts: &[usize], end: usize, cell: usize, past_end: bool) -> usize {
    let n = starts.len();
    if n == 0 {
        return 0;
    }
    if cell >= end {
        return if past_end { n } else { n - 1 };
    }
    let mut i = 1;
    while i < n && starts[i] <= cell {
        i += 1;
    }
    i - 1
}

/// The line a pane with `top` shows on `row`, kept on a document of `lines`.
pub fn line_at(top: usize, row: usize, lines: usize) -> usize {
    least(top.saturating_add(row), lines.saturating_sub(1))
}

/// The row nearest `selected` that a window of `visible` rows (at least
/// one) from `top` shows, kept on a document of `len` rows.
pub fn keep(selected: usize, top: usize, visible: usize, len: usize) -> usize {
    let visible = if visible == 0 { 1 } else { visible };
    let bottom = len.saturating_sub(1);
    let first = least(top, bottom);
    let last = least(top.saturating_add(visible - 1), bottom);
    if selected < first {
        first
    } else if selected > last {
        last
    } else {
        selected
    }
}

/// The first of `rects` that holds the cell `(x, y)`.
pub fn pick(rects: &[Rect], x: usize, y: usize) -> Option<usize> {
    let mut i = 0;
    while i < rects.len() {
        let r = rects[i];
        if r.x <= x && x - r.x < r.width && r.y <= y && y - r.y < r.height {
            return Some(i);
        }
        i += 1;
    }
    None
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

    #[test]
    fn a_click_in_the_gutter_is_no_cell() {
        assert_eq!(cell_at(2, 4, 0), None);
        assert_eq!(cell_at(4, 4, 0), Some(0));
        assert_eq!(cell_at(7, 4, 10), Some(13));
    }

    #[test]
    fn both_cells_of_a_wide_glyph_pick_it() {
        // "a界b": cells 0, 1-2, 3; end 4
        let starts = [0, 1, 3];
        assert_eq!(glyph_at(&starts, 4, 0, false), 0);
        assert_eq!(glyph_at(&starts, 4, 1, false), 1);
        assert_eq!(glyph_at(&starts, 4, 2, false), 1);
        assert_eq!(glyph_at(&starts, 4, 3, false), 2);
        assert_eq!(glyph_at(&starts, 4, 9, false), 2);
        assert_eq!(glyph_at(&starts, 4, 9, true), 3);
        assert_eq!(glyph_at(&[], 0, 5, false), 0);
    }

    #[test]
    fn a_row_past_the_document_is_its_last_line() {
        assert_eq!(line_at(10, 3, 100), 13);
        assert_eq!(line_at(95, 9, 100), 99);
        assert_eq!(line_at(0, 0, 0), 0);
    }

    #[test]
    fn a_selection_is_pulled_to_the_nearest_shown_row() {
        assert_eq!(keep(5, 10, 5, 100), 10);
        assert_eq!(keep(12, 10, 5, 100), 12);
        assert_eq!(keep(40, 10, 5, 100), 14);
        assert_eq!(keep(140, 98, 5, 100), 99);
        assert_eq!(keep(3, 3, 0, 100), 3);
    }

    #[test]
    fn the_first_rectangle_holding_the_cell_is_picked() {
        let r = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        let rects = [r(0, 0, 10, 5), r(10, 0, 10, 5), r(0, 0, 20, 10)];
        assert_eq!(pick(&rects, 3, 3), Some(0));
        assert_eq!(pick(&rects, 10, 0), Some(1));
        assert_eq!(pick(&rects, 10, 7), Some(2));
        assert_eq!(pick(&rects, 20, 0), None);
    }

    fn rect(x: usize, y: usize, width: usize, height: usize) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_selection_inside_a_scrolled_list_does_not_move_it() {
        assert_eq!(follow(4, 4, 5, 10), 4);
        assert_eq!(follow(4, 8, 5, 10), 4);
        assert_eq!(follow(4, 9, 5, 10), 5);
    }

    #[test]
    fn a_rectangle_inside_another_one_must_fit_from_its_offset() {
        // a rectangle not at the origin holds one at the same corner
        assert!(covers(rect(5, 5, 10, 10), rect(5, 5, 5, 5)));
        assert!(covers(rect(5, 5, 10, 10), rect(10, 10, 5, 5)));
        // one sticking out of the right edge, or the bottom, is not held
        assert!(!covers(rect(0, 0, 10, 10), rect(8, 0, 5, 1)));
        assert!(!covers(rect(0, 0, 10, 10), rect(0, 8, 1, 5)));
        assert!(!covers(rect(5, 5, 10, 10), rect(11, 5, 5, 1)));
        assert!(!covers(rect(5, 5, 10, 10), rect(5, 11, 1, 5)));
    }

    #[test]
    fn a_cell_picks_a_pane_by_its_offset_from_the_pane() {
        let panes = [rect(2, 2, 3, 3), rect(5, 2, 3, 3)];
        assert_eq!(pick(&panes, 3, 3), Some(0));
        assert_eq!(pick(&panes, 4, 4), Some(0));
        assert_eq!(pick(&panes, 5, 2), Some(1));
        assert_eq!(pick(&panes, 8, 2), None);
        assert_eq!(pick(&panes, 2, 5), None);
        assert_eq!(pick(&panes, 1, 3), None);
        assert_eq!(pick(&panes, 3, 1), None);
    }
}
