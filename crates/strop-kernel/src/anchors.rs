//! Position-mapping rules for document holders (`#512`, D-011):
//!
//! - `Rule`: closed list of holder remapping rules (`docs/specs/positions.md`).
//! - `map_mark` (`POS-5`): Vim mark-with-line rule.
//! - `map_line_mark` (`POS-6`): `gv` / `gi` row rule (`LinePos::through_edit`).
//! - `map_line_entry` (`POS-7`): `:g` `MarkedLines` per-line rule.
//! - `map_fragile_span` (`POS-8`): excerpt match span rule.
//! - `map_view_counters` (`POS-9`): collection view row counter rule.
//! - `original_position` (`POS-12`): word-completion journal inverse.

use crate::editmap::map_position;

/// The closed list of rules by which a document holder moves through edits
/// (`docs/specs/positions.md`, D-011).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Byte offset following `editmap::map_position`.
    Point,
    /// Span following `editmap::map_span`.
    Span { grow_at_end: bool },
    /// Span following `editmap::map_span_closed`.
    ClosedSpan,
    /// Span dropped on overlap, else both ends move as `Point`s.
    FragileSpan,
    /// Byte offset that moves as `Point` unless its whole line is deleted.
    Mark,
    /// `(row, col)` whose row tracks inserted and deleted lines.
    LineMark,
    /// Whole lines tracked by `:g` / `:v`.
    LineSet,
    /// Holder discarded on any edit it did not make.
    Dropped,
}

/// `POS-5`: move a Vim mark through one applied edit `(start, old_end, new_end)`.
///
/// A deletion that begins at column 0 (`starts_line`), covers whole lines
/// (`whole_lines`), inserts nothing (`new_end == start`), and covers `pos`
/// (`start <= pos && pos < old_end`) deletes the mark (`None`); every other
/// edit moves the mark by `editmap::map_position`.
pub fn map_mark(
    pos: usize,
    start: usize,
    old_end: usize,
    new_end: usize,
    starts_line: bool,
    whole_lines: bool,
) -> Option<usize> {
    if starts_line && whole_lines && new_end == start && start <= pos && pos < old_end {
        return None;
    }
    Some(map_position(pos, start, old_end, new_end))
}

/// `POS-6`: move a line-based mark (`gv`, `gi`) through one edit's rows.
///
/// `opens_lines` is true when the edit only inserted whole lines at column 0
/// of `old_end`, pushing the line originally at `old_end` down to `new_end`.
pub fn map_line_mark(row: usize, old_end: usize, new_end: usize, opens_lines: bool) -> usize {
    if row > old_end || (opens_lines && row == old_end) {
        row.saturating_sub(old_end).saturating_add(new_end)
    } else if row <= new_end {
        row
    } else {
        new_end
    }
}

/// `POS-7`: move one `:g` marked line `(line_start, line_end)` through one
/// edit `(start, old_end, new_end, breaks)` where `breaks` is true when the
/// inserted text ends in a line break.
///
/// Returns `None` when the edit removed the line's first byte (either taking
/// the whole line with its break or starting above it); otherwise returns
/// `Some((new_start, new_end))`.
pub fn map_line_entry(
    line_start: usize,
    line_end: usize,
    start: usize,
    old_end: usize,
    new_end: usize,
    breaks: bool,
) -> Option<(usize, usize)> {
    if line_start < start {
        let next_end = if line_end >= old_end {
            line_end.saturating_sub(old_end).saturating_add(new_end)
        } else if line_end >= start {
            start
        } else {
            line_end
        };
        Some((line_start, next_end))
    } else if line_start == start && start == old_end {
        let next_start = if breaks { new_end } else { line_start };
        let next_end = line_end.saturating_sub(old_end).saturating_add(new_end);
        Some((next_start, next_end))
    } else if line_start >= old_end {
        let next_start = line_start.saturating_sub(old_end).saturating_add(new_end);
        let next_end = line_end.saturating_sub(old_end).saturating_add(new_end);
        Some((next_start, next_end))
    } else if start < line_start || old_end > line_end {
        None
    } else {
        let next_end = line_end.saturating_sub(old_end).saturating_add(new_end);
        Some((line_start, next_end))
    }
}

/// `POS-8`: move an excerpt match span `(span_start, span_len)` through one
/// applied edit `(start, old_end, new_end)`.
///
/// Dropped (`None`) if the edit overlaps the span (`start < finish && old_end > span_start`);
/// otherwise both endpoints move as `Point`s.
pub fn map_fragile_span(
    span_start: usize,
    span_len: usize,
    start: usize,
    old_end: usize,
    new_end: usize,
) -> Option<(usize, usize)> {
    let finish = span_start.saturating_add(span_len);
    if start < finish && old_end > span_start {
        return None;
    }
    let mapped_start = map_position(span_start, start, old_end, new_end);
    let mapped_end = map_position(finish, start, old_end, new_end);
    Some((mapped_start, mapped_end.saturating_sub(mapped_start)))
}

/// A half-open byte interval `[start, end)` passed to [`map_view_counters`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}

/// `POS-9`: update a collection excerpt's `(view_line, view_lines)` row
/// counters after a view edit covering `edit_span` whose row span changed
/// from `old_end_row` to `new_end_row`.
pub fn map_view_counters(
    view_span: ByteSpan,
    view_line: usize,
    view_lines: usize,
    edit_span: ByteSpan,
    old_end_row: usize,
    new_end_row: usize,
) -> (usize, usize) {
    if edit_span.start >= view_span.start && edit_span.end <= view_span.end {
        let next_lines = if new_end_row >= old_end_row {
            view_lines.saturating_add(new_end_row - old_end_row)
        } else {
            view_lines.saturating_sub(old_end_row - new_end_row)
        };
        (view_line, next_lines)
    } else if edit_span.end <= view_span.start {
        let next_line = if new_end_row >= old_end_row {
            view_line.saturating_add(new_end_row - old_end_row)
        } else {
            view_line.saturating_sub(old_end_row - new_end_row)
        };
        (next_line, view_lines)
    } else {
        (view_line, view_lines)
    }
}

/// `POS-12`: invert a sorted, disjoint list of changed windows
/// `(before_start, before_end, after_start, after_end)` to recover the
/// original byte offset corresponding to `position` in the current buffer.
///
/// Outside every `after` window, `position` maps back by the cumulative
/// length delta of preceding windows. Inside an `after` window, `is_end`
/// selects `before_end` vs `before_start` (with `position == after_end`
/// always landing at `before_end`).
pub fn original_position(
    windows: &[(usize, usize, usize, usize)],
    position: usize,
    is_end: bool,
) -> usize {
    let mut previous_before = 0usize;
    let mut previous_after = 0usize;
    let mut i = 0usize;
    while i < windows.len() {
        let (before_start, before_end, after_start, after_end) = windows[i];
        if position < after_start || (position == after_start && !is_end) {
            return previous_before.saturating_add(position.saturating_sub(previous_after));
        }
        if position <= after_end {
            if position == after_end {
                return before_end;
            }
            return if is_end { before_end } else { before_start };
        }
        previous_before = before_end;
        previous_after = after_end;
        i += 1;
    }
    previous_before.saturating_add(position.saturating_sub(previous_after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_line_fragile_view_and_journal_rules() {
        assert_eq!(map_mark(5, 4, 10, 4, true, true), None);
        assert_eq!(map_mark(5, 4, 10, 4, false, true), Some(4));
        assert_eq!(map_mark(12, 4, 10, 4, true, true), Some(6));

        assert_eq!(map_line_mark(3, 3, 5, true), 5);
        assert_eq!(map_line_mark(3, 3, 5, false), 3);
        assert_eq!(map_line_mark(4, 3, 5, false), 6);
        assert_eq!(map_line_mark(4, 6, 2, false), 2);

        assert_eq!(map_line_entry(10, 20, 10, 10, 15, true), Some((15, 25)));
        assert_eq!(map_line_entry(10, 20, 10, 10, 15, false), Some((10, 25)));
        assert_eq!(map_line_entry(10, 20, 5, 15, 5, false), None);

        assert_eq!(map_fragile_span(10, 4, 12, 13, 12), None);
        assert_eq!(map_fragile_span(10, 4, 0, 2, 5), Some((13, 4)));

        let view = ByteSpan { start: 10, end: 30 };
        assert_eq!(
            map_view_counters(view, 5, 3, ByteSpan { start: 12, end: 20 }, 2, 4),
            (5, 5)
        );
        assert_eq!(
            map_view_counters(view, 5, 3, ByteSpan { start: 0, end: 5 }, 1, 3),
            (7, 3)
        );
        assert_eq!(
            map_view_counters(view, 5, 3, ByteSpan { start: 35, end: 40 }, 8, 10),
            (5, 3)
        );

        // Window replaced 4..7 (len 3) with 4..10 (len 6), delta +3.
        let wins = [(4, 7, 4, 10)];
        assert_eq!(original_position(&wins, 2, false), 2);
        assert_eq!(original_position(&wins, 4, false), 4);
        assert_eq!(original_position(&wins, 6, false), 4);
        assert_eq!(original_position(&wins, 6, true), 7);
        assert_eq!(original_position(&wins, 10, false), 7);
        assert_eq!(original_position(&wins, 13, false), 10);
    }
}
