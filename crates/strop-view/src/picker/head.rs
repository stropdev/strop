//! A workspace title and prompt(s), or one docked rule sharing the prompt.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_paint::clip::{clip_end, width};
use strop_paint::geometry::ListLayout;
use strop_paint::PickerView;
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
        let title = clip_end(title, usize::from(room.saturating_sub(3)));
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

fn render_tonal_well(
    frame: &mut Frame,
    t: &Tokens,
    p: &strop_picker::Picker,
    mut line: Line<'_>,
    field_rect: Rect,
    inset: u16,
) {
    if let Some(first) = line.spans.first_mut() {
        first.style = if p.input_normal() {
            Style::default().fg(t.muted).add_modifier(Modifier::BOLD)
        } else {
            t.here(AccentRole::Caret).add_modifier(Modifier::BOLD)
        };
    }
    if inset > 0 {
        line.spans.insert(0, Span::raw(" "));
    }
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(t.raised)),
        field_rect,
    );
    if p.input.text().is_empty() && !p.kind.schema().is_plain() {
        let raw_hint = p.kind.schema().hint();
        let hint = raw_hint.trim();
        let hint_w = strop_paint::clip::width(hint);
        let used = usize::from(inset).saturating_add(4);
        if usize::from(field_rect.width) > used.saturating_add(hint_w).saturating_add(4) {
            let hint_cells = u16::try_from(hint_w).unwrap_or(0);
            let hint_x = field_rect
                .right()
                .saturating_sub(hint_cells.saturating_add(2));
            frame.render_widget(
                Paragraph::new(Span::styled(
                    hint,
                    Style::default()
                        .fg(t.muted)
                        .bg(t.raised)
                        .add_modifier(Modifier::ITALIC),
                )),
                Rect::new(hint_x, field_rect.y, hint_cells, 1),
            );
        }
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
    } else if !matches!(p.kind, Kind::Files | Kind::Buffers)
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
    let replacing = p.replacement_visible;
    let with_active = replacing && p.field == Field::Replace;
    let both = replacing && fields.height > 1;
    let glyph = if p.input_normal() { "▮" } else { "❯" };
    let inset = u16::from(fields.width > 1);
    let width = fields.width.saturating_sub(inset);
    let tonal_well = !layout.docked && matches!(p.kind, Kind::Files | Kind::Buffers);
    let mut marked = None;
    for row in 0..fields.height {
        let with = if both { row == 1 } else { with_active };
        let active = with == with_active;
        let (label, input) = if with {
            (format!("{glyph} With "), &p.replace_input)
        } else if replacing {
            (format!("{glyph} Find "), &p.input)
        } else if p.kind == Kind::Search {
            (format!("{glyph} Find"), &p.input)
        } else {
            (glyph.to_owned(), &p.input)
        };
        let ink = FieldInk {
            literal: Style::default().fg(t.text),
            highlights: if with { &[] } else { glue.query_highlights },
        };
        let field = project(t, &label, input.text(), input.cursor(), active, width, ink);
        let x = fields.x.saturating_add(inset);
        let y = fields.y.saturating_add(row);
        if !with {
            marked = field
                .marked
                .map(|(column, len)| (column.saturating_add(inset), len));
        }
        let mut line = field.line;
        if with && glue.review_deletion {
            let room = usize::from(width).saturating_sub(line.width());
            let full = "  type the new text; Enter on an empty field reviews deletion";
            let short = "  Enter reviews deletion";
            if room >= short.len() {
                line.spans.push(Span::styled(
                    if room >= full.len() { full } else { short },
                    Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
                ));
            }
        }
        let field_rect = Rect::new(fields.x, y, fields.width, 1);
        if tonal_well {
            render_tonal_well(frame, t, p, line, field_rect, inset);
        } else {
            if inset > 0 {
                line.spans.insert(0, Span::raw(" "));
            }
            if layout.docked {
                line.spans.push(Span::raw(" "));
            }
            frame.render_widget(Paragraph::new(line), field_rect);
        }
        if let Some(column) = field.cursor.filter(|column| *column < width) {
            crate::place_cursor(frame, placed, (x.saturating_add(column), y));
        }
    }
    if let Some(area) = layout.rule.map(crate::from_cells) {
        render_rule(frame, t, glue, area, marked);
    }
}
