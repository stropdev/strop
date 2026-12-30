//! The status buffer's adapter (0096 §2.1, drawn by 0100 §4.2): its typed
//! `StatusRow`s become block rows. Sections are ruled headings with their
//! count as the fact; file rows carry the change letter in its ink, the
//! path in the list idiom and the entry's `+N -M` as their fact; an
//! expanded file's lines carry both numbers beside their sign. The text
//! spans are the buffer line's own bytes, so search, yank and the caret
//! read real text.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::block::gutter::{self, Sign};
use crate::block::{self, diff_line, heading, Painted};
use strop_engine::view::rows::status::{StatusRow, StatusView};
use strop_git::Change;

use super::super::style::Tokens;

/// The section the cursor is in, by the nearest section heading above it.
fn section_of(view: &StatusView, line: usize) -> Option<strop_git::Section> {
    view.rows
        .get(..=line.min(view.rows.len().saturating_sub(1)))?
        .iter()
        .rev()
        .find_map(|row| match row {
            StatusRow::Section(section) => Some(*section),
            StatusRow::Head
            | StatusRow::Tracking
            | StatusRow::Blank
            | StatusRow::Clean
            | StatusRow::File(_)
            | StatusRow::Note(_)
            | StatusRow::HunkHeader { .. }
            | StatusRow::Line { .. } => None,
        })
}

/// `Upstream: name, ahead N, behind M`.
fn tracking_spans(t: &Tokens, tracking: &strop_git::Tracking) -> Vec<Span<'static>> {
    let quiet = Style::default().fg(t.muted);
    let mut spans = vec![
        Span::styled("Upstream: ", quiet),
        Span::styled(tracking.upstream.clone(), Style::default().fg(t.secondary)),
    ];
    let mut rest = String::new();
    if tracking.ahead > 0 {
        rest.push_str(&format!(", ahead {}", tracking.ahead));
    }
    if tracking.behind > 0 {
        rest.push_str(&format!(", behind {}", tracking.behind));
    }
    if !rest.is_empty() {
        spans.push(Span::styled(rest, quiet));
    }
    spans
}

/// A section's ruled heading with its count. It keeps its rule on the
/// cursor row: the band says where the cursor is, the rule where the
/// block starts.
fn section_heading<'a>(
    t: &Tokens,
    view: &'a StatusView,
    section: strop_git::Section,
    here: bool,
    text_cells: usize,
) -> Painted<'a> {
    let heading = heading::Heading {
        gutter: strop_engine::view::geometry::LIST_GUTTER,
        rule: heading::Rule::Light,
        name: heading::Name::Words(vec![Span::styled(
            section.title(),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )]),
        marks: Vec::new(),
        fact: heading::fact(t, view.count(section).to_string()),
        focus: if here {
            heading::Focus::Here
        } else {
            heading::Focus::Elsewhere
        },
    };
    Painted::heading(t, &heading, text_cells)
}

/// The entry's `+N -M` (or `binary`, or its conflict) at the right edge,
/// once the counts follow the snapshot (0101 §11).
fn file_fact(t: &Tokens, view: &StatusView, index: usize) -> Vec<Span<'static>> {
    match view.stat(index) {
        Some(stat) if stat.binary => {
            vec![Span::styled("binary", Style::default().fg(t.muted))]
        }
        Some(stat) => heading::stats(t, stat.added, stat.deleted),
        None => view.conflict_fact(index).map_or_else(Vec::new, |fact| {
            vec![
                Span::styled(fact, Style::default().fg(t.diag.warning)),
                Span::raw(" "),
            ]
        }),
    }
}

/// A file's row: change letter, path and fact.
fn file_row(
    t: &Tokens,
    view: &StatusView,
    index: usize,
    text: &str,
    selected: bool,
    text_cells: usize,
) -> Option<Vec<Span<'static>>> {
    let entry = view.entry(index)?;
    let letter = match entry.change {
        Change::Added => t.diff.add,
        Change::Deleted => t.diff.del,
        Change::Modified | Change::TypeChanged => t.diff.change,
        Change::Conflicted => t.diag.warning,
        Change::Untracked => t.muted,
    };
    let mut spans = vec![Span::styled(
        format!("{} ", entry.change.letter()),
        Style::default().fg(letter),
    )];
    let mut fact = file_fact(t, view, index);
    // The conflict letter and count share warning ink. Unlike diff
    // signs, it already clears 4.5:1 on the selected row's ground.
    if selected && entry.change != Change::Conflicted {
        for span in spans.iter_mut().chain(&mut fact) {
            span.style.fg = span.style.fg.map(|ink| {
                if ink == t.muted {
                    t.secondary
                } else {
                    diff_line::over_tint(t, ink)
                }
            });
        }
    }
    // the row idiom (0088 §2 "File names"): directory secondary, name text
    let (_, path) = text.split_once(' ')?;
    let role = if selected {
        crate::file_name::Role::Heading
    } else {
        crate::file_name::Role::Row
    };
    spans.extend(crate::file_name::spans(path, role, t));
    Some(block::fact_row(spans, fact, text_cells))
}

/// Paint line `line` of a status buffer. `None` renders as plain text
/// (the "loading" row before the first snapshot lands).
pub(crate) fn painted<'a>(
    t: &Tokens,
    view: &'a StatusView,
    line: usize,
    text: ropey::RopeSlice<'_>,
    (cursor_line, active): (usize, bool),
    scrolled: bool,
    text_cells: usize,
) -> Option<Painted<'a>> {
    let row = view.row(line)?;
    let cursor = line == cursor_line && active;
    let selected = active
        && matches!(row, StatusRow::File(_))
        && row.entry() == view.row(cursor_line).and_then(StatusRow::entry);
    let quiet = Style::default().fg(t.muted);
    // rows nested under an expanded file carry the rail; the cursor's
    // `▌` takes that cell on its own row
    let sign = if cursor {
        Sign::Cursor
    } else if !matches!(row, StatusRow::File(_)) && row.entry().is_some() {
        Sign::Rail
    } else {
        Sign::Blank
    };
    let list = |text: Vec<Span<'static>>| Painted {
        gutter: gutter::list(t, sign),
        text,
        ..Default::default()
    };
    let mut painted = match row {
        StatusRow::Blank => list(Vec::new()),
        // No replacement spans: draw the operation line from the buffer.
        StatusRow::Head if view.tree.in_progress.is_some() => list(Vec::new()),
        StatusRow::Head => list(vec![
            Span::styled("Head: ", quiet),
            Span::styled(
                view.tree.head.clone().unwrap_or("(no branch)".into()),
                Style::default().fg(t.text).add_modifier(Modifier::BOLD),
            ),
        ]),
        StatusRow::Tracking => list(tracking_spans(t, view.tree.tracking.as_ref()?)),
        StatusRow::Clean => list(vec![Span::styled(
            "Nothing to commit, working tree clean",
            quiet,
        )]),
        StatusRow::Section(section) => {
            let here = section_of(view, cursor_line) == Some(section);
            section_heading(t, view, section, here, text_cells)
        }
        StatusRow::File(index) => {
            let text: std::borrow::Cow<'_, str> = text.into();
            list(file_row(t, view, index, &text, selected, text_cells)?)
        }
        StatusRow::Note(index) => {
            let binary = matches!(
                view.delta(view.entry(index)?),
                Some(strop_git::FileDelta::Binary)
            );
            list(vec![Span::styled(
                if binary {
                    "  binary file"
                } else {
                    "  no line changes"
                },
                quiet.add_modifier(Modifier::ITALIC),
            )])
        }
        StatusRow::HunkHeader { entry, hunk } => Painted::band(
            t,
            gutter::list(t, sign),
            diff_line::hunk_header(t, view.hunk(entry, hunk)?),
            text_cells,
        ),
        StatusRow::Line {
            entry,
            hunk,
            line: diff_idx,
        } => {
            let diff = view.diff_line(entry, hunk, diff_idx)?;
            // the emphasis range is in the text's bytes; the row leads
            // with its one-byte prefix
            let emphasis = view
                .emphasis(entry, hunk, diff_idx)
                .map(|(start, end)| (start + 1, end + 1));
            Painted {
                gutter: diff_line::hunk_gutter(
                    t,
                    sign,
                    view.rail(line, text_cells),
                    diff.origin,
                    [diff.old_lineno, diff.new_lineno],
                    scrolled,
                ),
                text: diff_line::prefixed(t, diff),
                line: Some((diff, emphasis)),
                ..Default::default()
            }
        }
    };
    if selected {
        painted.gutter_bg = Some(t.preview);
        painted.row_bg = Some(t.preview);
    } else if cursor && painted.line.is_none() {
        painted.row_bg = Some(t.cursorline);
    }
    Some(painted)
}
