//! `:s` in place (plan 0110 §3.2, Neovim's `inccommand=nosplit`): while
//! a substitution is typed, each visible line it changes is drawn as it
//! will read, the new text in `diff.add`. The text comes prepared with
//! the plan `Enter` applies (`PreviewLine`); this only lays it out.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::style::Tokens;
use strop_engine::view::overlays::{ConfirmPreview, PreviewLine};

/// Inline `old→new` spans for the active `:s///c` confirmation line (#1191).
pub(super) fn confirm_spans(
    t: &Tokens,
    preview: &ConfirmPreview,
    hscroll: usize,
    width: usize,
    tab: usize,
) -> Vec<Span<'static>> {
    let plain = Style::default().fg(t.text).bg(t.cursorline);
    let old = Style::default()
        .fg(t.readable(t.diff_del, t.diff_del_bg))
        .bg(t.diff_del_bg)
        .add_modifier(Modifier::CROSSED_OUT);
    let arrow = Style::default().fg(t.muted).bg(t.cursorline);
    let new = Style::default()
        .fg(t.readable(t.diff_add, t.diff_add_strong_bg))
        .bg(t.diff_add_strong_bg)
        .add_modifier(Modifier::BOLD);
    let style_at = |byte: usize| {
        if (preview.old.0..preview.old.1).contains(&byte) {
            old
        } else if (preview.arrow.0..preview.arrow.1).contains(&byte) {
            arrow
        } else if (preview.new.0..preview.new.1).contains(&byte) {
            new
        } else {
            plain
        }
    };
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut run_style: Option<Style> = None;
    let mut column = 0;
    for (byte, c) in preview.text.char_indices() {
        let style = style_at(byte);
        let cells = if c == '\t' {
            tab - column % tab
        } else {
            strop_engine::view::clip::width(c.encode_utf8(&mut [0u8; 4]))
        };
        let next = column + cells;
        if next <= hscroll {
            column = next;
            continue;
        }
        if next > hscroll + width {
            break;
        }
        if run_style.is_some_and(|current| current != style) && !run.is_empty() {
            spans.push(Span::styled(
                std::mem::take(&mut run),
                run_style.unwrap_or(plain),
            ));
        }
        run_style = Some(style);
        if c == '\t' || column < hscroll {
            run.extend(std::iter::repeat_n(' ', next - column.max(hscroll)));
        } else if c.is_control() {
            run.push('\u{fffd}');
        } else {
            run.push(c);
        }
        column = next;
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, run_style.unwrap_or(plain)));
    }
    spans
}

/// The row's text spans: tabs to `tab` stops, `hscroll` cells skipped,
/// at most `width` cells.
pub(super) fn spans(
    t: &Tokens,
    line: &PreviewLine,
    hscroll: usize,
    width: usize,
    tab: usize,
) -> Vec<Span<'static>> {
    let plain = Style::default().fg(t.text);
    let added = Style::default().fg(t.diff_add);
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut run_added = false;
    let mut column = 0;
    for (byte, c) in line.text.char_indices() {
        let is_added = line
            .added
            .iter()
            .any(|&(start, end)| (start..end).contains(&byte));
        let cells = if c == '\t' {
            tab - column % tab
        } else {
            strop_engine::view::clip::width(c.encode_utf8(&mut [0u8; 4]))
        };
        let next = column + cells;
        if next <= hscroll {
            column = next;
            continue;
        }
        if next > hscroll + width {
            break;
        }
        if is_added != run_added && !run.is_empty() {
            let style = if run_added { added } else { plain };
            spans.push(Span::styled(std::mem::take(&mut run), style));
        }
        run_added = is_added;
        if c == '\t' || column < hscroll {
            // a tab, or a wide character cut by the left edge
            run.extend(std::iter::repeat_n(' ', next - column.max(hscroll)));
        } else if c.is_control() {
            run.push('\u{fffd}');
        } else {
            run.push(c);
        }
        column = next;
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, if run_added { added } else { plain }));
    }
    spans
}
