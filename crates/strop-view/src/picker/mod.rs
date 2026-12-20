//! The picker card (0003 §2, 0088 §2): find-file/symbols/grep own one
//! stable near-full-frame workspace over a dimmed backdrop — input top,
//! results left, the file preview right with width reclaimed from short
//! labels. Transient pickers keep the smaller centered floating card.
//! House style: the card primitive, `▌` selection marker, accent+bold
//! matched chars (paired inks for replacement), keycap hints in the
//! bottom border, an honest count top-right, a thumb-only results
//! scrollbar and one rule between the list and the preview.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui::Frame;

#[cfg(test)]
mod covered_tests;
mod hints;
mod preview;
mod rows;
#[cfg(test)]
mod value_tests;
mod window;
#[cfg(test)]
mod workspace_tests;

use rows::render_results;

use super::card::Card;
use super::field::FieldInk;
use super::style::Tokens;

#[derive(Clone, Copy)]
enum EditSide {
    Old,
    New,
}

impl EditSide {
    /// Each field and the corresponding edit in every row share one ink.
    fn ink(self, t: &Tokens) -> Style {
        let (fg, bg) = match self {
            Self::Old => (t.diff_del, t.diff_del_bg),
            Self::New => (t.diff_add, t.diff_add_bg),
        };
        Style::default()
            .fg(t.readable(fg, bg))
            .bg(bg)
            .add_modifier(Modifier::BOLD)
    }
}

/// Dim the backdrop: the editor stays readable under the card (0003 §2.1
/// live backdrop), with fg colors pulled toward the base.
pub(crate) fn dim_backdrop(t: &Tokens, frame: &mut Frame, area: Rect) {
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

/// The honest count (U6): `38 of 2,311` while filtered, the total when
/// not, `…` while a source still streams; a failed source headlines
/// instead (0014: rg's bad-flag stderr reads like an empty project
/// otherwise), and a warning takes the slot only when there is no error.
fn count_note(picker: &strop_picker::Picker, streaming: bool) -> String {
    if let Some(notice) = picker.error.as_ref().or(picker.warning.as_ref()) {
        return notice.clone();
    }
    let total = picker.items.len();
    let shown = picker.rows.len();
    let tail = if streaming { "…" } else { "" };
    if picker.kind == strop_picker::Kind::Search {
        let included = total.saturating_sub(picker.excluded_count());
        let files = rows::file_count(picker);
        return format!(
            "{} hit{} · {} file{}{tail}",
            grouped(included),
            if included == 1 { "" } else { "s" },
            grouped(files),
            if files == 1 { "" } else { "s" },
        );
    }
    if shown != total {
        format!("{} of {}{tail}", grouped(shown), grouped(total))
    } else {
        format!("{}{tail}", grouped(total))
    }
}

/// `   ^^^^ unknown kind: fnc — did you mean kind:fn?`: carets under the
/// diagnosed cells, the message after them.
fn diagnostic_line(t: &Tokens, column: u16, width: u16, message: &str) -> Line<'static> {
    let message = strop_core::layout::printable_text(message);
    Line::from(vec![
        Span::raw(" ".repeat(usize::from(column))),
        Span::styled(
            "^".repeat(usize::from(width.max(1))),
            Style::default().fg(t.error),
        ),
        Span::styled(format!(" {message}"), Style::default().fg(t.error)),
    ])
}

/// The rows a picker of `kind` clears over `area` before its card.
pub(super) fn cleared(area: Rect, kind: strop_picker::Kind) -> Option<Rect> {
    strop_paint::geometry::picker_cleared(super::to_cells(area), kind).map(super::from_cells)
}

pub(crate) fn render_picker(
    view: &strop_paint::View<'_>,
    t: &Tokens,
    frame: &mut Frame,
    placed: &mut Option<(u16, u16)>,
) {
    let Some(glue) = view.picker.as_ref() else {
        return;
    };
    let area = frame.area();
    let p = glue.picker;
    let kind = p.kind;
    dim_backdrop(t, frame, area);
    if let Some(above) = cleared(area, kind) {
        // The workspace card's margins are frame, not backdrop: a dimmed
        // pane border or long line beside the card border reads as a
        // broken double border (B10). Only the (dimmed) statusline stays.
        frame.render_widget(Clear, above);
        frame.render_widget(Block::default().style(Style::default().bg(t.base)), above);
    }
    let streaming = glue.streaming;
    let search_mode = kind == strop_picker::Kind::Search;
    let replace_mode = search_mode && p.replacement_visible;

    // Search, files and symbols own one stable near-full-frame workspace;
    // the smaller floating card remains for transient pickers.
    let card = super::from_cells(strop_paint::geometry::picker_card(
        super::to_cells(area),
        kind,
    ));
    let note = count_note(p, streaming);
    let note = strop_core::layout::printable_text(&note);
    let hints = hints::for_picker(glue, card.width);
    let title = kind.title().trim();
    Card::new(title)
        .note(Some(&note))
        .hints(&hints)
        .render(frame, card, t);
    // The engine's inner geometry — 1-cell border + 1-cell padding (0001
    // §4: floating panes breathe) — is the card primitive's too; paint
    // reads the engine's so it agrees with preparation to the cell.
    let inner = super::from_cells(strop_paint::geometry::picker_inner(super::to_cells(card)));

    // input row(s) + content split; replace mode adds a second field
    let input_h = strop_paint::geometry::picker_input_height(kind, p.replacement_visible);
    let tiny = inner.height < input_h.saturating_add(1);
    let schema = kind.schema();
    let query_roles = !schema.is_plain();
    let find_ink = FieldInk {
        literal: if replace_mode {
            EditSide::Old.ink(t)
        } else {
            Style::default().fg(t.text)
        },
        highlights: if query_roles && (!tiny || replace_mode) {
            glue.query_highlights
        } else {
            &[]
        },
    };
    let with_ink = || FieldInk {
        literal: EditSide::New.ink(t),
        highlights: &[],
    };
    // A tiny terminal spends its last row on the active editor, not results.
    // Do not rewrite the retained viewport while it cannot be displayed.
    if tiny {
        let with = replace_mode && p.field == strop_picker::Field::Replace;
        let projected = super::field::project(
            t,
            if with { "With" } else { "Find" },
            if with {
                p.replace_input.text()
            } else {
                p.input.text()
            },
            if with {
                p.replace_input.cursor()
            } else {
                p.input.cursor()
            },
            true,
            inner.width,
            if with { with_ink() } else { find_ink },
        );
        let cursor = projected.cursor;
        frame.render_widget(Paragraph::new(projected.line), inner);
        if let Some(column) = cursor.filter(|column| *column < inner.width && inner.height > 0) {
            crate::place_cursor(frame, placed, (inner.x.saturating_add(column), inner.y));
        }
        return;
    }
    let (field_area, content_area) = {
        let (fields, content) =
            strop_paint::geometry::picker_field_split(super::to_cells(inner), input_h);
        (super::from_cells(fields), super::from_cells(content))
    };
    let glyph = if p.input_normal() { "▮" } else { "❯" };
    // Every surface that takes filters (0109: its schema declares keys)
    // renders their highlighting; the summary line describes source
    // visibility policy, which only the streaming surfaces have.
    let summary_roles = matches!(kind, strop_picker::Kind::Files | strop_picker::Kind::Search);
    let search_active = !replace_mode || p.field == strop_picker::Field::Search;
    let search_label = if search_mode {
        format!("{glyph} Find")
    } else {
        glyph.to_string()
    };
    let search = super::field::project(
        t,
        &search_label,
        p.input.text(),
        p.input.cursor(),
        search_active,
        field_area.width,
        find_ink,
    );
    let mut field_caret = search.cursor.map(|column| (column, 0u16));
    let marked = search.marked;
    let mut fields = vec![search.line];
    if replace_mode {
        let replacement = super::field::project(
            t,
            &format!("{glyph} With"),
            p.replace_input.text(),
            p.replace_input.cursor(),
            !search_active,
            field_area.width,
            with_ink(),
        );
        if let Some(column) = replacement.cursor {
            field_caret = Some((column, 1));
        }
        fields.push(replacement.line);
    }
    frame.render_widget(Paragraph::new(fields), field_area);
    // The status row (rule 4): only when the search differs from the
    // default — a toggle, an explicit qualifier, or a root other than the
    // working directory. The engine words it; an empty row is no row.
    let status_y = field_area.y.saturating_add(input_h).saturating_sub(1);
    let status_area = Rect {
        y: status_y,
        height: 1,
        ..field_area
    };
    let diagnosed = glue.query_diagnosed;
    if status_y >= content_area.y {
        // no room under the field
    } else if let (true, Some((column, width)), Some(message)) =
        (query_roles && diagnosed, marked, p.error.as_ref())
    {
        // A located error (0109 decision 3): carets under the token and
        // the one-line message after them; the list above stays as it was.
        frame.render_widget(
            Paragraph::new(diagnostic_line(t, column, width, message)),
            status_area,
        );
    } else if summary_roles && !glue.status_row.is_empty() {
        let status = strop_core::layout::printable_text(glue.status_row);
        frame.render_widget(
            Paragraph::new(status.into_owned()).style(Style::default().fg(t.muted)),
            status_area,
        );
    } else if query_roles && p.input.text().is_empty() && !p.rows.is_empty() {
        // The filters this list takes, from its schema (0109 decision 7).
        frame.render_widget(
            Paragraph::new(schema.hint()).style(Style::default().fg(t.muted)),
            status_area,
        );
    }

    // 0050 §8: preparation commits one content-aware split for the list,
    // reveal clamp, preview admission and this paint. Narrow and tiny
    // fallbacks are already expressed by that snapshot.
    let prepared = glue.prepared;
    debug_assert!(prepared.is_some(), "open picker has prepared geometry");
    let Some(prepared) = prepared else { return };
    let (results, preview_area) = match (prepared.results, prepared.preview) {
        (Some(results), preview) => (super::from_cells(results), preview.map(super::from_cells)),
        (None, _) => (content_area, None),
    };

    let selected_theme = if kind == strop_picker::Kind::Theme {
        p.rows.get(p.selected).and_then(|row| {
            p.items.get(row.item).and_then(|item| match &item.payload {
                strop_picker::Payload::ThemeChoice(id) => Some(*id),
                strop_picker::Payload::File(_)
                | strop_picker::Payload::Buffer(_)
                | strop_picker::Payload::Grep { .. }
                | strop_picker::Payload::Symbol { .. }
                | strop_picker::Payload::Remote { .. }
                | strop_picker::Payload::WorkspaceRoot(_)
                | strop_picker::Payload::RemoteDirectory(_)
                | strop_picker::Payload::RemoteConnect
                | strop_picker::Payload::Action(_)
                | strop_picker::Payload::Jump { .. }
                | strop_picker::Payload::IndentChoice(_)
                | strop_picker::Payload::ProjectStatus(_)
                | strop_picker::Payload::Branch(_) => None,
            })
        })
    } else {
        None
    };
    // The selected identity gets a bounded three-line detail: canonical name,
    // then the complete description wrapped at the normal compact width. Tiny
    // cards keep the input and scrolling list instead of sacrificing them.
    let (results, theme_detail) = match selected_theme {
        Some(id) if strop_paint::geometry::has_theme_detail(results.width, results.height) => {
            let results = Rect {
                height: results
                    .height
                    .saturating_sub(strop_paint::geometry::THEME_DETAIL_ROWS),
                ..results
            };
            let detail = Rect {
                y: results.y.saturating_add(results.height),
                height: strop_paint::geometry::THEME_DETAIL_ROWS,
                width: results.width.saturating_sub(1),
                ..results
            };
            (results, Some((detail, id)))
        }
        _ => (results, None),
    };

    if kind == strop_picker::Kind::RemoteAddress {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from("host or user@host[:port]"),
                Line::from("ssh://host/absolute/path  —  file or directory"),
                Line::from("New hosts open /; no mount or recursive workspace scan."),
            ])
            .style(Style::default().fg(t.muted)),
            results,
        );
    } else {
        // the scrollbar column is reserved BEFORE text budgets (0050 §8)
        let text_area = Rect {
            width: results.width.saturating_sub(1),
            ..results
        };
        render_results(
            frame,
            t,
            text_area,
            p,
            glue.replacer.as_ref(),
            glue.cwd,
            &|path| glue.tab_widths.of(path),
        );
    }
    // thumb-only results scrollbar (rule 4): nothing when the list fits
    let row_count = p.rows.len();
    let track_h = usize::from(results.height);
    if !results.is_empty() && row_count > track_h {
        let track_x = results.x.saturating_add(results.width).saturating_sub(1);
        let thumb = p
            .selected
            .saturating_mul(track_h.saturating_sub(1))
            .checked_div(row_count.saturating_sub(1))
            .unwrap_or(0);
        let thumb = u16::try_from(thumb).unwrap_or(u16::MAX);
        let cell = &mut frame.buffer_mut()[(track_x, results.y.saturating_add(thumb))];
        cell.set_symbol("▮");
        cell.set_fg(t.muted);
    }
    if let Some((area, id)) = theme_detail {
        let applied = id == glue.applied_theme;
        let mut heading = vec![Span::styled(
            id.name(),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )];
        if applied {
            heading.push(Span::styled(" ● applied", Style::default().fg(t.accent)));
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
    if let Some(preview_area) = preview_area {
        preview::render_preview(glue.preview.as_ref(), t, frame, preview_area);
    }
    // Manual suggestions own focus without resizing the underlying card.
    if let Some(list) = &glue.suggestions {
        let below = field_area.y.saturating_add(input_h);
        let available = frame.area().bottom().saturating_sub(below);
        let show = u16::try_from(list.items.len().min(6))
            .unwrap_or(6)
            .min(available.saturating_sub(2));
        let area = Rect {
            x: field_area.x,
            y: below,
            width: field_area.width.min(40),
            height: show.saturating_add(2).min(available),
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
    if let Some((column, row)) = field_caret {
        if column < field_area.width && row < field_area.height {
            crate::place_cursor(
                frame,
                placed,
                (
                    field_area.x.saturating_add(column),
                    field_area.y.saturating_add(row),
                ),
            );
        }
    }
}
