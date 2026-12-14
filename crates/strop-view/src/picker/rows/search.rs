//! Search (grep) rows: one header per file group (U7), one row per hit
//! with its match emphasized, the replacement delta beneath it when a
//! replacement is visible, and excluded hits struck through (rule 5).
use std::collections::HashSet;
use std::path::Path;

use ratatui::style::{Modifier, Style};
use ratatui::text::Line;

use super::super::window::{match_window, replacement_window};
use super::super::EditSide;
use super::{emphasis, finish, generic_row, plain, split_chars};
use crate::block::heading;
use crate::card::row_marker;
use crate::clip;
use crate::file_name;
use crate::style::Tokens;

/// Distinct files among the included Search hits.
pub(in crate::picker) fn file_count(picker: &strop_picker::Picker) -> usize {
    let mut files: HashSet<&Path> = HashSet::new();
    for (index, item) in picker.items.iter().enumerate() {
        if picker.is_excluded(index) {
            continue;
        }
        if let strop_picker::Payload::Grep { location, .. } = &item.payload {
            files.insert(location.path.as_path());
        }
    }
    files.len()
}

// ---- Search rows ------------------------------------------------------------

/// One header per file group (U7): the ruled heading every block draws
/// (0100 §3.2) with a one-cell blank gutter — the file name in the
/// heading idiom, a faint leader, the file's hit count in secondary at
/// the right edge, and one cell of padding after it.
pub(super) fn file_header(
    t: &Tokens,
    location: &strop_workspace::ResourceLocation,
    root: &Path,
    hits: Option<usize>,
    width: u16,
) -> Line<'static> {
    let label = file_name::Label::from_location(location, root);
    let heading = heading::Heading {
        gutter: 1,
        rule: heading::Rule::None,
        name: heading::Name::Path(&label),
        marks: Vec::new(),
        fact: hits.map_or_else(Vec::new, |hits| heading::fact(t, hits.to_string())),
        focus: heading::Focus::Plain,
    };
    let drawn = heading.draw(t, usize::from(width).saturating_sub(1));
    let mut spans = drawn.gutter;
    spans.extend(drawn.text);
    spans.push(plain(" ", Style::default()));
    finish(t, spans, width, false)
}

/// Match columns for the window's own char coordinates.
fn match_cols_in_window((start, end): (usize, usize)) -> Vec<u32> {
    (u32::try_from(start).unwrap_or(u32::MAX)..u32::try_from(end).unwrap_or(u32::MAX)).collect()
}

/// One hit: `▌  22  …ot file identity. The modeline…` — line number
/// right-aligned in secondary, the window with its match emphasized;
/// an excluded hit renders struck through in muted (no `[x]`, rule 5).
/// With a replacement visible, the `+` delta line follows.
pub(super) fn search_rows(
    t: &Tokens,
    item: &strop_picker::Item,
    replacer: Option<&strop_picker::Replacer>,
    excluded: bool,
    width: u16,
    active: bool,
    tab: usize,
) -> Vec<Line<'static>> {
    let strop_picker::Payload::Grep {
        line,
        col,
        match_len,
        line_text,
        ..
    } = &item.payload
    else {
        return vec![generic_row(t, item, &[], width, active)];
    };
    // The same checked byte span drives source evidence and the optional delta.
    let (s, e) = strop_picker::replace_span(line_text, *col, *match_len);
    let numbers = format!(" {line:>4}  ");
    let numbers_w = clip::width(&numbers);
    let code_budget = usize::from(width).saturating_sub(numbers_w.saturating_add(3));
    // The hit's own replacement (captures expand per hit); a hit the term
    // no longer matches shows no delta, as the review will refuse it.
    let delta = replacer
        .filter(|_| !excluded)
        .and_then(|replacer| replacer.text(&line_text[s..e]));
    let old_window = match_window(line_text, s, e, code_budget, tab);
    if let Some(delta) = delta {
        let new_window = replacement_window(line_text, s, e, &delta, code_budget, tab);
        let padding = " ".repeat(numbers_w);
        return vec![
            edit_row(t, EditSide::Old, numbers, old_window, width, active),
            edit_row(t, EditSide::New, padding, new_window, width, active),
        ];
    }
    let (window, matched) = old_window;
    let (ink, evidence) = if excluded {
        (
            Style::default()
                .fg(t.muted)
                .add_modifier(Modifier::CROSSED_OUT),
            Vec::new(),
        )
    } else {
        (Style::default().fg(t.text), match_cols_in_window(matched))
    };
    let mut old = vec![
        row_marker(active, t),
        plain(numbers, Style::default().fg(t.secondary)),
    ];
    old.extend(emphasis(t, &window, &evidence, ink));
    let mut lines = vec![finish(t, old, width, active)];
    if replacer.is_some() {
        lines.push(finish(t, Vec::new(), width, active));
    }
    lines
}

/// The window already expanded tabs and rounded the hit to whole graphemes.
/// Its char range, not another search, identifies exactly one edit.
fn edit_row(
    t: &Tokens,
    side: EditSide,
    numbers: String,
    (window, (start, end)): (String, (usize, usize)),
    width: u16,
    active: bool,
) -> Line<'static> {
    let (corner, sign, fg) = match side {
        EditSide::Old => ("╭", "- ", t.diff_del),
        EditSide::New => ("╰", "+ ", t.diff_add),
    };
    let band = if active { t.raised } else { t.surface };
    // If even the gutter doesn't fit, yield the number before either
    // sign, and keep the joining corners whenever two cells remain.
    let compact = usize::from(width) < numbers.len().saturating_add(3);
    let context = Style::default().fg(t.secondary);
    let (prefix, rest) = split_chars(&window, start);
    let (edit, suffix) = split_chars(rest, end.saturating_sub(start));
    let spans = vec![
        if width < 2 {
            plain("", Style::default())
        } else if active {
            plain(corner, Style::default().fg(t.accent))
        } else {
            row_marker(false, t)
        },
        plain(if compact { String::new() } else { numbers }, context),
        plain(
            if width < 3 { sign.trim_end() } else { sign },
            Style::default()
                .fg(t.readable(fg, band))
                .add_modifier(Modifier::BOLD),
        ),
        plain(prefix, context),
        plain(edit, side.ink(t)),
        plain(suffix, context),
    ];
    // Set the band beneath the spans so the edit keeps its own tint.
    finish(t, spans, width, false).style(Style::default().bg(band))
}
