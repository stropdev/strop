//! The tab line (plans/0113 §5): row 0 of the screen, only while there are
//! two or more tab pages. A band on the modeline's plane (`bg.surface`);
//! the current label alone sits on the text background, the label of the
//! panes below it (0103 §4.3). The active name is accented; no close mark, nothing on the
//! right. What the row says, and where each label is, is decided by
//! `strop_engine::view::tabline`, which the mouse reads too.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_engine::view::tabline::{runs, tabs, Part};
use strop_engine::view::TabLine;

use super::style::Tokens;

pub(super) fn render(line: &TabLine, t: &Tokens, frame: &mut Frame, area: Rect) {
    if line.tabs.len() < 2 || area.width == 0 || area.height == 0 {
        return;
    }
    let spans: Vec<Span> = runs(&tabs(line), line.current, usize::from(area.width))
        .into_iter()
        .map(|run| {
            let (text, part, here) = (run.text, run.part, run.here);
            let bg = if here { t.base } else { t.surface };
            let ink = if here { t.text } else { t.muted };
            let style = match part {
                Part::Plain => Style::default().fg(ink),
                Part::Name if here => t.here(crate::style::AccentRole::ActiveTab),
                Part::Name => Style::default().fg(ink).add_modifier(Modifier::BOLD),
                Part::Unsaved => Style::default().fg(t.diag.warning),
                Part::More => Style::default().fg(t.faint),
            };
            Span::styled(text, style.bg(bg))
        })
        .collect();
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface)),
        Rect { height: 1, ..area },
    );
}
