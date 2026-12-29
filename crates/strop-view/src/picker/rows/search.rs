//! One Search row per hit. The source witness stays visible even when
//! With has no edit to show or the hit is left out of the review.
use std::path::Path;

use ratatui::style::{Modifier, Style};
use ratatui::text::Line;

use super::super::window::{inline_window, match_window};
use super::{finish, generic_row, plain, split_chars};
use crate::block::heading;
use crate::card::row_marker;
use crate::file_name;
use crate::style::Tokens;

/// With leaves the space between the file and its count blank.
pub(super) fn with_header(
    t: &Tokens,
    location: &strop_core::workspace::ResourceLocation,
    root: &Path,
    hits: Option<usize>,
    width: u16,
) -> Line<'static> {
    let label = file_name::Label::from_location(location, root);
    let count = hits.map_or_else(String::new, |n| n.to_string());
    let room = usize::from(width).saturating_sub(2);
    let reserve = count.len().saturating_add(2);
    let show_count = !count.is_empty() && room > reserve;
    let label = label.clipped(if show_count {
        room.saturating_sub(reserve)
    } else {
        room
    });
    let quiet = Style::default().fg(t.muted);
    let mut spans = vec![plain(" ", quiet)];
    if let Some(host) = &label.authority {
        spans.push(plain(format!("{host} "), quiet));
    }
    let (dir, name) = file_name::split(&label.path);
    spans.push(plain(dir, quiet));
    spans.push(plain(
        name,
        file_name::name_style(file_name::Role::Heading, t),
    ));
    if show_count {
        let pad = room
            .saturating_sub(label.width())
            .saturating_sub(count.len());
        spans.push(plain(" ".repeat(pad), quiet));
        spans.push(plain(count, quiet));
    }
    finish(t, spans, width, false)
}

/// One header per file group (U7): the ruled heading every block draws
/// (0100 §3.2) with a one-cell blank gutter — the file name in the
/// heading idiom, a faint leader, the file's hit count in secondary at
/// the right edge, and one cell of padding after it.
pub(super) fn file_header(
    t: &Tokens,
    location: &strop_core::workspace::ResourceLocation,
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

#[derive(Clone, Copy)]
pub(super) enum SearchMode<'a> {
    Find,
    With(Option<&'a strop_picker::Replacer>),
}

pub(super) fn search_row(
    t: &Tokens,
    item: &strop_picker::Item,
    mode: SearchMode<'_>,
    excluded: bool,
    width: u16,
    active: bool,
    tab: usize,
) -> Line<'static> {
    let strop_picker::Payload::Grep {
        line,
        col,
        match_len,
        line_text,
        ..
    } = &item.payload
    else {
        return generic_row(t, item, &[], width, active);
    };
    let (start, end) = strop_picker::replace_span(line_text, *col, *match_len);
    let band = if active { t.raised } else { t.surface };
    let quiet = Style::default().fg(t.readable(t.muted, band));
    let context = Style::default().fg(t.text);
    let with = matches!(mode, SearchMode::With(_));
    let mut numbers = format!(" {line:>4}  ");
    let room = usize::from(width).saturating_sub(1);
    const LEFT_OUT: &str = "left out";
    let left_out = excluded && with && room >= LEFT_OUT.len().saturating_add(4);
    let budget = match mode {
        SearchMode::Find => room.saturating_sub(2),
        SearchMode::With(_) if left_out => room.saturating_sub(LEFT_OUT.len().saturating_add(2)),
        SearchMode::With(_) => room,
    };
    // Keep the arrow and room on both sides before the number on tiny grids.
    if with && budget < numbers.len().saturating_add(6) {
        numbers.clear();
    }
    let budget = budget.saturating_sub(numbers.len());
    let mut spans = vec![row_marker(active, t)];
    if excluded && !numbers.is_empty() {
        // V2-03 (#1191): column-1 skip mark × with aligned muted line number.
        spans.push(plain("×", quiet.add_modifier(Modifier::BOLD)));
        spans.push(plain(format!("{line:>4}  "), Style::default().fg(t.faint)));
    } else {
        spans.push(plain(
            numbers,
            if with {
                quiet
            } else {
                Style::default().fg(t.secondary)
            },
        ));
    }
    if budget == 0 && with {
        return finish(t, spans, width, active);
    }
    // Expand the same captures the review uses. A stale witness has no edit.
    let delta = match mode {
        SearchMode::With(Some(replacer)) if !excluded => {
            line_text.get(start..end).and_then(|hit| replacer.text(hit))
        }
        SearchMode::With(_) | SearchMode::Find => None,
    };
    if let Some(delta) = delta {
        let edit = inline_window(line_text, start, end, &delta, budget, tab);
        let old = Style::default()
            .fg(t.readable(t.diff_del, t.diff_del_bg))
            .bg(t.diff_del_bg);
        let new = Style::default()
            .fg(t.readable(t.diff_add, t.diff_add_strong_bg))
            .bg(t.diff_add_strong_bg)
            .add_modifier(Modifier::BOLD);
        spans.extend([
            plain(edit.prefix, context),
            plain(edit.old, old),
            plain("→", quiet),
            plain(edit.new, new),
            plain(edit.suffix, context),
        ]);
    } else {
        let (window, (lo, hi)) = match_window(line_text, start, end, budget, tab);
        if excluded {
            let ink = quiet.add_modifier(Modifier::CROSSED_OUT);
            spans.push(plain(window, ink));
            if left_out {
                let used = spans.iter().map(ratatui::text::Span::width).sum::<usize>();
                spans.push(plain(
                    " ".repeat(room.saturating_sub(used).saturating_sub(LEFT_OUT.len())),
                    quiet,
                ));
                spans.push(plain(LEFT_OUT, quiet.add_modifier(Modifier::ITALIC)));
            }
        } else {
            let (prefix, rest) = split_chars(&window, lo);
            let (hit, suffix) = split_chars(rest, hi.saturating_sub(lo));
            let ink = context.add_modifier(Modifier::BOLD);
            spans.extend([
                plain(prefix, context),
                plain(hit, if with { ink.bg(t.pair) } else { ink }),
                plain(suffix, context),
            ]);
        }
    }
    // Lay the band below the evidence, not over its tints.
    finish(t, spans, width, false).style(Style::default().bg(band))
}
