//! The picker's source preview: windowed, syntax-spanned, header first
//! (0050: filename:line identifies before parent/root details). One
//! faint rule separates it from the list; the header is the
//! workspace-relative path (0088 §2).
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_engine::view::geometry::{ListLayout, Side};

use strop_engine::view::{PreviewBody, PreviewView};

use super::super::file_name::{self, Role};
use super::super::style::Tokens;

pub(super) fn render_preview(
    preview: &PreviewView,
    open: Option<(&str, &strop_picker::OpenRow)>,
    search_hit: Option<(usize, usize)>,
    t: &Tokens,
    frame: &mut Frame,
    layout: ListLayout,
) {
    let (Some((pane, side)), Some(body)) = (layout.preview, layout.preview_body()) else {
        return;
    };
    let body = crate::from_cells(body);
    let pane = crate::from_cells(pane);
    let width = usize::from(body.width);
    let phase = open.and_then(|(_, row)| row.phase.as_deref());
    let focus_line = preview.focus_line;
    let (source_lines, has_live_diff) = match &preview.body {
        PreviewBody::Source {
            rope, live_replace, ..
        } => (Some(preview_source_lines(rope)), live_replace.is_some()),
        _ => (None, false),
    };
    let mut lines: Vec<Line> = match &preview.body {
        PreviewBody::Absent => return,
        PreviewBody::Message(message) => vec![Line::from(message.clone())],
        PreviewBody::Loading => vec![Line::from(Span::styled(
            " loading…",
            Style::default().fg(t.muted),
        ))],
        PreviewBody::Source {
            rope,
            tab,
            window,
            spans,
            matched,
            live_replace,
        } => highlight_lines_owned(
            t,
            rope,
            spans,
            focus_line,
            match open {
                Some((_, row)) if row.phase.is_some() => Source::Terminal,
                Some(_) => Source::Open,
                None => Source::Place,
            },
            window.clone(),
            width,
            *tab,
            *matched,
            live_replace.as_deref(),
        ),
    };
    lines.truncate(usize::from(body.height));

    // the authority stays whole and the path clips from its start, so
    // the name survives (0088 §2 "File names")
    let path = match open {
        Some((name, row)) if row.detail.is_some() => name,
        _ => &preview.path,
    };
    let label = file_name::Label {
        authority: preview.authority.as_deref().map(Into::into),
        path: path.into(),
    };
    let line = match phase {
        Some(phase) => format!(" · {phase}"),
        None => focus_line
            .map(|line| format!(":{line}"))
            .unwrap_or_default(),
    };
    let title = match side {
        Side::Below => {
            let Some(rule) = layout.preview_rule.map(crate::from_cells) else {
                return;
            };
            super::head::rule(frame, rule, t);
            Rect {
                x: rule.x.saturating_add(1),
                width: rule.width.saturating_sub(1),
                ..rule
            }
        }
        Side::Right => {
            for y in pane.y..pane.bottom() {
                frame.buffer_mut()[(pane.x, y)]
                    .set_symbol("│")
                    .set_fg(t.guide);
            }
            Rect {
                y: pane.y,
                height: 1,
                ..body
            }
        }
    };
    let right_meta = if has_live_diff {
        Some(" live diff preview ".to_owned())
    } else if let Some((idx, total)) = search_hit {
        Some(format!(
            " hit {} of {} ",
            super::grouped(idx),
            super::grouped(total)
        ))
    } else {
        source_lines.map(|count| {
            let lines_text = if count == 1 {
                "1 line".to_owned()
            } else {
                format!("{} lines", super::grouped(count))
            };
            match preview.language {
                Some(lang) => format!(" {lang} · {lines_text} "),
                None => format!(" {lines_text} "),
            }
        })
    };
    let right_w = right_meta
        .as_deref()
        .map_or(0, strop_engine::view::clip::width);
    let show_meta = right_meta
        .as_deref()
        .filter(|_| usize::from(title.width) > right_w.saturating_add(16));
    let budget = usize::from(title.width.saturating_sub(2))
        .saturating_sub(strop_engine::view::clip::width(&line))
        .saturating_sub(
            show_meta.map_or(0, |m| strop_engine::view::clip::width(m).saturating_add(2)),
        );
    let mut header = vec![Span::raw(" ")];
    header.extend(label.clipped(budget).spans(Role::Heading, t));
    header.push(Span::styled(
        format!("{line} "),
        Style::default().fg(t.secondary),
    ));
    frame.render_widget(Paragraph::new(Line::from(header)), title);
    if let Some(meta) = show_meta {
        let meta_cells = u16::try_from(strop_engine::view::clip::width(meta)).unwrap_or(0);
        let meta_x = title.right().saturating_sub(meta_cells.saturating_add(2));
        if meta_x > title.x {
            frame.render_widget(
                Paragraph::new(Span::styled(meta, Style::default().fg(t.muted))),
                Rect {
                    x: meta_x,
                    width: meta_cells,
                    ..title
                },
            );
        }
    }
    frame.render_widget(Paragraph::new(lines), body);
}

use strop_engine::view::geometry::{number_gutter, preview_source_lines, NUMBER_GAP};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Terminal,
    Open,
    Place,
}

struct LiveDiffGutter {
    line_no: usize,
    gutter: usize,
    full: usize,
    full_digits: usize,
    numbered: usize,
    digits: usize,
    code_width: usize,
    tab: usize,
}

fn live_diff_row(
    t: &Tokens,
    g: &LiveDiffGutter,
    body: &str,
    hl: std::ops::Range<usize>,
    added: bool,
) -> Line<'static> {
    let bg = if added { t.diff_add_bg } else { t.diff_del_bg };
    let strong = if added {
        t.diff_add_strong_bg
    } else {
        t.diff_del_strong_bg
    };
    let sign_ink = if added {
        t.readable(t.diff_add, bg)
    } else {
        t.readable(t.diff_del, bg)
    };
    let sign = if added { "+" } else { "-" };
    let num_style = Style::default()
        .fg(if added { t.text } else { t.muted })
        .bg(bg);
    let num_style = if added {
        num_style.add_modifier(Modifier::BOLD)
    } else {
        num_style
    };
    let mut out = Vec::new();
    if g.gutter > 0 {
        out.push(if added {
            super::super::card::row_marker(true, t)
        } else {
            Span::styled(" ", Style::default().bg(bg))
        });
    }
    let sign_style = Style::default()
        .fg(sign_ink)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    if g.gutter == g.full {
        out.push(Span::styled(
            format!("{:>width$}", g.line_no, width = g.full_digits),
            num_style,
        ));
        out.push(Span::styled(sign, sign_style));
        out.push(Span::styled(" ", Style::default().bg(bg)));
    } else if g.gutter == g.numbered {
        out.push(Span::styled(
            format!("{:>width$}", g.line_no, width = g.digits),
            num_style,
        ));
        out.push(Span::styled(sign, sign_style));
    }
    let plain_style = Style::default().fg(t.text).bg(bg);
    let hl_style = Style::default()
        .fg(t.text)
        .bg(strong)
        .add_modifier(Modifier::BOLD);
    let mut col = 0usize;
    let mut run = String::new();
    let mut run_hl = false;
    for (byte, ch) in body.char_indices() {
        let is_hl = hl.contains(&byte);
        let cells = if ch == '\t' {
            g.tab - col % g.tab
        } else {
            strop_engine::view::clip::width(ch.encode_utf8(&mut [0u8; 4]))
        };
        if col + cells > g.code_width {
            break;
        }
        if is_hl != run_hl && !run.is_empty() {
            out.push(Span::styled(
                std::mem::take(&mut run),
                if run_hl { hl_style } else { plain_style },
            ));
        }
        run_hl = is_hl;
        if ch == '\t' {
            run.extend(std::iter::repeat_n(' ', cells));
        } else if ch.is_control() {
            run.push('\u{fffd}');
        } else {
            run.push(ch);
        }
        col += cells;
    }
    if !run.is_empty() {
        out.push(Span::styled(
            run,
            if run_hl { hl_style } else { plain_style },
        ));
    }
    Line::from(out).style(Style::default().bg(bg))
}

/// Emit a live paired `-`/`+` replacement diff for the focused source line (#1191).
fn live_diff_pair(
    t: &Tokens,
    g: &LiveDiffGutter,
    text: ropey::RopeSlice<'_>,
    line_start: usize,
    matched: strop_core::Range,
    replacement: &str,
) -> (Line<'static>, Line<'static>) {
    let raw = text.to_string();
    let rel_start = matched
        .start
        .get()
        .saturating_sub(line_start)
        .min(raw.len());
    let rel_end = matched.end.get().saturating_sub(line_start).min(raw.len());
    let (pre, rest) = raw.split_at(rel_start);
    let (old, suf) = rest.split_at(rel_end.saturating_sub(rel_start));
    let added_body = format!("{pre}{replacement}{suf}");
    let del = live_diff_row(t, g, &raw, pre.len()..pre.len() + old.len(), false);
    let add = live_diff_row(
        t,
        g,
        &added_body,
        pre.len()..pre.len() + replacement.len(),
        true,
    );
    (del, add)
}

#[expect(
    clippy::too_many_arguments,
    reason = "highlights one window of a preview from its resolved parts; a parameter struct would only rename them"
)]
fn highlight_lines_owned(
    t: &Tokens,
    rope: &ropey::Rope,
    spans: &[strop_syntax::Span],
    focus_line: Option<usize>,
    source: Source,
    window: std::ops::Range<usize>,
    width: usize,
    tab: usize,
    matched: Option<strop_core::Range>,
    live_replace: Option<&str>,
) -> Vec<Line<'static>> {
    use strop_core::layout::{clip, printable_grapheme, RopeGraphemes};
    let mut out = Vec::with_capacity(window.len().saturating_add(1));
    // the full gutter is the buffer's (0105 §8.3): a preview row is the
    // row the buffer draws after `Enter`
    let full = number_gutter(preview_source_lines(rope));
    let full_digits = full.saturating_sub(1 + NUMBER_GAP);
    let digits = preview_source_lines(rope)
        .checked_ilog10()
        .and_then(|log| usize::try_from(log).ok())
        .unwrap_or(0)
        .saturating_add(1);
    let numbered = digits.saturating_add(2);
    let terminal = source == Source::Terminal;
    let gutter = if terminal {
        width.saturating_sub(1).min(2)
    } else if width > full {
        full
    } else if width > numbered {
        numbered
    } else {
        usize::from(width > 1)
    };
    let code_width = width.saturating_sub(gutter);
    for line in window {
        let start = rope.line_to_byte(line);
        let text = rope.line(line);
        let mut end = text.len_bytes();
        while end > 0 && matches!(text.byte(end.saturating_sub(1)), b'\r' | b'\n') {
            end = end.saturating_sub(1);
        }
        let text = text.byte_slice(..end);
        let first_span = spans.partition_point(|span| span.end <= start);
        let focused = !terminal && focus_line == Some(line.saturating_add(1));
        if let (true, Some(replacement), Some(range)) = (focused, live_replace, matched) {
            if range.start.get() >= start && range.end.get() <= start.saturating_add(end) {
                let g = LiveDiffGutter {
                    line_no: line.saturating_add(1),
                    gutter,
                    full,
                    full_digits,
                    numbered,
                    digits,
                    code_width,
                    tab,
                };
                let (del, add) = live_diff_pair(t, &g, text, start, range, replacement);
                out.push(del);
                out.push(add);
                continue;
            }
        }
        let row_bg = if focused { t.raised } else { t.surface };
        let mut spans_out = Vec::new();
        let number_style = Style::default().fg(if focused { t.text } else { t.muted });
        let number_style = if focused {
            number_style.add_modifier(Modifier::BOLD)
        } else {
            number_style
        };
        if gutter > 0 {
            // A remembered position is not a hit: the bar stays in the list.
            if focused && source == Source::Open {
                spans_out.push(Span::raw(" "));
            } else {
                spans_out.push(super::super::card::row_marker(focused, t));
            }
        }
        if terminal {
            if gutter == 2 {
                spans_out.push(Span::raw(" "));
            }
        } else if gutter == full {
            spans_out.push(Span::styled(
                format!("{:>full_digits$}{:NUMBER_GAP$}", line.saturating_add(1), ""),
                number_style,
            ));
        } else if gutter == numbered {
            spans_out.push(Span::styled(
                format!("{:>digits$} ", line.saturating_add(1)),
                number_style,
            ));
        }
        // style runs, not a span per grapheme (A2): consecutive cells with
        // one style share one span
        let mut run = String::new();
        let mut run_style: Option<Style> = None;
        for (placement, grapheme) in RopeGraphemes::new(text, tab) {
            if placement.cell.get() >= code_width {
                break;
            }
            let Some(visible) = clip(placement, strop_core::id::DisplayColumn::new(0), code_width)
            else {
                continue;
            };
            let pos = start.saturating_add(placement.byte);
            let mut style = Style::default().fg(t.text).bg(row_bg);
            if let Some(span) = spans
                .get(first_span..)
                .unwrap_or_default()
                .iter()
                .take_while(|span| span.start <= pos)
                .filter(|span| pos < span.end)
                .min_by_key(|span| span.end.saturating_sub(span.start))
            {
                style = style.patch(t.syntax(span));
            }
            if matched.is_some_and(|range| range.start.get() <= pos && pos < range.end.get()) {
                style = style.fg(t.text).add_modifier(Modifier::BOLD);
            }
            if run_style.is_some_and(|current| current != style) {
                spans_out.push(Span::styled(
                    std::mem::take(&mut run),
                    run_style.take().unwrap_or_default(),
                ));
            }
            run_style = Some(style);
            if !visible.complete || grapheme == "\t" {
                run.extend(std::iter::repeat_n(' ', visible.width));
            } else {
                run.push_str(printable_grapheme(&grapheme));
            }
        }
        if let Some(style) = run_style {
            spans_out.push(Span::styled(run, style));
        }
        out.push(Line::from(spans_out).style(Style::default().bg(row_bg)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens;
    use strop_core::Buffer;
    use strop_engine::view::geometry::preview_window;

    #[test]
    fn file_and_search_previews_number_source_lines_and_mark_only_the_hit() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.txt");
        let text = format!("{}needle\nlast\n", "plain\n".repeat(99));
        std::fs::write(&path, text).unwrap();
        for search in [false, true] {
            let mut editor =
                crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
            editor.open_fixture(&path).unwrap();
            if search {
                editor.open_search(false);
                editor.paste_bracketed("needle");
            } else {
                editor.open_picker(strop_picker::Listing::Files);
            }
            editor.wait_picker();
            editor.prepare_view(strop_engine::view::ViewGeometry {
                columns: 120,
                rows: 30,
            });
            let layout = editor.prepared_view().picker.unwrap().layout;
            let pane = layout.preview_body().unwrap();
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
            terminal
                .draw(|frame| crate::paint_editor(&mut editor, frame))
                .unwrap();
            let grid = terminal.backend().buffer();
            let start = layout.preview_rule.unwrap().y;
            let lines: Vec<String> = (start..pane.y + pane.height)
                .map(|y| (0..120).map(|x| grid[(x, y)].symbol()).collect())
                .collect();
            if search {
                assert!(
                    lines.iter().any(|line| line.contains("▌100  needle")),
                    "{lines:?}"
                );
                assert_eq!(lines.iter().filter(|line| line.contains('▌')).count(), 1);
                assert!(
                    lines.iter().any(|line| line.contains("  99  plain")),
                    "{lines:?}"
                );
            } else {
                assert!(
                    lines.iter().any(|line| line.contains("   1  plain")),
                    "{lines:?}"
                );
                assert!(lines.iter().all(|line| !line.contains('▌')));
                assert_eq!(grid[(7, pane.y)].bg, tokens().raised);
                assert_eq!(grid[(7, pane.y + 1)].bg, tokens().surface);
            }
            // the header is the workspace-relative path, never the root
            assert!(lines[0].contains(" source.txt"), "{lines:?}");
            assert!(
                !lines[0].contains(&root.path().to_string_lossy().to_string()),
                "{lines:?}"
            );
        }
    }

    #[test]
    fn workspace_symbols_preview_points_at_the_declaration_line() {
        // 0063 §2: the workspace tier shares the symbols pane shape —
        // numbered gutter, one ▌ marker on the declaration line.
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("lib.rs");
        let text = format!("{}fn dispatch() {{}}\n", "filler\n".repeat(41));
        std::fs::write(&path, text).unwrap();
        let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.open_fixture(&path).unwrap();
        editor.open_picker(strop_picker::Listing::WorkspaceSymbols);
        editor.wait_picker();
        editor.picker_reset_fixture();
        editor.picker_items_fixture(vec![strop_picker::Item {
            badge: Some("fn".into()),
            text: "dispatch  lib.rs · :42".into(),
            payload: strop_picker::Payload::Grep {
                location: strop_core::workspace::ResourceLocation::local(path.clone()),
                line: 42,
                col: 4,
                match_len: 8,
                line_text: "fn dispatch() {}".into(),
            },
            facts: Default::default(),
        }]);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| crate::paint_editor(&mut editor, frame))
            .unwrap();
        let grid = terminal.backend().buffer();
        let preview = editor
            .prepared_view()
            .picker
            .unwrap()
            .layout
            .preview_body()
            .unwrap();
        let source: Vec<String> = (preview.y..preview.y + preview.height)
            .map(|y| (preview.x..100).map(|x| grid[(x, y)].symbol()).collect())
            .collect();
        assert!(
            source.iter().any(|line| line.contains("▌ 42  fn dispatch")),
            "declaration marker on line 42: {source:?}"
        );
    }

    #[test]
    fn symbols_preview_points_at_the_symbol_line_in_the_full_screen_workspace() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("mod.rs");
        let text = format!("{}fn dispatch() {{}}\n", "filler\n".repeat(41));
        std::fs::write(&path, text).unwrap();
        let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.open_fixture(&path).unwrap();
        editor.open_picker(strop_picker::Listing::Symbols);
        editor.wait_picker();
        editor.picker_reset_fixture();
        editor.picker_items_fixture(vec![strop_picker::Item {
            badge: Some("fn".into()),
            text: "dispatch  mod.rs · :42".into(),
            payload: strop_picker::Payload::Grep {
                location: strop_core::workspace::ResourceLocation::local(path.clone()),
                line: 42,
                col: 4,
                match_len: 8,
                line_text: "fn dispatch() {}".into(),
            },
            facts: Default::default(),
        }]);
        // Restrict the check to the preview: the selected result above it
        // also carries a marker.
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| crate::paint_editor(&mut editor, frame))
            .unwrap();
        let grid = terminal.backend().buffer();
        let preview = editor
            .prepared_view()
            .picker
            .unwrap()
            .layout
            .preview_body()
            .unwrap();
        let source: Vec<String> = (preview.y..preview.y + preview.height)
            .map(|y| (preview.x..100).map(|x| grid[(x, y)].symbol()).collect())
            .collect();
        assert!(
            source.iter().any(|line| line.contains("▌ 42  fn dispatch")),
            "symbol marker on line 42: {source:?}"
        );
        assert_eq!(
            source.iter().filter(|line| line.contains('▌')).count(),
            1,
            "exactly one marker in the preview"
        );
        // the preview takes the buffer's gutter (0105): no bar before the text
        assert!(
            source.iter().all(|line| !line.contains(" │ fn")),
            "no gutter bar: {source:?}"
        );
        let t = tokens();
        let mut marker = None;
        for x in preview.x..100 {
            for y in preview.y..preview.y + preview.height {
                if grid[(x, y)].symbol() == "▌" {
                    marker = Some((x, y));
                }
            }
        }
        let (marker_x, marker_y) = marker.unwrap();
        let marker = &grid[(marker_x, marker_y)];
        assert_eq!(marker.fg, crate::style::color(t.id.palette().accent));
        assert_eq!(marker.bg, t.raised);
    }

    #[test]
    fn gutters_remain_cell_bounded_and_do_not_number_a_phantom_eof() {
        let rope = ropey::Rope::from_str("\t界e\u{301}\n");
        for width in 0..16 {
            let window = preview_window(&rope, Some(1), 10);
            assert_eq!(window, 0..1);
            let lines = highlight_lines_owned(
                &tokens(),
                &rope,
                &[],
                Some(1),
                Source::Place,
                window,
                width,
                4,
                None,
                None,
            );
            assert_eq!(lines.len(), 1);
            assert!(lines[0].width() <= width);
        }
    }

    #[test]
    fn live_diff_preview_emits_paired_del_and_add_rows_for_focused_hit() {
        let rope = ropey::Rope::from_str("fn a() {}\n    total_cents();\nfn b() {}\n");
        let start = rope.line_to_byte(1) + 4;
        let matched = Some(strop_core::Range::charwise(
            start,
            start + "total_cents".len(),
        ));
        let lines = highlight_lines_owned(
            &tokens(),
            &rope,
            &[],
            Some(2),
            Source::Place,
            0..3,
            80,
            4,
            matched,
            Some("sum_cents"),
        );
        assert_eq!(lines.len(), 4);
        let text =
            |l: &Line<'_>| -> String { l.spans.iter().map(|s| s.content.as_ref()).collect() };
        assert!(text(&lines[0]).contains("fn a()"));
        assert!(text(&lines[1]).contains('-') && text(&lines[1]).contains("total_cents"));
        assert!(text(&lines[2]).contains('+') && text(&lines[2]).contains("sum_cents"));
        assert!(text(&lines[3]).contains("fn b()"));
        assert_eq!(lines[1].style.bg, Some(tokens().diff_del_bg));
        assert_eq!(lines[2].style.bg, Some(tokens().diff_add_bg));
    }
}
