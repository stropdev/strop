//! Workspace lists own the frame above the key row; lists without a
//! source preview dock above it. All windows come from preparation.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui::Frame;
use strop_picker::Kind;

#[cfg(test)]
mod covered_tests;
mod head;
mod preview;
mod rows;
#[cfg(test)]
mod value_tests;
mod window;
#[cfg(test)]
mod workspace_tests;

use rows::render_results;

use super::card::Card;
use super::style::Tokens;

/// Keep the pane readable above a dock.
fn dim_backdrop(t: &Tokens, frame: &mut Frame, area: Rect) {
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let cell = &mut frame.buffer_mut()[(x, y)];
            cell.set_fg(t.dim(cell.fg));
            if cell.bg != t.base {
                cell.set_bg(t.dim(cell.bg));
            }
        }
    }
}

/// `2,311` — thousands grouped so a total reads at a glance.
pub(super) fn grouped(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(
        digits
            .len()
            .saturating_add(digits.len().checked_div(3).unwrap_or(0)),
    );
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && digits.len().saturating_sub(index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn search_count_note(picker: &strop_picker::Picker, tail: &str) -> String {
    let total = picker.items.len();
    let excluded = picker.excluded_count();
    let included = total.saturating_sub(excluded);
    let files = picker.included_file_count();
    let file_noun = if files == 1 { "file" } else { "files" };
    if picker.inputs.replacement_visible && excluded > 0 {
        let hit_noun = if total == 1 { "hit" } else { "hits" };
        format!(
            "{} of {} {hit_noun} · {} {file_noun} · {} skipped{tail}",
            grouped(included),
            grouped(total),
            grouped(files),
            grouped(excluded),
        )
    } else {
        let hit_noun = if included == 1 { "hit" } else { "hits" };
        format!(
            "{} {hit_noun} · {} {file_noun}{tail}",
            grouped(included),
            grouped(files),
        )
    }
}

fn place_count_note(picker: &strop_picker::Picker, tail: &str) -> String {
    let total = picker.items.len();
    let shown = picker.rows.len();
    if !picker.inputs.search.text().is_empty() {
        return format!("{} of {}{tail}", grouped(shown), grouped(total));
    }
    if picker.kind == Kind::Buffers {
        let modified = picker
            .items
            .iter()
            .filter(|item| picker.open_row(item).is_some_and(|row| row.dirty))
            .count();
        return if modified > 0 {
            format!(
                "{} open · {} modified{tail}",
                grouped(total),
                grouped(modified)
            )
        } else {
            format!("{} open{tail}", grouped(total))
        };
    }
    let open_count = picker
        .items
        .iter()
        .filter(|item| picker.open_row(item).is_some())
        .count();
    let files_total = total.saturating_sub(picker.extra_open());
    let noun = if files_total == 1 { "file" } else { "files" };
    if open_count > 0 {
        format!(
            "{} {noun} · {} open{tail}",
            grouped(files_total),
            grouped(open_count),
        )
    } else {
        format!("{} {noun}{tail}", grouped(files_total))
    }
}

fn search_hit_index(picker: &strop_picker::Picker) -> Option<(usize, usize)> {
    (picker.kind == Kind::Search && !picker.rows.is_empty())
        .then(|| (picker.selected.saturating_add(1), picker.rows.len()))
}

/// The honest count (U6): `38 of 2,311` while filtered, the total when
/// not, `…` while a source still streams; a failed source headlines
/// instead (0014: rg's bad-flag stderr reads like an empty project
/// otherwise), and a warning takes the slot only when there is no error.
fn count_note(picker: &strop_picker::Picker, streaming: bool) -> String {
    if let Some(notice) = picker.error.as_ref().or(picker.warning.as_ref()) {
        return notice.clone();
    }
    let tail = if streaming { "…" } else { "" };
    match picker.kind {
        Kind::Search => search_count_note(picker, tail),
        Kind::Files | Kind::Buffers => place_count_note(picker, tail),
        Kind::RemoteHosts => format!("{}{tail}", grouped(picker.rows.len())),
        _ => {
            let (shown, total) = (picker.rows.len(), picker.items.len());
            if shown != total {
                format!("{} of {}{tail}", grouped(shown), grouped(total))
            } else {
                format!("{}{tail}", grouped(total))
            }
        }
    }
}

fn buffers_miss(frame: &mut Frame, area: Rect, t: &Tokens, query: &str) {
    let mut lines = vec![Line::from(Span::styled(
        "  no open buffer matches",
        Style::default().fg(t.secondary),
    ))];
    if area.height >= 3 {
        lines.push(Line::default());
    }
    let fixed = "  enter  look for  in all files".len();
    let query =
        strop_engine::view::clip::clip_end(query, usize::from(area.width).saturating_sub(fixed));
    let hint = if query.is_empty() {
        "  search all files".to_owned()
    } else {
        format!("  look for {query} in all files")
    };
    lines.push(Line::from(vec![
        Span::raw("  "),
        Span::styled(
            "enter",
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
        Span::styled(hint, Style::default().fg(t.secondary)),
    ]));
    frame.render_widget(Paragraph::new(lines), area);
}

/// `   ^^^^ unknown kind: fnc — did you mean kind:fn?`: carets under the
/// diagnosed cells, the message after them.
fn diagnostic_line(t: &Tokens, column: u16, width: u16, message: &str) -> Line<'static> {
    let message = strop_core::layout::printable_text(message);
    Line::from(vec![
        Span::raw(" ".repeat(usize::from(column))),
        Span::styled(
            "^".repeat(usize::from(width.max(1))),
            Style::default().fg(t.diag.error),
        ),
        Span::styled(format!(" {message}"), Style::default().fg(t.diag.error)),
    ])
}

pub(crate) fn render_picker(
    view: &strop_engine::view::View<'_>,
    t: &Tokens,
    frame: &mut Frame,
    placed: &mut Option<(u16, u16)>,
) {
    let Some(glue) = view.picker.as_ref() else {
        return;
    };
    debug_assert!(glue.prepared.is_some(), "open picker has prepared geometry");
    let Some(prepared) = glue.prepared else {
        return;
    };
    let layout = prepared.layout;
    let area = frame.area();
    let p = glue.picker;
    let kind = p.kind;
    let covered = layout.cleared(super::to_cells(area)).map(super::from_cells);
    let results = super::from_cells(layout.list);
    let top = super::from_cells(layout.head);
    let surface = covered.unwrap_or_else(|| {
        dim_backdrop(
            t,
            frame,
            Rect {
                height: top.y.saturating_sub(area.y),
                ..area
            },
        );
        Rect {
            height: area.bottom().saturating_sub(1).saturating_sub(top.y),
            ..top
        }
    });
    frame.render_widget(Clear, surface);
    frame.render_widget(
        Block::default().style(Style::default().bg(t.surface)),
        surface,
    );
    head::render(frame, t, glue, layout, placed);
    if results.is_empty() {
        return;
    }
    render_body(frame, t, glue, results);
    render_thumb(frame, t, p, results);
    if let (Some(detail), Some(strop_picker::Payload::ThemeChoice(id))) =
        (prepared.theme_detail, p.current().map(|item| &item.payload))
    {
        render_theme_detail(frame, t, super::from_cells(detail), *id, glue.applied_theme);
    }
    if let Some(preview) = glue.preview.as_ref() {
        let open = p
            .current()
            .and_then(|item| p.open_row(item).map(|row| (item.text.as_str(), row)));
        preview::render_preview(preview, open, search_hit_index(p), t, frame, layout);
    } else if kind == Kind::RemoteHosts {
        render_hosts_note(frame, t, layout);
    }
    if let Some(notice) = &view.echo {
        super::echo::render_picker(notice, t, frame, area);
    }
    // Suggestions open upwards from a short dock; neither orientation
    // may overwrite the input or the key row.
    if let Some(list) = &glue.suggestions {
        let room = Room {
            above: top.y.saturating_sub(area.y),
            top,
            below: results.y,
            under: surface.bottom().saturating_sub(results.y),
        };
        render_suggestions(frame, t, list, room);
    }
}

/// The list itself, or what stands in for it.
fn render_body(
    frame: &mut Frame,
    t: &Tokens,
    glue: &strop_engine::view::PickerView<'_>,
    results: Rect,
) {
    let p = glue.picker;
    let quiet = Style::default().fg(t.muted);
    if p.kind == Kind::RemoteAddress {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from("host or user@host[:port]"),
                Line::from("ssh://host/absolute/path  —  file or directory"),
                Line::from("New hosts open /; no mount or recursive workspace scan."),
            ])
            .style(quiet),
            results,
        );
    } else if glue.search_all_files {
        buffers_miss(frame, results, t, p.inputs.search.text());
    } else if glue.streaming && p.rows.is_empty() && !p.inputs.search.text().is_empty() {
        frame.render_widget(Paragraph::new(" preparing results…").style(quiet), results);
    } else {
        // the scrollbar column is reserved BEFORE text budgets (0050 §8)
        let text_area = Rect {
            width: if p.rows.is_empty() || results.width == 1 {
                results.width
            } else {
                results.width.saturating_sub(1)
            },
            ..results
        };
        render_results(
            frame,
            t,
            text_area,
            p,
            glue.replacer.as_ref(),
            glue.git_marks,
            glue.cwd,
            &|path| glue.tab_widths.of(path),
        );
    }
}

/// Thumb-only results scrollbar (rule 4): nothing when the list fits.
fn render_thumb(frame: &mut Frame, t: &Tokens, p: &strop_picker::Picker, results: Rect) {
    let track_h = usize::from(results.height);
    if results.width <= 1
        || strop_engine::view::results::display_height(p, track_h.saturating_add(1)) <= track_h
    {
        return;
    }
    let track_x = results.x.saturating_add(results.width).saturating_sub(1);
    let thumb = p
        .selected
        .saturating_mul(track_h.saturating_sub(1))
        .checked_div(p.rows.len().saturating_sub(1))
        .unwrap_or(0);
    let thumb = u16::try_from(thumb).unwrap_or(u16::MAX);
    let cell = &mut frame.buffer_mut()[(track_x, results.y.saturating_add(thumb))];
    cell.set_symbol("▐").set_fg(t.scrollbar_thumb());
}

/// The theme chooser's name and description of the theme under the cursor.
fn render_theme_detail(
    frame: &mut Frame,
    t: &Tokens,
    area: Rect,
    id: strop_core::theme::ThemeId,
    applied: strop_core::theme::ThemeId,
) {
    let mut heading = vec![Span::styled(
        id.name(),
        Style::default().fg(t.text).add_modifier(Modifier::BOLD),
    )];
    if id == applied {
        heading.push(Span::styled(" ● applied", Style::default().fg(t.text)));
    }
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(heading),
            Line::from(Span::styled(
                id.description(),
                Style::default().fg(t.secondary),
            )),
        ])
        .style(Style::default().bg(t.surface))
        .wrap(Wrap { trim: true }),
        area,
    );
}

/// Where the remote hosts list has no preview, what connecting does.
fn render_hosts_note(
    frame: &mut Frame,
    t: &Tokens,
    layout: strop_engine::view::geometry::ListLayout,
) {
    if let Some(rule) = layout.preview_rule {
        head::rule(frame, super::from_cells(rule), t);
    }
    let Some((preview, _)) = layout.preview else {
        return;
    };
    let area = super::from_cells(preview);
    let inset = Rect {
        x: area.x.saturating_add(2).min(area.right()),
        width: area.width.saturating_sub(2),
        ..area
    };
    if !inset.is_empty() {
        frame.render_widget(
            Paragraph::new(
                "Uses your SSH config and keys. A new host asks before its key is trusted.",
            )
            .style(Style::default().fg(t.muted).bg(t.surface))
            .wrap(Wrap { trim: true }),
            inset,
        );
    }
}

/// The space the suggestion card may open into.
#[derive(Clone, Copy)]
struct Room {
    /// The picker's head, which the card sits against.
    top: Rect,
    /// The first row under the head, and the rows from there down.
    below: u16,
    under: u16,
    /// The rows over the head.
    above: u16,
}

fn render_suggestions(
    frame: &mut Frame,
    t: &Tokens,
    list: &strop_engine::view::SuggestionsView<'_>,
    room: Room,
) {
    let upwards = room.above > room.under;
    let show = u16::try_from(list.items.len().min(6))
        .unwrap_or(6)
        .min(room.under.max(room.above).saturating_sub(2));
    if show == 0 {
        return;
    }
    let height = show.saturating_add(2);
    let area = Rect {
        x: room.top.x,
        y: if upwards {
            room.top.y.saturating_sub(height)
        } else {
            room.below
        },
        width: room.top.width.min(40),
        height,
    };
    let mut lines: Vec<Line> = Vec::with_capacity(usize::from(show));
    let first = list
        .selected
        .saturating_sub(usize::from(show.saturating_sub(1)));
    for (i, suggestion) in list
        .items
        .iter()
        .enumerate()
        .skip(first)
        .take(usize::from(show))
    {
        let active = i == list.selected;
        let style = if active {
            Style::default().fg(t.text)
        } else {
            Style::default().fg(t.secondary)
        };
        let line = Line::from(vec![
            super::card::row_marker(active, t),
            Span::styled(suggestion.insert.clone(), style),
            Span::styled(
                format!("  {}", suggestion.detail),
                Style::default().fg(t.muted),
            ),
        ]);
        lines.push(super::card::band(
            line,
            area.width.saturating_sub(2),
            active,
            t,
        ));
    }
    let inner = Card::new("suggest").render(frame, area, t);
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            x: inner.x.saturating_sub(1),
            width: inner.width.saturating_add(2),
            ..inner
        },
    );
}
