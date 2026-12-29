//! First-launch welcome screen (#451): borderless, tilde-free, showing the
//! starting keys, `:w` and `:q`, an optional Git summary, and an optional
//! "Last here" entry opened by pressing `enter`.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;
use strop_engine::view::clip::{clip_end, clip_start, width};
use strop_engine::view::{WelcomeLastHere, WelcomeView};

use super::style::Tokens;

const TAGLINE: &str = "Vim's keys. Nothing to configure.";
const KEY_COL: usize = 12;
const GIT_SUMMARY_COL: usize = 34;

const START_KEYS: &[(&str, &str)] = &[
    ("space f", "find a file"),
    ("space /", "search the project"),
    ("space e", "browse this folder"),
    ("space g g", "git status"),
    ("space ?", "every key"),
];

const EXIT_KEYS: &[(&str, &str)] = &[
    (":w", "save"),
    (":q", "quit"),
    ("ctrl-z", "suspend to shell"),
];

/// Paint the welcome screen across the active pane area. Every card, the echo
/// row and the statusline paint after this layer, never under it.
pub(crate) fn render(view: Option<&WelcomeView>, t: &Tokens, frame: &mut Frame, area: Rect) {
    let Some(welcome) = view else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(t.base));
    if area.width < 20 || area.height < 6 {
        return;
    }
    let full_height = if welcome.last_here.is_some() { 16 } else { 12 };
    let spacious = usize::from(area.height) >= full_height;
    let max_width = usize::from(area.width.saturating_sub(2)).max(1);
    let (lines, content_width) = build_lines(welcome, t, max_width, spacious);
    let block_w = u16::try_from(content_width)
        .unwrap_or(area.width)
        .min(area.width);
    let block_h = u16::try_from(lines.len())
        .unwrap_or(area.height)
        .min(area.height);
    let x = area
        .x
        .saturating_add(area.width.saturating_sub(block_w) >> 1);
    let y = area
        .y
        .saturating_add(area.height.saturating_sub(block_h) >> 1);
    let rect = Rect {
        x,
        y,
        width: block_w,
        height: block_h,
    };
    frame.render_widget(Paragraph::new(lines), rect);
}

#[derive(Default)]
struct Block {
    lines: Vec<Line<'static>>,
    widest: usize,
}

impl Block {
    fn push(&mut self, line: Line<'static>, line_width: usize) {
        self.widest = self.widest.max(line_width);
        self.lines.push(line);
    }

    fn blanks(&mut self, count: usize) {
        for _ in 0..count {
            self.lines.push(Line::from(""));
        }
    }
}

fn build_lines(
    welcome: &WelcomeView,
    t: &Tokens,
    max_width: usize,
    spacious: bool,
) -> (Vec<Line<'static>>, usize) {
    let mut block = Block::default();

    let (title, title_w) = header_line(welcome.version, t, max_width);
    block.push(title, title_w);
    let tagline = clip_end(TAGLINE, max_width).into_owned();
    let tagline_w = width(&tagline);
    block.push(
        Line::from(Span::styled(tagline, Style::default().fg(t.secondary))),
        tagline_w,
    );
    block.blanks(if spacious { 2 } else { 1 });

    for &(key, desc) in START_KEYS {
        let note = (key == "space g g")
            .then_some(welcome.git_summary.as_deref())
            .flatten()
            .filter(|text| !text.is_empty());
        let (line, line_w) = key_line(key, desc, note, t, max_width);
        block.push(line, line_w);
    }
    block.blanks(1);
    for &(key, desc) in EXIT_KEYS {
        let (line, line_w) = key_line(key, desc, None, t, max_width);
        block.push(line, line_w);
    }

    if let Some(last) = welcome.last_here.as_ref() {
        block.blanks(if spacious { 2 } else { 1 });
        let heading = clip_end("Last here", max_width).into_owned();
        let heading_w = width(&heading);
        block.push(
            Line::from(Span::styled(heading, Style::default().fg(t.muted))),
            heading_w,
        );
        let (line, line_w) = last_here_line(last, t, max_width);
        block.push(line, line_w);
    }

    (block.lines, block.widest.min(max_width))
}

fn header_line(version: &str, t: &Tokens, max_width: usize) -> (Line<'static>, usize) {
    let brand = "strop";
    let brand_w = width(brand);
    let version_budget = max_width.saturating_sub(brand_w.saturating_add(1));
    let mut spans = vec![Span::styled(
        brand,
        Style::default().fg(t.text).add_modifier(Modifier::BOLD),
    )];
    let mut used = brand_w;
    if !version.is_empty() && version_budget > 0 {
        let shown = clip_end(version, version_budget).into_owned();
        let shown_w = width(&shown);
        spans.push(Span::raw(" "));
        spans.push(Span::styled(shown, Style::default().fg(t.muted)));
        used = used.saturating_add(1).saturating_add(shown_w);
    }
    (Line::from(spans), used)
}

fn key_line(
    key: &'static str,
    desc: &'static str,
    note: Option<&str>,
    t: &Tokens,
    max_width: usize,
) -> (Line<'static>, usize) {
    let key_w = width(key);
    let pad = KEY_COL.saturating_sub(key_w).max(1);
    let desc_start = key_w.saturating_add(pad);
    let desc_budget = max_width.saturating_sub(desc_start);
    let desc_text = clip_end(desc, desc_budget).into_owned();
    let desc_w = width(&desc_text);
    let mut spans = vec![
        Span::styled(
            key,
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(pad)),
        Span::styled(desc_text, Style::default().fg(t.secondary)),
    ];
    let mut used = desc_start.saturating_add(desc_w);
    if let Some(note) = note {
        let note_w = width(note);
        let preferred_gap = GIT_SUMMARY_COL.saturating_sub(used);
        let gap = if used.saturating_add(preferred_gap).saturating_add(note_w) <= max_width
            && preferred_gap >= 2
        {
            Some(preferred_gap)
        } else if used.saturating_add(3).saturating_add(note_w) <= max_width {
            Some(3)
        } else {
            None
        };
        if let Some(gap) = gap {
            spans.push(Span::raw(" ".repeat(gap)));
            spans.push(Span::styled(note.to_owned(), Style::default().fg(t.muted)));
            used = used.saturating_add(gap).saturating_add(note_w);
        }
    }
    (Line::from(spans), used)
}

fn last_here_line(last: &WelcomeLastHere, t: &Tokens, max_width: usize) -> (Line<'static>, usize) {
    let key = "enter";
    let key_w = width(key);
    let pad = KEY_COL.saturating_sub(key_w).max(1);
    let start = key_w.saturating_add(pad);
    let budget = max_width.saturating_sub(start);
    let mut spans = vec![
        Span::styled(
            key,
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ".repeat(pad)),
    ];
    if budget == 0 {
        return (Line::from(spans), start);
    }

    let line_tag = format!(":{}", last.line.max(1));
    let more_tag = match last.more_buffers {
        0 => String::new(),
        1 => "   and 1 more buffer".into(),
        count => format!("   and {count} more buffers"),
    };
    let dir_w = width(&last.dir);
    let name_w = width(&last.name);
    let line_w = width(&line_tag);
    let more_w = width(&more_tag);
    let full_w = dir_w
        .saturating_add(name_w)
        .saturating_add(line_w)
        .saturating_add(more_w);

    let used = if full_w <= budget {
        if !last.dir.is_empty() {
            spans.push(Span::styled(last.dir.clone(), Style::default().fg(t.muted)));
        }
        spans.push(Span::styled(last.name.clone(), Style::default().fg(t.text)));
        spans.push(Span::styled(
            format!("{line_tag}{more_tag}"),
            Style::default().fg(t.muted),
        ));
        full_w
    } else if dir_w.saturating_add(name_w).saturating_add(line_w) <= budget {
        if !last.dir.is_empty() {
            spans.push(Span::styled(last.dir.clone(), Style::default().fg(t.muted)));
        }
        spans.push(Span::styled(last.name.clone(), Style::default().fg(t.text)));
        spans.push(Span::styled(line_tag, Style::default().fg(t.muted)));
        dir_w.saturating_add(name_w).saturating_add(line_w)
    } else if name_w.saturating_add(line_w) <= budget {
        let dir_budget = budget.saturating_sub(name_w.saturating_add(line_w));
        let shown_dir = if !last.dir.is_empty() && dir_budget >= 2 {
            clip_start(&last.dir, dir_budget).into_owned()
        } else {
            String::new()
        };
        let shown_dir_w = width(&shown_dir);
        if !shown_dir.is_empty() {
            spans.push(Span::styled(shown_dir, Style::default().fg(t.muted)));
        }
        spans.push(Span::styled(last.name.clone(), Style::default().fg(t.text)));
        spans.push(Span::styled(line_tag, Style::default().fg(t.muted)));
        shown_dir_w.saturating_add(name_w).saturating_add(line_w)
    } else {
        let combined = format!("{}{line_tag}", last.name);
        let clipped = clip_end(&combined, budget).into_owned();
        let clipped_w = width(&clipped);
        spans.push(Span::styled(clipped, Style::default().fg(t.text)));
        clipped_w
    };

    (Line::from(spans), start.saturating_add(used))
}
