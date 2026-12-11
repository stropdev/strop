//! The byte ranges one highlight request covers (0111 decision 6).
//!
//! Like vim's `synmaxcol`, a line is highlighted only up to a budget: the
//! rest of a longer line keeps the default colour. vim counts the budget
//! in bytes (its columns are byte indices) and defaults it to 3000; strop
//! uses the same number with the same unit. 3000 bytes is about 20 screen
//! widths of ASCII, far more than a reader scrolls through on one line,
//! while a minified 2.4 MB line no longer turns every keystroke into a
//! million captures. The budget is a property of the line, not of the
//! window, so a byte's colour still does not depend on where the window
//! starts.
use crate::Span;
use ropey::Rope;

/// Bytes of a line that are highlighted, counted from the line's start.
pub const LINE_BUDGET: usize = 3000;

/// `[first, last)` minus every byte past [`LINE_BUDGET`] on its line, as
/// sorted, disjoint, non-empty ranges. Cuts land on char boundaries.
pub(crate) fn segments(rope: &Rope, first: usize, last: usize) -> Vec<(usize, usize)> {
    let last = last.min(rope.len_bytes());
    if first >= last {
        return Vec::new();
    }
    let mut line = rope.byte_to_line(first);
    // fast path: no line touching the window can outgrow the budget
    if last.saturating_sub(rope.line_to_byte(line)) <= LINE_BUDGET {
        return vec![(first, last)];
    }
    let mut segments = Vec::new();
    let mut start = first;
    let lines = rope.len_lines();
    while line < lines {
        let line_start = rope.line_to_byte(line);
        if line_start >= last {
            break;
        }
        let next = rope.line_to_byte(line.saturating_add(1));
        let cut = line_start.saturating_add(LINE_BUDGET);
        if next > cut {
            let cut = rope.char_to_byte(rope.byte_to_char(cut));
            let end = cut.min(last);
            if start < end {
                segments.push((start, end));
            }
            start = next.max(start);
        }
        line = line.saturating_add(1);
    }
    if start < last {
        segments.push((start, last));
    }
    segments
}

/// Sorted disjoint `spans` intersected with sorted disjoint `segments`.
pub(crate) fn clip_to(spans: Vec<Span>, segments: &[(usize, usize)]) -> Vec<Span> {
    let mut out = Vec::with_capacity(spans.len());
    let mut at = 0;
    for span in spans {
        while segments
            .get(at)
            .is_some_and(|segment| segment.1 <= span.start)
        {
            at = at.saturating_add(1);
        }
        for &(a, b) in segments
            .get(at..)
            .unwrap_or_default()
            .iter()
            .take_while(|(a, _)| *a < span.end)
        {
            let (start, end) = (span.start.max(a), span.end.min(b));
            if start < end {
                out.push(Span { start, end, ..span });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_lines_are_one_segment() {
        let rope = Rope::from_str("a\nbb\nccc\n");
        assert_eq!(segments(&rope, 0, rope.len_bytes()), vec![(0, 9)]);
        assert_eq!(segments(&rope, 2, 5), vec![(2, 5)]);
        assert_eq!(segments(&rope, 5, 5), Vec::<(usize, usize)>::new());
    }

    #[test]
    fn a_long_line_is_cut_at_the_budget() {
        let long = "x".repeat(LINE_BUDGET * 3);
        let text = format!("ab\n{long}\ncd\n");
        let rope = Rope::from_str(&text);
        let line1 = 3;
        let line2 = line1 + long.len() + 1;
        assert_eq!(
            segments(&rope, 0, rope.len_bytes()),
            vec![(0, line1 + LINE_BUDGET), (line2, rope.len_bytes())]
        );
        // a window starting past the cut on the long line covers nothing there
        assert_eq!(
            segments(&rope, line1 + LINE_BUDGET + 10, line2 + 1),
            vec![(line2, line2 + 1)]
        );
        // a window inside the budget is untouched
        assert_eq!(
            segments(&rope, line1 + 5, line1 + 50),
            vec![(line1 + 5, line1 + 50)]
        );
    }

    #[test]
    fn cuts_land_on_char_boundaries() {
        let text = format!(
            "{}é{}\n",
            "x".repeat(LINE_BUDGET - 1),
            "y".repeat(LINE_BUDGET)
        );
        let rope = Rope::from_str(&text);
        // the budget falls inside `é` (bytes LINE_BUDGET-1 .. LINE_BUDGET+1)
        assert_eq!(
            segments(&rope, 0, rope.len_bytes()),
            vec![(0, LINE_BUDGET - 1)]
        );
    }

    #[test]
    fn a_window_over_a_long_line_is_cut_where_the_line_and_window_end() {
        let long = "x".repeat(LINE_BUDGET + 10);
        let text = format!(
            "{long}
ab
{long}
"
        );
        let rope = Rope::from_str(&text);
        let second = LINE_BUDGET + 11;
        let third = second + 3;
        // the window ends inside the first line's budget
        assert_eq!(segments(&rope, 5, 100), vec![(5, 100)]);
        // the window ends in the budget of the third line: its own end is the cut
        assert_eq!(
            segments(&rope, 0, third + 10),
            vec![(0, LINE_BUDGET), (second, third + 10)]
        );
        // the window reaches the next line's first byte exactly
        assert_eq!(segments(&rope, 0, second), vec![(0, LINE_BUDGET)]);
        assert_eq!(
            segments(&rope, 0, second + 1),
            vec![(0, LINE_BUDGET), (second, second + 1)]
        );
        // a line one byte under the budget is whole
        let exact = format!(
            "{}
z
",
            "y".repeat(LINE_BUDGET - 1)
        );
        let rope = Rope::from_str(&exact);
        assert_eq!(
            segments(&rope, 0, rope.len_bytes()),
            vec![(0, rope.len_bytes())]
        );
        // a line of exactly the budget loses only its newline
        let tight = format!(
            "{}
{}
",
            "y".repeat(LINE_BUDGET),
            "z".repeat(LINE_BUDGET + 1)
        );
        let rope = Rope::from_str(&tight);
        assert_eq!(
            segments(&rope, 0, rope.len_bytes()),
            vec![(0, LINE_BUDGET), (LINE_BUDGET + 1, 2 * LINE_BUDGET + 1)]
        );
    }

    #[test]
    fn a_window_starting_exactly_at_the_cut_has_no_empty_segment() {
        let long = "x".repeat(LINE_BUDGET + 10);
        let rope = Rope::from_str(&format!("{long}\nab\n"));
        let second = LINE_BUDGET + 11;
        assert_eq!(
            segments(&rope, LINE_BUDGET, rope.len_bytes()),
            vec![(second, rope.len_bytes())]
        );
        assert_eq!(
            segments(&rope, LINE_BUDGET - 1, rope.len_bytes()),
            vec![(LINE_BUDGET - 1, LINE_BUDGET), (second, rope.len_bytes())]
        );
    }

    fn span(start: usize, end: usize) -> Span {
        Span {
            start,
            end,
            class: crate::Class::Keyword,
            emphasis: crate::Emphasis::default(),
        }
    }

    #[test]
    fn spans_are_clipped_to_the_segments_that_overlap_them() {
        let clip = |spans: Vec<Span>, segments: &[(usize, usize)]| {
            clip_to(spans, segments)
                .into_iter()
                .map(|s| (s.start, s.end))
                .collect::<Vec<_>>()
        };
        assert_eq!(clip(vec![span(2, 6)], &[(0, 4)]), [(2, 4)]);
        assert_eq!(clip(vec![span(2, 6)], &[(4, 10)]), [(4, 6)]);
        assert_eq!(clip(vec![span(2, 6)], &[(0, 3), (5, 9)]), [(2, 3), (5, 6)]);
        // a segment ending where the span starts, or starting where it ends, shares no byte
        assert_eq!(clip(vec![span(4, 6)], &[(0, 4), (6, 9)]), []);
        assert_eq!(clip(vec![span(4, 6)], &[(0, 4)]), []);
        assert_eq!(clip(vec![span(4, 6)], &[(6, 9)]), []);
        // later spans start from the segment the earlier ones left off at
        assert_eq!(
            clip(
                vec![span(0, 2), span(5, 7), span(8, 12)],
                &[(0, 1), (6, 10)]
            ),
            [(0, 1), (6, 7), (8, 10)]
        );
        assert_eq!(clip(vec![], &[(0, 1)]), []);
        assert_eq!(clip(vec![span(0, 2)], &[]), []);
    }
}
