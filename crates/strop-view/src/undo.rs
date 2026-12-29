//! The undo-tree browser (`Space u`, #1049, #1067): A2 list-with-preview
//! above the bottom key row. Pure paint over `strop_engine::view::UndoView`.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use ratatui::Frame;
use strop_core::history::{age, Distance, RevisionRow};
use strop_core::layout::printable_text;
use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::geometry::Side;
use strop_engine::view::{EchoView, UndoDiffKind, UndoDiffLine, UndoDiffPreview, UndoView};

use crate::card::row_marker;
use crate::file_name::{self, Label};
use crate::style::Tokens;

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineFormat {
    Full,
    Short,
    Hidden,
}

#[derive(Clone, Copy)]
struct Columns {
    graph: usize,
    id: usize,
    dist: usize,
    dist_gap: usize,
    show_age: bool,
    line_fmt: LineFormat,
    line_digits: usize,
    right_margin: usize,
}

impl Columns {
    fn measure(rows: &[RevisionRow], now: u64, area_width: usize) -> Self {
        let has_side = rows.iter().any(|r| r.distance == Distance::Side);
        let graph = if has_side { 3 } else { 1 };
        let id = rows
            .iter()
            .map(|r| decimal_digits(r.index).saturating_add(1))
            .max()
            .unwrap_or(2)
            .max(2);
        let dist_only = rows
            .iter()
            .map(|r| width(&r.distance.label()))
            .max()
            .unwrap_or(4);
        let any_at = rows.iter().any(|r| r.at.is_some());
        let dist_age = rows
            .iter()
            .map(|r| distance_age_width(r, now))
            .max()
            .unwrap_or(dist_only);
        let line_digits = rows
            .iter()
            .map(|r| decimal_digits(r.line))
            .max()
            .unwrap_or(1);
        let right_margin = if area_width >= 60 { 2 } else { 1 };
        let dist_gap = if area_width >= 80 && !any_at { 3 } else { 2 };
        let prefix = 2usize
            .saturating_add(graph)
            .saturating_add(2)
            .saturating_add(id)
            .saturating_add(2);
        let line_full = 5usize.saturating_add(line_digits);
        let line_short = 1usize.saturating_add(line_digits);

        let with_age_need = prefix
            .saturating_add(dist_age)
            .saturating_add(dist_gap)
            .saturating_add(12)
            .saturating_add(2)
            .saturating_add(line_full)
            .saturating_add(right_margin);
        let full_need = prefix
            .saturating_add(dist_only)
            .saturating_add(dist_gap)
            .saturating_add(12)
            .saturating_add(2)
            .saturating_add(line_full)
            .saturating_add(right_margin);
        let short_need = prefix
            .saturating_add(dist_only)
            .saturating_add(2)
            .saturating_add(8)
            .saturating_add(1)
            .saturating_add(line_short)
            .saturating_add(right_margin);

        let (show_age, dist, line_fmt) = if any_at && with_age_need <= area_width {
            (true, dist_age, LineFormat::Full)
        } else if full_need <= area_width {
            (false, dist_only, LineFormat::Full)
        } else if short_need <= area_width {
            (false, dist_only, LineFormat::Short)
        } else {
            (false, dist_only, LineFormat::Hidden)
        };
        Self {
            graph,
            id,
            dist,
            dist_gap: if line_fmt == LineFormat::Full {
                dist_gap
            } else {
                2
            },
            show_age,
            line_fmt,
            line_digits,
            right_margin,
        }
    }

    fn line_label(self, line: usize) -> Option<String> {
        match self.line_fmt {
            LineFormat::Full => Some(format!("line {:>w$}", line, w = self.line_digits)),
            LineFormat::Short => Some(format!(":{:>w$}", line, w = self.line_digits)),
            LineFormat::Hidden => None,
        }
    }
}

fn decimal_digits(n: usize) -> usize {
    usize::try_from(n.max(1).ilog10())
        .unwrap_or(0)
        .saturating_add(1)
}

fn distance_age_width(row: &RevisionRow, now: u64) -> usize {
    let base = width(&row.distance.label());
    match row.at {
        Some(at) => base.saturating_add(3).saturating_add(width(&age(now, at))),
        None => base,
    }
}

pub(crate) fn render(
    undo: Option<&UndoView>,
    echo: Option<&EchoView<'_>>,
    now: i64,
    t: &Tokens,
    frame: &mut Frame,
) {
    let Some(undo) = undo else {
        return;
    };
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let surface = undo
        .layout
        .cleared(crate::to_cells(area))
        .map(crate::from_cells)
        .unwrap_or(area);
    frame.render_widget(Clear, surface);
    frame.render_widget(Block::default().style(Style::default().bg(t.base)), surface);

    let now_u64 = u64::try_from(now).unwrap_or(0);
    render_head(frame, t, undo, crate::from_cells(undo.layout.head));
    if let Some(rule) = undo.layout.rule.map(crate::from_cells) {
        draw_rule(frame, rule, t);
    }
    render_list(frame, t, undo, now_u64, crate::from_cells(undo.layout.list));
    if let Some(preview) = undo.preview.as_ref() {
        render_preview(frame, t, undo, preview);
    }
    if let Some(notice) = echo {
        crate::echo::render_picker(notice, t, frame, area);
    }
}

fn draw_rule(frame: &mut Frame, area: Rect, t: &Tokens) {
    for x in area.x..area.right() {
        frame.buffer_mut()[(x, area.y)]
            .set_symbol("─")
            .set_fg(t.guide)
            .set_bg(t.base);
    }
}

fn render_head(frame: &mut Frame, t: &Tokens, undo: &UndoView, area: Rect) {
    if area.is_empty() {
        return;
    }
    let total_w = usize::from(area.width);
    let margin = if total_w >= 60 { 2 } else { 1 };
    let count = undo.rows.len();
    let count_text = if count == 1 {
        "1 change".to_owned()
    } else {
        format!("{count} changes")
    };
    let count_w = width(&count_text);
    let show_count = total_w >= count_w.saturating_add(margin).saturating_add(16);
    let right_reserved = if show_count {
        count_w.saturating_add(margin).saturating_add(2)
    } else {
        0
    };
    let title = "undo history";
    let mut spans = vec![
        Span::raw(" "),
        Span::styled(
            clip_end(title, total_w.saturating_sub(1)).into_owned(),
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
    ];
    let left_used = 1usize.saturating_add(width(title));
    let path_room = total_w
        .saturating_sub(left_used)
        .saturating_sub(2)
        .saturating_sub(right_reserved);
    if path_room >= 4 {
        let label = Label {
            authority: undo.origin_authority.as_deref().map(Into::into),
            path: printable_text(&undo.origin_label),
        };
        let clipped = label.clipped(path_room);
        spans.push(Span::raw("  "));
        if let Some(auth) = &clipped.authority {
            spans.push(Span::styled(
                format!("{auth} "),
                Style::default().fg(t.muted),
            ));
        }
        let (dir, name) = file_name::split(&clipped.path);
        if !dir.is_empty() {
            spans.push(Span::styled(dir.to_owned(), Style::default().fg(t.muted)));
        }
        spans.push(Span::styled(name.to_owned(), Style::default().fg(t.text)));
    }
    if show_count {
        let used: usize = spans.iter().map(Span::width).sum();
        let target = total_w.saturating_sub(count_w.saturating_add(margin));
        if target > used {
            spans.push(Span::raw(" ".repeat(target.saturating_sub(used))));
            spans.push(Span::styled(count_text, Style::default().fg(t.muted)));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(t.base)),
        area,
    );
}

fn render_list(frame: &mut Frame, t: &Tokens, undo: &UndoView, now: u64, area: Rect) {
    if area.is_empty() {
        return;
    }
    let track_h = usize::from(area.height);
    let scrollbar = area.width > 1 && undo.rows.len() > track_h;
    let row_w = if scrollbar {
        area.width.saturating_sub(1)
    } else {
        area.width
    };
    let cols = Columns::measure(&undo.rows, now, usize::from(row_w));
    let mut lines = Vec::with_capacity(track_h);
    for (offset, row) in undo
        .rows
        .iter()
        .enumerate()
        .skip(undo.scroll_top)
        .take(track_h)
    {
        let selected = offset == undo.selected;
        let trunk_live = row.distance == Distance::Side && has_trunk_around(&undo.rows, offset);
        lines.push(build_row(t, row, now, cols, row_w, selected, trunk_live));
    }
    frame.render_widget(
        Paragraph::new(lines),
        Rect {
            width: row_w,
            ..area
        },
    );
    if scrollbar {
        let track_x = area.right().saturating_sub(1);
        let thumb = undo
            .selected
            .saturating_mul(track_h.saturating_sub(1))
            .checked_div(undo.rows.len().saturating_sub(1))
            .unwrap_or(0);
        let thumb = u16::try_from(thumb).unwrap_or(u16::MAX);
        frame.buffer_mut()[(track_x, area.y.saturating_add(thumb))]
            .set_symbol("▐")
            .set_fg(t.scrollbar_thumb())
            .set_bg(t.base);
    }
}

fn has_trunk_around(rows: &[RevisionRow], index: usize) -> bool {
    let above = rows
        .get(..index)
        .is_some_and(|slice| slice.iter().any(|r| r.distance != Distance::Side));
    let below = rows
        .get(index.saturating_add(1)..)
        .is_some_and(|slice| slice.iter().any(|r| r.distance != Distance::Side));
    above && below
}

fn build_row(
    t: &Tokens,
    row: &RevisionRow,
    now: u64,
    cols: Columns,
    row_width: u16,
    selected: bool,
    trunk_live: bool,
) -> Line<'static> {
    let bg = if selected { t.raised } else { t.base };
    let total_w = usize::from(row_width);
    let mut spans = Vec::with_capacity(12);
    push_row_prefix(&mut spans, t, row, now, cols, bg, selected, trunk_live);

    let right_label = cols.line_label(row.line);
    let right_reserved = right_label.as_deref().map_or(0, |l| {
        width(l).saturating_add(cols.right_margin).saturating_add(2)
    });
    let used_so_far: usize = spans.iter().map(Span::width).sum();
    let summary_room = total_w
        .saturating_sub(used_so_far)
        .saturating_sub(right_reserved);
    push_summary(&mut spans, t, &row.summary, summary_room, bg);

    if let Some(label) = right_label {
        let used: usize = spans.iter().map(Span::width).sum();
        let target = total_w.saturating_sub(width(&label).saturating_add(cols.right_margin));
        if target > used {
            spans.push(Span::styled(
                " ".repeat(target.saturating_sub(used)),
                Style::default().bg(bg),
            ));
            spans.push(Span::styled(
                label,
                Style::default().fg(t.readable(t.muted, bg)).bg(bg),
            ));
        }
    }
    let final_used: usize = spans.iter().map(Span::width).sum();
    if total_w > final_used {
        spans.push(Span::styled(
            " ".repeat(total_w.saturating_sub(final_used)),
            Style::default().bg(bg),
        ));
    }
    Line::from(spans).style(Style::default().bg(bg))
}

#[expect(
    clippy::too_many_arguments,
    reason = "formats the fixed left columns of one undo row from its measured slots"
)]
fn push_row_prefix(
    spans: &mut Vec<Span<'static>>,
    t: &Tokens,
    row: &RevisionRow,
    now: u64,
    cols: Columns,
    bg: Color,
    selected: bool,
    trunk_live: bool,
) {
    spans.push(row_marker(selected, t));
    spans.push(Span::styled(" ", Style::default().bg(bg)));

    let graph_text = if row.distance == Distance::Side {
        if trunk_live {
            "│ ○"
        } else {
            "  ○"
        }
    } else if row.is_current {
        "◆"
    } else {
        "○"
    };
    let emphasis_style = if row.is_current {
        Style::default()
            .fg(t.readable(t.text, bg))
            .bg(bg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(t.readable(t.secondary, bg)).bg(bg)
    };
    spans.push(Span::styled(graph_text, emphasis_style));
    let graph_pad = cols
        .graph
        .saturating_sub(width(graph_text))
        .saturating_add(2);
    spans.push(Span::styled(" ".repeat(graph_pad), Style::default().bg(bg)));

    let id_text = format!("#{}", row.index);
    let id_pad = cols.id.saturating_sub(width(&id_text)).saturating_add(2);
    spans.push(Span::styled(
        id_text,
        Style::default().fg(t.readable(t.muted, bg)).bg(bg),
    ));
    spans.push(Span::styled(" ".repeat(id_pad), Style::default().bg(bg)));

    let dist_label = row.distance.label();
    let mut dist_used = width(&dist_label);
    spans.push(Span::styled(dist_label, emphasis_style));
    if cols.show_age {
        if let Some(at) = row.at {
            let suffix = format!(" · {}", age(now, at));
            dist_used = dist_used.saturating_add(width(&suffix));
            spans.push(Span::styled(
                suffix,
                Style::default().fg(t.readable(t.muted, bg)).bg(bg),
            ));
        }
    }
    let dist_pad = cols
        .dist
        .saturating_sub(dist_used)
        .saturating_add(cols.dist_gap);
    spans.push(Span::styled(" ".repeat(dist_pad), Style::default().bg(bg)));
}

fn push_summary(spans: &mut Vec<Span<'static>>, t: &Tokens, summary: &str, room: usize, bg: Color) {
    if room == 0 {
        return;
    }
    let clean = printable_text(summary);
    if let Some((sign, rest, ink)) = clean
        .strip_prefix("+ ")
        .map(|rest| ("+", rest, t.diff_add))
        .or_else(|| clean.strip_prefix("- ").map(|rest| ("-", rest, t.diff_del)))
    {
        if room >= 3 {
            spans.push(Span::styled(
                sign,
                Style::default()
                    .fg(t.readable(ink, bg))
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(" ", Style::default().bg(bg)));
            let clipped = clip_end(rest, room.saturating_sub(2)).into_owned();
            spans.push(Span::styled(
                clipped,
                Style::default().fg(t.readable(t.text, bg)).bg(bg),
            ));
            return;
        }
    }
    spans.push(Span::styled(
        clip_end(&clean, room).into_owned(),
        Style::default().fg(t.readable(t.muted, bg)).bg(bg),
    ));
}

fn render_preview(frame: &mut Frame, t: &Tokens, undo: &UndoView, preview: &UndoDiffPreview) {
    let (Some((pane, side)), Some(body)) = (undo.layout.preview, undo.layout.preview_body()) else {
        return;
    };
    let pane = crate::from_cells(pane);
    let body = crate::from_cells(body);
    let heading = format!("what restoring #{} changes", preview.revision);
    match side {
        Side::Below => {
            if let Some(rule) = undo.layout.preview_rule.map(crate::from_cells) {
                draw_rule(frame, rule, t);
                if rule.width >= 4 {
                    let room = usize::from(rule.width.saturating_sub(3));
                    let label = format!(" {} ", clip_end(&heading, room));
                    let w = u16::try_from(width(&label))
                        .unwrap_or(rule.width)
                        .min(rule.width.saturating_sub(1));
                    frame.render_widget(
                        Paragraph::new(Span::styled(
                            label,
                            Style::default().fg(t.muted).bg(t.base),
                        )),
                        Rect::new(rule.x.saturating_add(1), rule.y, w, 1),
                    );
                }
            }
        }
        Side::Right => {
            for y in pane.y..pane.bottom() {
                frame.buffer_mut()[(pane.x, y)]
                    .set_symbol("│")
                    .set_fg(t.guide)
                    .set_bg(t.base);
            }
            if body.width > 0 {
                let label = format!(
                    " {}",
                    clip_end(&heading, usize::from(body.width).saturating_sub(1))
                );
                frame.render_widget(
                    Paragraph::new(Span::styled(label, Style::default().fg(t.muted).bg(t.base))),
                    Rect::new(body.x, pane.y, body.width, 1),
                );
            }
        }
    }
    if body.is_empty() {
        return;
    }
    let lines = preview_lines(t, preview, body);
    frame.render_widget(Paragraph::new(lines), body);
}

fn preview_lines(t: &Tokens, preview: &UndoDiffPreview, body: Rect) -> Vec<Line<'static>> {
    let height = usize::from(body.height);
    let total_w = usize::from(body.width);
    if preview.is_current {
        return vec![Line::from(Span::styled(
            clip_end("  already at this state", total_w).into_owned(),
            Style::default().fg(t.muted).bg(t.base),
        ))];
    }
    if preview.lines.is_empty() {
        return vec![Line::from(Span::styled(
            clip_end("  no text changes", total_w).into_owned(),
            Style::default().fg(t.muted).bg(t.base),
        ))];
    }
    let total_avail = preview.lines.len().saturating_add(preview.more);
    let (show, omitted) = if total_avail > height && height > 1 {
        let show = height.saturating_sub(1).min(preview.lines.len());
        (show, total_avail.saturating_sub(show))
    } else {
        (height.min(preview.lines.len()), 0)
    };
    let visible = preview.lines.get(..show).unwrap_or(&[]);
    let max_line = visible.iter().map(|l| l.line).max().unwrap_or(1);
    let num_col = decimal_digits(max_line).max(2).saturating_add(4);
    let mut out = Vec::with_capacity(show.saturating_add(usize::from(omitted > 0)));
    for line in visible {
        out.push(format_diff_line(t, line, num_col, total_w));
    }
    if omitted > 0 {
        let noun = if omitted == 1 { "line" } else { "lines" };
        let msg = format!("  … {omitted} more {noun}");
        out.push(Line::from(Span::styled(
            clip_end(&msg, total_w).into_owned(),
            Style::default().fg(t.muted).bg(t.base),
        )));
    }
    out
}

fn format_diff_line(
    t: &Tokens,
    line: &UndoDiffLine,
    num_col: usize,
    total_w: usize,
) -> Line<'static> {
    let bg = match line.kind {
        UndoDiffKind::Added => t.diff_add_bg,
        UndoDiffKind::Removed => t.diff_del_bg,
        UndoDiffKind::Context => t.base,
    };
    let mut spans = Vec::with_capacity(5);
    let num_str = format!("{:>w$}", line.line, w = num_col);
    let num_clipped = clip_end(&num_str, total_w).into_owned();
    let mut used = width(&num_clipped);
    spans.push(Span::styled(
        num_clipped,
        Style::default().fg(t.readable(t.muted, bg)).bg(bg),
    ));
    let clean = printable_text(&line.text);
    if !(line.kind == UndoDiffKind::Context && clean.is_empty()) && total_w > used.saturating_add(3)
    {
        spans.push(Span::styled("  ", Style::default().bg(bg)));
        let (sign, sign_style) = match line.kind {
            UndoDiffKind::Added => (
                "+",
                Style::default()
                    .fg(t.readable(t.diff_add, bg))
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            UndoDiffKind::Removed => (
                "-",
                Style::default()
                    .fg(t.readable(t.diff_del, bg))
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            UndoDiffKind::Context => (" ", Style::default().bg(bg)),
        };
        spans.push(Span::styled(sign, sign_style));
        used = used.saturating_add(3);
        if total_w > used.saturating_add(1) {
            spans.push(Span::styled(" ", Style::default().bg(bg)));
            used = used.saturating_add(1);
            let text_ink = if line.kind == UndoDiffKind::Context {
                t.readable(t.secondary, bg)
            } else {
                t.readable(t.text, bg)
            };
            let body = clip_end(&clean, total_w.saturating_sub(used)).into_owned();
            used = used.saturating_add(width(&body));
            spans.push(Span::styled(body, Style::default().fg(text_ink).bg(bg)));
        }
    }
    if total_w > used {
        spans.push(Span::styled(
            " ".repeat(total_w.saturating_sub(used)),
            Style::default().bg(bg),
        ));
    }
    Line::from(spans).style(Style::default().bg(bg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use strop_core::theme::ThemeId;
    use strop_engine::view::geometry::prepare_undo;
    use strop_engine::view::ViewGeometry;

    fn sample_rows(with_times: bool) -> Vec<RevisionRow> {
        let at = |t| with_times.then_some(t);
        vec![
            RevisionRow {
                index: 4,
                parent: 3,
                depth: 3,
                distance: Distance::Here,
                line: 31,
                summary: "- \"    }↵\"".into(),
                at: at(1_700_000_600),
                is_current: true,
                branches: false,
            },
            RevisionRow {
                index: 3,
                parent: 1,
                depth: 2,
                distance: Distance::Undos(1),
                line: 18,
                summary: "+ \"/// The total.↵\"".into(),
                at: at(1_700_000_480),
                is_current: false,
                branches: true,
            },
            RevisionRow {
                index: 2,
                parent: 1,
                depth: 2,
                distance: Distance::Side,
                line: 18,
                summary: "+ \"// two↵\"".into(),
                at: at(1_700_000_300),
                is_current: false,
                branches: false,
            },
            RevisionRow {
                index: 1,
                parent: 0,
                depth: 1,
                distance: Distance::Undos(2),
                line: 17,
                summary: "+ \"// one↵\"".into(),
                at: at(1_700_000_000),
                is_current: false,
                branches: false,
            },
        ]
    }

    fn draw_undo(
        rows: Vec<RevisionRow>,
        width: u16,
        height: u16,
        theme: ThemeId,
    ) -> ratatui::buffer::Buffer {
        let layout = prepare_undo(
            rows.len(),
            ViewGeometry {
                columns: width,
                rows: height,
            },
        );
        let view = UndoView {
            origin_label: "src/ledger.rs".into(),
            origin_authority: None,
            rows,
            selected: 1,
            scroll_top: 0,
            layout,
            preview: Some(UndoDiffPreview {
                revision: 3,
                is_current: false,
                lines: vec![
                    UndoDiffLine {
                        line: 30,
                        kind: UndoDiffKind::Context,
                        text: String::new(),
                    },
                    UndoDiffLine {
                        line: 31,
                        kind: UndoDiffKind::Added,
                        text: "    }".into(),
                    },
                    UndoDiffLine {
                        line: 32,
                        kind: UndoDiffKind::Context,
                        text: String::new(),
                    },
                ],
                more: 0,
            }),
        };
        let t = Tokens::new(theme);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| render(Some(&view), None, 1_700_000_600, &t, frame))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn rows_without_timestamps_show_distance_only_and_rows_with_times_show_age() {
        let without =
            crate::grid_text(&draw_undo(sample_rows(false), 100, 30, ThemeId::Copper), 30);
        assert!(without.contains("undo history  src/ledger.rs"));
        assert!(without.contains("4 changes"));
        assert!(without.contains("here"));
        assert!(without.contains("1 undo"));
        assert!(without.contains("side branch"));
        assert!(without.contains("2 undos"));
        assert!(!without.contains('·'));
        assert!(without.contains("what restoring #3 changes"));
        assert!(without.contains("31  +     }"));

        let with = crate::grid_text(&draw_undo(sample_rows(true), 100, 30, ThemeId::Copper), 30);
        assert!(with.contains("here · just now"));
        assert!(with.contains("1 undo · 2 min ago"));
        assert!(with.contains("side branch · 5 min ago"));
        assert!(with.contains("2 undos · 10 min ago"));
    }

    #[test]
    fn narrow_widths_drop_age_before_losing_distance_or_summary() {
        let grid = draw_undo(sample_rows(true), 48, 18, ThemeId::Copper);
        let text = crate::grid_text(&grid, 18);
        assert!(text.contains("undo history"));
        assert!(text.contains("side branch"));
        assert!(text.contains("what restoring #3"));
        assert!(!text.contains("min ago"));
    }

    #[test]
    fn every_theme_keeps_text_legible_on_undo_rows_and_diff() {
        for id in ThemeId::ALL {
            let grid = draw_undo(sample_rows(true), 100, 30, id);
            for y in 0..29 {
                for x in 0..100 {
                    let cell = &grid[(x, y)];
                    let sym = cell.symbol();
                    if sym.trim().is_empty() || matches!(sym, "─" | "│" | "▌" | "▐") {
                        continue;
                    }
                    let ratio = crate::theme_tests::contrast(cell.fg, cell.bg);
                    assert!(
                        ratio >= 4.5,
                        "{} at ({x},{y}) {sym:?}: {ratio:.2}:1",
                        id.name()
                    );
                }
            }
        }
    }
}
