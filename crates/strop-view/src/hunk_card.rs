//! Under-line Git hunk preview card (A5, #1057): shares `under_line`
//! placement with hover and completion, aligns with the active pane's code
//! column, and keeps its own key hints on the card's last row without taking
//! the modeline.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;
use ratatui::Frame;

use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::geometry::{text_budget, under_line};
use strop_engine::view::git::diff::line_emphasis;
use strop_engine::view::{HunkCard, ViewGeometry};
use strop_git::{DiffLine, LineOrigin};

use crate::style::Tokens;

struct FooterHint {
    keys: &'static str,
    label: &'static str,
    rank: u8,
}

const UNSTAGED_HINTS: &[FooterHint] = &[
    FooterHint {
        keys: "s",
        label: "stage",
        rank: 0,
    },
    FooterHint {
        keys: "X",
        label: "discard",
        rank: 0,
    },
    FooterHint {
        keys: "]c/[c",
        label: "next/prev",
        rank: 1,
    },
    FooterHint {
        keys: "esc",
        label: "close",
        rank: 0,
    },
];

const UNSTAGED_TRUNCATED_HINTS: &[FooterHint] = &[
    FooterHint {
        keys: "s",
        label: "stage",
        rank: 1,
    },
    FooterHint {
        keys: "X",
        label: "discard",
        rank: 2,
    },
    FooterHint {
        keys: "]c/[c",
        label: "next/prev",
        rank: 3,
    },
    FooterHint {
        keys: "enter",
        label: "full view",
        rank: 0,
    },
    FooterHint {
        keys: "esc",
        label: "close",
        rank: 0,
    },
];

const STAGED_HINTS: &[FooterHint] = &[
    FooterHint {
        keys: "u",
        label: "unstage",
        rank: 0,
    },
    FooterHint {
        keys: "]c/[c",
        label: "next/prev",
        rank: 1,
    },
    FooterHint {
        keys: "esc",
        label: "close",
        rank: 0,
    },
];

const STAGED_TRUNCATED_HINTS: &[FooterHint] = &[
    FooterHint {
        keys: "u",
        label: "unstage",
        rank: 1,
    },
    FooterHint {
        keys: "]c/[c",
        label: "next/prev",
        rank: 2,
    },
    FooterHint {
        keys: "enter",
        label: "full view",
        rank: 0,
    },
    FooterHint {
        keys: "esc",
        label: "close",
        rank: 0,
    },
];

/// Trim leading and trailing context runs to at most one line each while
/// preserving every changed line and any interior context between clusters.
fn display_slice(lines: &[DiffLine]) -> &[DiffLine] {
    let Some(first) = lines.iter().position(|l| l.origin != LineOrigin::Context) else {
        return lines;
    };
    let last = lines
        .iter()
        .rposition(|l| l.origin != LineOrigin::Context)
        .unwrap_or(first);
    let start = first.saturating_sub(1);
    let end = last.saturating_add(2).min(lines.len());
    lines.get(start..end).unwrap_or(lines)
}

pub(super) fn render(
    card: Option<&HunkCard>,
    t: &Tokens,
    frame: &mut Frame,
    pane: Rect,
    caret: Option<(u16, u16)>,
) {
    let (Some(card), Some((_, y))) = (card, caret) else {
        return;
    };
    let bounds = text_budget(crate::to_cells(pane));
    if bounds.width < 12 || bounds.height < 4 {
        return;
    }
    let inset = u16::try_from(card.inset).unwrap_or(u16::MAX);
    let right = bounds.x.saturating_add(bounds.width);
    let desired_x = bounds.x.saturating_add(inset);
    let column = if right.saturating_sub(desired_x) >= 12 {
        desired_x
    } else {
        right.saturating_sub(32).max(bounds.x)
    };
    let columns = right.saturating_sub(column);
    let place = |rows| under_line(y, column, ViewGeometry { columns, rows }, bounds);
    let available = place(u16::MAX);
    if available.height < 3 || available.width < 12 {
        return;
    }
    let lines = display_slice(&card.hunk.lines);
    let has_footer_rule = available.height >= 4;
    let chrome = if has_footer_rule { 3u16 } else { 2u16 };
    let body_cap = usize::from(available.height.saturating_sub(chrome));
    let visible = lines.len().min(body_cap);
    if visible == 0 {
        return;
    }
    let hidden = lines.len().saturating_sub(visible);
    let height = u16::try_from(visible)
        .unwrap_or(u16::MAX)
        .saturating_add(chrome);
    let area = crate::from_cells(place(height));
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(t.surface));

    render_title(card, t, frame, area);
    for row_index in 0..visible {
        let row_y = area
            .y
            .saturating_add(1)
            .saturating_add(u16::try_from(row_index).unwrap_or(0));
        render_diff_row(
            lines,
            row_index,
            card.tab,
            t,
            frame,
            Rect {
                y: row_y,
                height: 1,
                ..area
            },
        );
    }
    if has_footer_rule {
        let rule_y = area.bottom().saturating_sub(2);
        let rule_style = Style::default().fg(t.guide).bg(t.surface);
        frame.render_widget(
            Line::from(Span::styled(
                "─".repeat(usize::from(area.width)),
                rule_style,
            )),
            Rect {
                y: rule_y,
                height: 1,
                ..area
            },
        );
    }
    let footer = Rect {
        y: area.bottom().saturating_sub(1),
        height: 1,
        ..area
    };
    render_footer(card.staged, hidden, t, frame, footer);
}

fn stats_spans(added: usize, deleted: usize, t: &Tokens) -> Vec<Span<'static>> {
    let add_style = Style::default()
        .fg(t.readable(t.diff_add, t.surface))
        .bg(t.surface)
        .add_modifier(Modifier::BOLD);
    let del_style = Style::default()
        .fg(t.readable(t.diff_del, t.surface))
        .bg(t.surface)
        .add_modifier(Modifier::BOLD);
    match (added > 0, deleted > 0) {
        (true, true) => vec![
            Span::styled(format!("+{added}"), add_style),
            Span::styled(" ", Style::default().bg(t.surface)),
            Span::styled(format!("-{deleted}"), del_style),
        ],
        (true, false) => vec![Span::styled(format!("+{added}"), add_style)],
        (false, true) => vec![Span::styled(format!("-{deleted}"), del_style)],
        (false, false) => Vec::new(),
    }
}

fn render_title(card: &HunkCard, t: &Tokens, frame: &mut Frame, area: Rect) {
    let edge = if card.staged { "staged" } else { "unstaged" };
    let title = format!("{edge} · hunk {} of {}", card.index, card.total);
    let surface = Style::default().bg(t.surface);
    let rule_style = Style::default().fg(t.guide).bg(t.surface);
    let title_style = Style::default()
        .fg(t.text)
        .bg(t.surface)
        .add_modifier(Modifier::BOLD);
    let stats = stats_spans(card.added, card.deleted, t);
    let stats_w: usize = stats.iter().map(|s| width(s.content.as_ref())).sum();
    let title_w = width(&title);
    let cells = usize::from(area.width);
    let mut spans = Vec::new();
    if stats_w > 0 && cells >= title_w.saturating_add(stats_w).saturating_add(9) {
        let middle = cells
            .saturating_sub(title_w)
            .saturating_sub(stats_w)
            .saturating_sub(8);
        spans.push(Span::styled("──", rule_style));
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled(title, title_style));
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled("─".repeat(middle), rule_style));
        spans.push(Span::styled(" ", surface));
        spans.extend(stats);
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled("──", rule_style));
    } else if stats_w == 0 && cells >= title_w.saturating_add(5) {
        let tail = cells.saturating_sub(title_w).saturating_sub(4);
        spans.push(Span::styled("──", rule_style));
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled(title, title_style));
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled("─".repeat(tail), rule_style));
    } else if stats_w > 0 && cells >= stats_w.saturating_add(5) {
        let avail = cells.saturating_sub(stats_w).saturating_sub(2);
        let clipped = clip_end(&title, avail).into_owned();
        let pad = cells
            .saturating_sub(1)
            .saturating_sub(width(&clipped))
            .saturating_sub(stats_w);
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled(clipped, title_style));
        spans.push(Span::styled(" ".repeat(pad), surface));
        spans.extend(stats);
    } else {
        let clipped = clip_end(&title, cells.saturating_sub(1)).into_owned();
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled(clipped, title_style));
    }
    frame.render_widget(Line::from(spans), Rect { height: 1, ..area });
}

fn render_diff_row(
    lines: &[DiffLine],
    index: usize,
    tab: usize,
    t: &Tokens,
    frame: &mut Frame,
    row: Rect,
) {
    let Some(line) = lines.get(index) else {
        return;
    };
    let (bg, sign, sign_style, text_fg, strong_bg) = match line.origin {
        LineOrigin::Context => (
            t.surface,
            " ",
            Style::default().bg(t.surface),
            t.readable(t.muted, t.surface),
            None,
        ),
        LineOrigin::Addition => (
            t.diff_add_bg,
            "+",
            Style::default()
                .fg(t.readable(t.diff_add, t.diff_add_bg))
                .bg(t.diff_add_bg)
                .add_modifier(Modifier::BOLD),
            t.text,
            Some(t.diff_add_strong_bg),
        ),
        LineOrigin::Deletion => (
            t.diff_del_bg,
            "-",
            Style::default()
                .fg(t.readable(t.diff_del, t.diff_del_bg))
                .bg(t.diff_del_bg)
                .add_modifier(Modifier::BOLD),
            t.text,
            Some(t.diff_del_strong_bg),
        ),
    };
    frame.buffer_mut().set_style(row, Style::default().bg(bg));
    let budget = usize::from(row.width.saturating_sub(1));
    let emphasis = line_emphasis(lines, index).filter(|(s, e)| s < e);
    let content = line.text_str();
    let tab_width = tab.max(1);
    let mut spans = vec![Span::styled(sign, sign_style)];
    let mut col = 0usize;
    let mut run = String::new();
    let mut run_emph = false;
    let flush = |spans: &mut Vec<Span<'static>>, run: &mut String, emph: bool| {
        if run.is_empty() {
            return;
        }
        let cell_bg = if emph { strong_bg.unwrap_or(bg) } else { bg };
        let fg = if cell_bg == bg {
            text_fg
        } else {
            t.readable(text_fg, cell_bg)
        };
        spans.push(Span::styled(
            std::mem::take(run),
            Style::default().fg(fg).bg(cell_bg),
        ));
    };
    for (byte, grapheme) in
        unicode_segmentation::UnicodeSegmentation::grapheme_indices(content.as_ref(), true)
    {
        let emph = emphasis.is_some_and(|(s, e)| byte >= s && byte < e);
        if grapheme == "\t" {
            let step = tab_width.saturating_sub(col.checked_rem(tab_width).unwrap_or(0));
            let take = step.min(budget.saturating_sub(col));
            if take == 0 {
                break;
            }
            if emph != run_emph {
                flush(&mut spans, &mut run, run_emph);
                run_emph = emph;
            }
            for _ in 0..take {
                run.push(' ');
            }
            col = col.saturating_add(take);
            continue;
        }
        let shown = strop_core::layout::printable_grapheme(grapheme);
        let gw = width(shown);
        if col.saturating_add(gw) > budget {
            break;
        }
        if emph != run_emph {
            flush(&mut spans, &mut run, run_emph);
            run_emph = emph;
        }
        run.push_str(shown);
        col = col.saturating_add(gw);
    }
    flush(&mut spans, &mut run, run_emph);
    frame.render_widget(Line::from(spans), row);
}

fn footer_hints(staged: bool, truncated: bool) -> &'static [FooterHint] {
    match (staged, truncated) {
        (false, false) => UNSTAGED_HINTS,
        (false, true) => UNSTAGED_TRUNCATED_HINTS,
        (true, false) => STAGED_HINTS,
        (true, true) => STAGED_TRUNCATED_HINTS,
    }
}

fn hints_width(hints: &[&FooterHint]) -> usize {
    let mut used = 0usize;
    for (i, hint) in hints.iter().enumerate() {
        let gap = if i == 0 { 2 } else { 3 };
        used = used
            .saturating_add(gap)
            .saturating_add(width(hint.keys))
            .saturating_add(1)
            .saturating_add(width(hint.label));
    }
    used
}

fn fit_footer(hints: &'static [FooterHint], cells: usize) -> Vec<&'static FooterHint> {
    for max_rank in (0..=3u8).rev() {
        let kept: Vec<_> = hints.iter().filter(|h| h.rank <= max_rank).collect();
        if hints_width(&kept) <= cells {
            return kept;
        }
    }
    let mut kept = Vec::new();
    for hint in hints.iter().filter(|h| h.rank == 0) {
        kept.push(hint);
        if hints_width(&kept) > cells {
            kept.pop();
            break;
        }
    }
    kept
}

fn render_footer(staged: bool, hidden: usize, t: &Tokens, frame: &mut Frame, footer: Rect) {
    let cells = usize::from(footer.width);
    let kept = fit_footer(footer_hints(staged, hidden > 0), cells);
    let surface = Style::default().bg(t.surface);
    let key_style = Style::default()
        .fg(t.text)
        .bg(t.surface)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default()
        .fg(t.readable(t.muted, t.surface))
        .bg(t.surface);
    let mut spans = Vec::new();
    for (i, hint) in kept.iter().enumerate() {
        spans.push(Span::styled(if i == 0 { "  " } else { "   " }, surface));
        spans.push(Span::styled(hint.keys, key_style));
        spans.push(Span::styled(" ", surface));
        spans.push(Span::styled(hint.label, label_style));
    }
    let used = hints_width(&kept);
    frame.render_widget(Line::from(spans), footer);
    if hidden > 0 {
        let note = format!("{hidden} more row{} ", if hidden == 1 { "" } else { "s" });
        let note_w = width(&note);
        let fits = if used == 0 {
            note_w <= cells
        } else {
            used.saturating_add(2).saturating_add(note_w) <= cells
        };
        if fits {
            frame.render_widget(
                Line::from(Span::styled(note, label_style)).right_aligned(),
                footer,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};
    use std::sync::Arc;
    use strop_core::theme::ThemeId;
    use strop_git::{Hunk, HunkKind};

    fn diff_line(origin: LineOrigin, text: &str) -> DiffLine {
        DiffLine {
            origin,
            old_lineno: None,
            new_lineno: None,
            text: text.as_bytes().to_vec(),
            has_newline: true,
        }
    }

    fn paint(card: &HunkCard, cols: u16, rows: u16, caret: (u16, u16)) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
        let t = Tokens::new(ThemeId::Copper);
        terminal
            .draw(|frame| {
                let area = frame.area();
                let pane = Rect::new(0, 0, area.width, area.height.saturating_sub(1));
                render(Some(card), &t, frame, pane, Some(caret));
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn context_trims_outer_runs_to_one_line_each() {
        let lines = vec![
            diff_line(LineOrigin::Context, "c1"),
            diff_line(LineOrigin::Context, "c2"),
            diff_line(LineOrigin::Context, "c3"),
            diff_line(LineOrigin::Addition, "added"),
            diff_line(LineOrigin::Context, "c4"),
            diff_line(LineOrigin::Context, "c5"),
            diff_line(LineOrigin::Context, "c6"),
        ];
        let trimmed = display_slice(&lines);
        assert_eq!(trimmed.len(), 3);
        assert_eq!(trimmed[0].text_str(), "c3");
        assert_eq!(trimmed[1].text_str(), "added");
        assert_eq!(trimmed[2].text_str(), "c4");
    }

    #[test]
    fn unstaged_and_staged_cards_align_and_clip_with_full_view_hint() {
        let small = HunkCard {
            staged: false,
            index: 1,
            total: 3,
            added: 1,
            deleted: 0,
            hunk: Arc::new(Hunk {
                kind: HunkKind::Add,
                new_start: 18,
                new_count: 1,
                old_start: 17,
                old_count: 0,
                lines: vec![
                    diff_line(
                        LineOrigin::Context,
                        "    pub fn push(&mut self, entry: Entry) {",
                    ),
                    diff_line(
                        LineOrigin::Addition,
                        "        debug_assert!(entry.cents != 0);",
                    ),
                    diff_line(LineOrigin::Context, "        self.entries.push(entry);"),
                ],
            }),
            inset: 6,
            tab: 4,
        };
        let grid = paint(&small, 100, 30, (6, 4));
        let text = crate::grid_text(&grid, 30);
        let rows: Vec<_> = text.lines().collect();
        assert!(rows[5].starts_with("      ── unstaged · hunk 1 of 3 "));
        assert!(rows[5].trim_end().ends_with("+1 ──"));
        assert!(rows[7].starts_with("      +        debug_assert!(entry.cents != 0);"));
        assert!(rows[9].contains("────"));
        assert!(rows[10].contains("s stage   X discard   ]c/[c next/prev   esc close"));
        assert!(!rows[10].contains("enter full view"));

        let staged = HunkCard {
            staged: true,
            index: 2,
            total: 2,
            added: 0,
            deleted: 2,
            hunk: Arc::new(Hunk {
                kind: HunkKind::Delete,
                new_start: 5,
                new_count: 0,
                old_start: 6,
                old_count: 2,
                lines: (1..=20)
                    .map(|n| diff_line(LineOrigin::Deletion, &format!("removed line {n}")))
                    .collect(),
            }),
            inset: 6,
            tab: 4,
        };
        let grid = paint(&staged, 100, 20, (6, 3));
        let text = crate::grid_text(&grid, 20);
        assert!(text.contains("staged · hunk 2 of 2"));
        assert!(text.contains("-2 ──"));
        assert!(text.contains("enter full view"));
        assert!(text.contains("u unstage"));
        assert!(text.contains("more rows"));
        // Stays off its own line (row 3) and within half pane height (9 rows).
        assert_eq!(text.lines().nth(3).unwrap().trim(), "");
    }
}
