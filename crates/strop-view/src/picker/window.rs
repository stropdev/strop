//! Cell-budgeted match windows. Seek around the known byte span rather than
//! allocating/scanning a complete long line on every frame.
use strop_core::layout::{printable_grapheme, RopeGraphemes};
use strop_engine::view::clip;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

fn char_floor(input: &str, at: usize) -> usize {
    let mut at = at.min(input.len());
    while !input.is_char_boundary(at) {
        at = at.saturating_sub(1);
    }
    at
}
fn grapheme_floor(input: &str, at: usize) -> usize {
    let at = char_floor(input, at);
    let mut cursor = GraphemeCursor::new(at, input.len(), true);
    if matches!(cursor.is_boundary(input, 0), Ok(true)) {
        at
    } else {
        input[..at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(start, _)| start)
    }
}
fn before(input: &str, end: usize, cells: usize, tab: usize) -> usize {
    let mut used = 0usize;
    let mut start = end;
    for (at, grapheme) in input[..end].grapheme_indices(true).rev() {
        let width = if grapheme == "\t" {
            tab
        } else {
            clip::width(grapheme)
        };
        if used.saturating_add(width) > cells {
            break;
        }
        used = used.saturating_add(width);
        start = at;
    }
    start
}
fn after(input: &str, start: usize, cells: usize, tab: usize) -> usize {
    let mut end = start;
    for (glyph, grapheme) in RopeGraphemes::new(input[start..].into(), tab) {
        if glyph.cell.get().saturating_add(glyph.width) > cells {
            break;
        }
        end = start
            .saturating_add(glyph.byte)
            .saturating_add(grapheme.len());
    }
    end
}

pub(super) fn match_window(
    line: &str,
    start: usize,
    end: usize,
    budget: usize,
    tab: usize,
) -> (String, (usize, usize)) {
    if budget == 0 {
        return (String::new(), (0, 0));
    }
    let start = char_floor(line, start);
    let end = char_floor(line, end.max(start));
    let whole_fits = after(line, 0, budget, tab) == line.len();
    let match_start = grapheme_floor(line, start);
    let from = if whole_fits {
        0
    } else if after(line, match_start, budget.saturating_sub(2), tab) < end {
        match_start
    } else {
        before(line, match_start, budget.checked_div(3).unwrap_or(0), tab)
    };
    let mut output = String::new();
    let mut used = 0usize;
    let mut chars = 0usize;
    if from > 0 {
        output.push('…');
        used = 1;
        chars = 1;
    }
    let mut match_lo = None;
    let mut match_hi = 0;
    let mut reached = from;
    for (glyph, grapheme) in RopeGraphemes::new(line[from..].into(), tab) {
        let source_start = from.saturating_add(glyph.byte);
        let source_end = source_start.saturating_add(grapheme.len());
        let tail = usize::from(source_end < line.len());
        if used.saturating_add(glyph.width).saturating_add(tail) > budget {
            break;
        }
        let count = if grapheme == "\t" {
            output.extend(std::iter::repeat_n(' ', glyph.width));
            glyph.width
        } else {
            let shown = printable_grapheme(&grapheme);
            output.push_str(shown);
            shown.chars().count()
        };
        if source_start < end && start < source_end {
            match_lo.get_or_insert(chars);
            match_hi = chars.saturating_add(count);
        }
        chars = chars.saturating_add(count);
        used = used.saturating_add(glyph.width);
        reached = source_end;
    }
    if reached < line.len() && used < budget {
        output.push('…');
    }
    (output, match_lo.map_or((0, 0), |first| (first, match_hi)))
}

/// The four independently styled parts of one edit. The arrow between
/// old and new is a cell in the budget, never parsed out of user text.
#[derive(Debug)]
pub(super) struct InlineEdit {
    pub prefix: String,
    pub old: String,
    pub new: String,
    pub suffix: String,
}

/// One bounded fragment, with tabs at the stops of its containing line.
fn fragment(text: &str, column: usize, cells: usize, tab: usize) -> String {
    let mut shown = String::new();
    let origin = strop_core::id::DisplayColumn::new(column);
    for (glyph, grapheme) in RopeGraphemes::new_at(text.into(), tab, origin) {
        if glyph
            .cell
            .get()
            .saturating_sub(column)
            .saturating_add(glyph.width)
            > cells
        {
            shown.push('…');
            break;
        }
        if grapheme == "\t" {
            shown.extend(std::iter::repeat_n(' ', glyph.width));
        } else {
            shown.push_str(printable_grapheme(&grapheme));
        }
    }
    shown
}

pub(super) fn inline_window(
    line: &str,
    start: usize,
    end: usize,
    replacement: &str,
    budget: usize,
    tab: usize,
) -> InlineEdit {
    // The edit addresses bytes. If it only changes part of a cluster,
    // show the untouched bytes of that cluster on both sides of the arrow.
    let lo = grapheme_floor(line, start);
    let mut hi = grapheme_floor(line, end);
    if hi < end {
        let cluster = line
            .split_at(hi)
            .1
            .graphemes(true)
            .next()
            .unwrap_or_default();
        hi = hi.saturating_add(cluster.len());
    }
    let (before_hit, rest) = line.split_at(lo);
    let (hit, after_hit) = rest.split_at(hi.saturating_sub(lo));
    let whole;
    let replacement = if lo == start && hi == end {
        replacement
    } else {
        let (left, _) = hit.split_at(start.saturating_sub(lo));
        let (_, right) = hit.split_at(end.saturating_sub(lo));
        whole = format!("{left}{replacement}{right}");
        &whole
    };
    let from = before(line, lo, budget, tab);
    let mut prefix = fragment(before_hit.split_at(from).1, 0, budget, tab);
    if from > 0 {
        prefix.insert(0, '…');
    }
    let column = clip::width(&prefix);
    let room = budget.saturating_sub(1);
    let old = fragment(hit, column, room, tab);
    let new = fragment(replacement, column, room, tab);
    let old_width = clip::width(&old);
    let new_width = clip::width(&new);
    // Keep both sides before any context. A short side donates its spare cells.
    let old_room = room
        .saturating_sub(new_width.min(room.div_ceil(2)))
        .min(old_width);
    let new_room = room.saturating_sub(old_room).min(new_width);
    let context = room.saturating_sub(old_room).saturating_sub(new_room);
    let suffix = fragment(after_hit, column.saturating_add(new_width), context, tab);
    let suffix_width = clip::width(&suffix);
    let left = context
        .saturating_sub(suffix_width.min(context.checked_div(2).unwrap_or(0)))
        .min(column);
    let trim_end = |text: String, width, room| {
        if width <= room {
            text
        } else {
            clip::clip_end(&text, room).into_owned()
        }
    };
    InlineEdit {
        prefix: if column <= left {
            prefix
        } else {
            clip::clip_start(&prefix, left).into_owned()
        },
        old: trim_end(old, old_width, old_room),
        new: trim_end(new, new_width, new_room),
        suffix: trim_end(suffix, suffix_width, context.saturating_sub(left)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn whitespace_and_unicode_keep_exact_match_evidence() {
        let text = "    界e\u{301} match";
        let start = text.find("match").unwrap();
        let (window, span) = match_window(text, start, start + 5, 30, 4);
        assert!(window.starts_with("    界e\u{301}"));
        assert_eq!(
            window
                .chars()
                .skip(span.0)
                .take(span.1 - span.0)
                .collect::<String>(),
            "match"
        );
    }
    #[test]
    fn zero_width_and_end_of_line_matches_never_index_past_text() {
        for budget in 0..5 {
            let (window, _) = match_window("界界", 6, 6, budget, 4);
            assert!(clip::width(&window) <= budget);
            let (window, _) = match_window("", 0, 0, budget, 4);
            assert!(window.is_empty());
        }
    }
    #[test]
    fn long_replacements_keep_only_visible_context() {
        let line = format!("{}needle{}", "x".repeat(100_000), "z".repeat(100_000));
        let edit = inline_window(&line, 100_000, 100_006, "界new", 20, 4);
        assert_eq!(edit.old, "needle");
        assert_eq!(edit.new, "界new");
        assert!(edit.prefix.starts_with('…') && edit.suffix.ends_with('…'));
        assert!(clip::width(&edit.prefix) + 6 + 1 + 5 + clip::width(&edit.suffix) <= 20);
    }

    #[test]
    fn inline_tabs_and_partial_cluster_edits_use_the_original_hit() {
        let edit = inline_window("x\te\u{301}!", 2, 3, "a", 40, 4);
        assert_eq!(edit.prefix, "x   ");
        assert_eq!(edit.old, "e\u{301}");
        assert_eq!(edit.new, "a\u{301}");
        assert_eq!(edit.suffix, "!");
        let edit = inline_window("hi\tx", 2, 3, "o\t", 40, 4);
        assert_eq!(edit.old, "  ");
        assert_eq!(edit.new, "o ");
        assert_eq!(edit.suffix, "x");
    }
}
