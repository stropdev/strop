//! A workspace title and prompt(s), or one docked rule sharing the prompt.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::geometry::ListLayout;
use strop_engine::view::PickerView;
use strop_picker::{Field, Kind};

use super::count_note;
use crate::field::{project, FieldInk};
use crate::style::{AccentRole, Tokens};

pub(super) fn rule(frame: &mut Frame, area: Rect, t: &Tokens) {
    for x in area.x..area.right() {
        frame.buffer_mut()[(x, area.y)]
            .set_symbol("─")
            .set_fg(t.guide);
    }
}

/// Title left, count or notice right. Return the cells between them for
/// the dock's inline field. The field wins when only a few cells fit.
fn title(frame: &mut Frame, t: &Tokens, glue: &PickerView<'_>, area: Rect, docked: bool) -> Rect {
    let p = glue.picker;
    let title = glue.title;
    let note = count_note(p, glue.streaming);
    let note = strop_core::layout::printable_text(&note);
    let reserve = if docked { area.width.min(12) } else { 0 };
    let room = area.width.saturating_sub(reserve);
    let start = if docked { 1 } else { 0 };
    let mut left = area.x;
    if !docked && matches!(p.kind, Kind::Files | Kind::Buffers) && room > 12 {
        // V2-02 (#1190): unified scope bar (`files` / `open`, toggled via Tab).
        let files_active = p.kind == Kind::Files;
        let active_style = Style::default()
            .fg(t.text)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        let quiet_style = Style::default().fg(t.muted);
        let line = Line::from(vec![
            Span::raw(" "),
            Span::styled(
                "files",
                if files_active {
                    active_style
                } else {
                    quiet_style
                },
            ),
            Span::raw("  "),
            Span::styled(
                "open",
                if files_active {
                    quiet_style
                } else {
                    active_style
                },
            ),
            Span::raw(" "),
        ]);
        left = area
            .x
            .saturating_add(u16::try_from(line.width()).unwrap_or(room));
        frame.render_widget(
            Paragraph::new(line),
            Rect {
                x: area.x,
                width: room,
                ..area
            },
        );
    } else if room > 3 {
        let shown_title = if p.kind == Kind::Search && p.replacement_visible {
            "replace"
        } else {
            title
        };
        let title = clip_end(shown_title, usize::from(room.saturating_sub(3)));
        let line = Line::from(Span::styled(
            format!(" {title} "),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ));
        left = area
            .x
            .saturating_add(start)
            .saturating_add(u16::try_from(line.width()).unwrap_or(room));
        frame.render_widget(
            Paragraph::new(line),
            Rect {
                x: area.x.saturating_add(start),
                width: room.saturating_sub(start),
                ..area
            },
        );
    }
    let mut right = area.right();
    let room = right.saturating_sub(left).saturating_sub(reserve);
    if room > 3 && !note.is_empty() {
        let note = clip_end(&note, usize::from(room.saturating_sub(3)));
        let cells = u16::try_from(width(&note))
            .unwrap_or(room)
            .saturating_add(3);
        right = right.saturating_sub(cells);
        let ink = if p.error.is_some() {
            t.error
        } else if p.warning.is_some() {
            t.warning
        } else {
            t.muted
        };
        frame.render_widget(
            Paragraph::new(Span::styled(format!(" {note}  "), Style::default().fg(ink))),
            Rect {
                x: right,
                width: cells,
                ..area
            },
        );
    }
    Rect {
        x: left,
        width: right.saturating_sub(left),
        ..area
    }
}

fn well_hint(glue: &PickerView<'_>) -> Option<String> {
    let p = glue.picker;
    match p.kind {
        Kind::Files => {
            if p.input.text().is_empty() {
                Some("language:rs  path:src/  -path:test".to_owned())
            } else {
                let active_filters = glue
                    .query_highlights
                    .iter()
                    .filter(|span| span.role == strop_picker::query::Role::QualifierKey)
                    .count();
                if active_filters == 1 {
                    Some("1 active filter".to_owned())
                } else if active_filters > 1 {
                    Some(format!("{active_filters} active filters"))
                } else {
                    Some("^space filter".to_owned())
                }
            }
        }
        Kind::Buffers if p.input.text().is_empty() => Some("tab all files".to_owned()),
        _ => None,
    }
}

fn tint_well_caret(t: &Tokens, p: &strop_picker::Picker, line: &mut Line<'_>) {
    let Some(first) = line.spans.first_mut() else {
        return;
    };
    let caret_style = if p.input_normal() {
        Style::default().fg(t.muted).add_modifier(Modifier::BOLD)
    } else {
        t.here(AccentRole::Caret).add_modifier(Modifier::BOLD)
    };
    if p.kind != Kind::Search {
        first.style = caret_style;
        return;
    }
    let raw = first.content.clone();
    let Some(rest) = raw.strip_prefix('❯').or_else(|| raw.strip_prefix('▮')) else {
        first.style = caret_style;
        return;
    };
    let glyph = &raw[..raw.len().saturating_sub(rest.len())];
    first.content = glyph.to_owned().into();
    first.style = caret_style;
    if !rest.is_empty() {
        line.spans.insert(
            1,
            Span::styled(
                rest.to_owned(),
                Style::default()
                    .fg(t.secondary)
                    .add_modifier(Modifier::BOLD),
            ),
        );
    }
}

fn render_well_hint(
    frame: &mut Frame,
    t: &Tokens,
    glue: &PickerView<'_>,
    field_rect: Rect,
    used: usize,
) {
    let Some(hint) = well_hint(glue) else {
        return;
    };
    let hint_w = strop_engine::view::clip::width(&hint);
    if usize::from(field_rect.width) <= used.saturating_add(hint_w).saturating_add(4) {
        return;
    }
    let hint_cells = u16::try_from(hint_w).unwrap_or(0);
    let hint_x = field_rect
        .right()
        .saturating_sub(hint_cells.saturating_add(2));
    frame.render_widget(
        Paragraph::new(Span::styled(
            hint,
            Style::default().fg(t.muted).bg(t.raised),
        )),
        Rect::new(hint_x, field_rect.y, hint_cells, 1),
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "paints one tonal prompt row from resolved field flags"
)]
fn render_tonal_well(
    frame: &mut Frame,
    t: &Tokens,
    glue: &PickerView<'_>,
    mut line: Line<'_>,
    field_rect: Rect,
    inset: u16,
    focused: bool,
    with: bool,
    show_chips: bool,
) {
    if focused {
        tint_well_caret(t, glue.picker, &mut line);
    }
    if inset > 0 {
        line.spans.insert(0, Span::raw(" "));
    }
    let used = line.width();
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(t.raised)),
        field_rect,
    );
    if show_chips {
        if let Some(modes) = glue.search_modes {
            render_search_chips(frame, t, modes, field_rect, Some(t.raised));
        }
    } else if !with {
        render_well_hint(frame, t, glue, field_rect, used);
    }
}

fn render_rule(
    frame: &mut Frame,
    t: &Tokens,
    glue: &PickerView<'_>,
    area: Rect,
    marked: Option<(u16, u16)>,
) {
    let p = glue.picker;
    if let (true, Some((column, width)), Some(message)) =
        (glue.query_diagnosed, marked, p.error.as_ref())
    {
        frame.render_widget(
            Paragraph::new(super::diagnostic_line(t, column, width, message)),
            area,
        );
    } else if !glue.status_row.is_empty() {
        let status = strop_core::layout::printable_text(glue.status_row);
        frame.render_widget(
            Paragraph::new(status.into_owned()).style(Style::default().fg(t.muted)),
            area,
        );
    } else if !matches!(p.kind, Kind::Files | Kind::Buffers | Kind::Search)
        && p.input.text().is_empty()
        && !p.rows.is_empty()
        && !p.kind.schema().is_plain()
    {
        frame.render_widget(
            Paragraph::new(p.kind.schema().hint()).style(Style::default().fg(t.muted)),
            area,
        );
    } else {
        rule(frame, area, t);
    }
}

fn render_search_chips(
    frame: &mut Frame,
    t: &Tokens,
    modes: strop_picker::query::SearchModes,
    area: Rect,
    bg: Option<ratatui::style::Color>,
) {
    let base = bg.map_or_else(Style::default, |color| Style::default().bg(color));
    let chip = |label: &'static str, active: bool| {
        if active {
            Span::styled(
                label,
                Style::default()
                    .fg(t.text)
                    .bg(t.pair)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(label, base.fg(t.muted))
        }
    };
    let line = Line::from(vec![
        chip("Aa", modes.match_case),
        Span::styled("  ", base),
        chip(".*", modes.regex),
        Span::styled("  ", base),
        chip(r"\b", modes.whole_word),
    ]);
    let chips_w = 10u16;
    let chips_x = area.right().saturating_sub(chips_w.saturating_add(2));
    if chips_x > area.x {
        frame.render_widget(
            Paragraph::new(line).style(base),
            Rect::new(chips_x, area.y, chips_w, 1),
        );
    }
}

fn field_label(p: &strop_picker::Picker, glyph: &str, with: bool, focused: bool) -> String {
    let lead = if focused { glyph } else { " " };
    if with {
        format!("{lead} With ")
    } else if p.replacement_visible {
        format!("{lead} Find ")
    } else if p.kind == Kind::Search {
        format!("{lead} Find")
    } else {
        glyph.to_owned()
    }
}

fn append_review_deletion_hint(line: &mut Line<'_>, t: &Tokens, width: u16) {
    let room = usize::from(width).saturating_sub(line.width());
    let full = "  type replacement — Enter on empty reviews deletion";
    let short = "  Enter reviews deletion";
    if room >= short.len() {
        line.spans.push(Span::styled(
            if room >= full.len() { full } else { short },
            Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
        ));
    }
}

pub(super) fn render(
    frame: &mut Frame,
    t: &Tokens,
    glue: &PickerView<'_>,
    layout: ListLayout,
    placed: &mut Option<(u16, u16)>,
) {
    let p = glue.picker;
    let head = crate::from_cells(layout.head);
    if head.is_empty() {
        return;
    }
    let top = Rect { height: 1, ..head };
    let fields = if layout.docked {
        rule(frame, top, t);
        title(frame, t, glue, top, true)
    } else if head.height > 1 {
        title(frame, t, glue, top, false);
        Rect {
            y: head.y.saturating_add(1),
            height: head.height.saturating_sub(1),
            ..head
        }
    } else {
        head
    };
    let with_active = p.replacement_visible && p.field == Field::Replace;
    let both = p.replacement_visible && fields.height > 1;
    let glyph = if p.input_normal() { "▮" } else { "❯" };
    let inset = u16::from(fields.width > 1);
    let width = fields.width.saturating_sub(inset);
    let tonal_well = !layout.docked && matches!(p.kind, Kind::Files | Kind::Buffers | Kind::Search);
    let mut marked = None;
    for row in 0..fields.height {
        let with = if both { row == 1 } else { with_active };
        let focused = with == with_active;
        let label = field_label(p, glyph, with, focused);
        let input = if with { &p.replace_input } else { &p.input };
        let ink = FieldInk {
            literal: Style::default().fg(t.text),
            highlights: if with { &[] } else { glue.query_highlights },
        };
        let show_chips =
            !with && p.kind == Kind::Search && glue.search_modes.is_some() && fields.width >= 26;
        let field_width = if show_chips {
            width.saturating_sub(14)
        } else {
            width
        };
        let field = project(
            t,
            &label,
            input.text(),
            input.cursor(),
            focused,
            field_width,
            ink,
        );
        let x = fields.x.saturating_add(inset);
        let y = fields.y.saturating_add(row);
        if !with {
            marked = field
                .marked
                .map(|(column, len)| (column.saturating_add(inset), len));
        }
        let mut line = field.line;
        if with && glue.review_deletion {
            append_review_deletion_hint(&mut line, t, field_width);
        }
        let field_rect = Rect::new(fields.x, y, fields.width, 1);
        if tonal_well {
            render_tonal_well(
                frame, t, glue, line, field_rect, inset, focused, with, show_chips,
            );
        } else {
            if inset > 0 {
                line.spans.insert(0, Span::raw(" "));
            }
            if layout.docked {
                line.spans.push(Span::raw(" "));
            }
            frame.render_widget(Paragraph::new(line), field_rect);
            if show_chips {
                if let Some(modes) = glue.search_modes {
                    render_search_chips(frame, t, modes, field_rect, None);
                }
            }
        }
        if let Some(column) = field.cursor.filter(|column| *column < field_width) {
            crate::place_cursor(frame, placed, (x.saturating_add(column), y));
        }
    }
    if let Some(area) = layout.rule.map(crate::from_cells) {
        render_rule(frame, t, glue, area, marked);
    }
}
