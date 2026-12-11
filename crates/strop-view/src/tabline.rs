//! The tab line (plans/0113 §5): row 0 of the screen, only while there are
//! two or more tab pages. A band on the modeline's plane (`bg.surface`);
//! the current label alone sits on the text background, the label of the
//! panes below it (0103 §4.3). A label is ` N name[ +k][ ●] `: the tab
//! page's number, the last component of what its current pane shows, how
//! many more panes it holds, and whether one of them shows unsaved
//! changes. No accent, no close mark, nothing on the right.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_paint::TabLine;

use super::clip::{clip_end, width};
use super::style::Tokens;
use strop_kernel::tabline::{self as kernel, Fit, Label};

/// One tab page as the row shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Tab {
    pub number: String,
    pub name: String,
    /// The name's width in cells, measured once where the tab is built.
    pub name_width: usize,
    /// More panes than the one named.
    pub more: usize,
    pub unsaved: bool,
}

impl Tab {
    pub(super) fn new(number: String, name: String, more: usize, unsaved: bool) -> Self {
        let name_width = width(&name);
        Self {
            number,
            name,
            name_width,
            more,
            unsaved,
        }
    }

    /// The label as rule 6 measures it: ` N`, ` +k`, ` ●` and the closing
    /// blank, then the name.
    fn label(&self) -> Label {
        let more = if self.more > 0 {
            self.more.to_string().len().saturating_add(2)
        } else {
            0
        };
        let unsaved = if self.unsaved { 2 } else { 0 };
        Label {
            base: self
                .number
                .len()
                .saturating_add(more)
                .saturating_add(unsaved)
                .saturating_add(2),
            name: self.name_width,
        }
    }
}

/// Rule 6 (the proved `strop_kernel::tabline::fit`): every label whole;
/// else names cut, 24 cells down to 6; else the others short and the
/// current name cut the same way; else a run of short labels around the
/// current one, `‹` `›` where tab pages go on.
pub(super) fn fit(tabs: &[Tab], current: usize, columns: usize) -> Fit {
    let labels: Vec<Label> = tabs.iter().map(Tab::label).collect();
    kernel::fit(&labels, current, columns)
}

/// What a run of cells on the row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// The number, `+k` and the blanks around them.
    Plain,
    Name,
    Unsaved,
    /// `‹` or `›`.
    More,
}

/// The row as runs of text: `(text, part, on the current label)`.
pub(super) fn runs(tabs: &[Tab], current: usize, columns: usize) -> Vec<(String, Part, bool)> {
    let fit = fit(tabs, current, columns);
    let mut runs = Vec::new();
    if fit.first > 0 {
        runs.push(("‹".to_owned(), Part::More, false));
    }
    for (index, tab) in tabs.iter().enumerate().take(fit.end).skip(fit.first) {
        let here = index == current;
        let mut plain = format!(" {}", tab.number);
        if kernel::named(fit, index, current) {
            plain.push(' ');
            runs.push((plain, Part::Plain, here));
            runs.push((clip_end(&tab.name, fit.cap).into_owned(), Part::Name, here));
            plain = String::new();
        }
        if tab.more > 0 {
            plain.push_str(&format!(" +{}", tab.more));
        }
        if tab.unsaved {
            runs.push((plain, Part::Plain, here));
            runs.push((" ●".to_owned(), Part::Unsaved, here));
            plain = String::new();
        }
        plain.push(' ');
        runs.push((plain, Part::Plain, here));
    }
    if fit.end < tabs.len() {
        runs.push(("›".to_owned(), Part::More, false));
    }
    runs
}

pub(super) fn render(line: &TabLine, t: &Tokens, frame: &mut Frame, area: Rect) {
    if line.tabs.len() < 2 || area.width == 0 || area.height == 0 {
        return;
    }
    let tabs: Vec<Tab> = line
        .tabs
        .iter()
        .map(|entry| {
            Tab::new(
                entry.number.to_string(),
                entry.name.clone(),
                entry.more,
                entry.unsaved,
            )
        })
        .collect();
    let spans: Vec<Span> = runs(&tabs, line.current, usize::from(area.width))
        .into_iter()
        .map(|(text, part, here)| {
            let bg = if here { t.base } else { t.surface };
            let ink = if here { t.text } else { t.muted };
            let style = match part {
                Part::Plain => Style::default().fg(ink),
                Part::Name => Style::default().fg(ink).add_modifier(Modifier::BOLD),
                Part::Unsaved => Style::default().fg(t.warning),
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
