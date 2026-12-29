//! The tab line (plans/0113 §5): row 0 of the screen, only while there are
//! two or more tab pages. A label is ` N name[ +k][ ●] `: the tab page's
//! number, the last component of what its current pane shows, how many more
//! panes it holds, and whether one of them shows unsaved changes.
//!
//! The row is decided here, as runs of text. The painter draws the runs and
//! the mouse (`tab_at`) reads the same runs, so a click and a drawn label
//! cannot disagree (mouse RFC, #360).

use crate::view::tabline_fit::{self as fit_algo, Fit, Label};

use crate::view::clip::{clip_end, width};
use crate::view::TabLine;

/// One tab page as the row shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub number: String,
    pub name: String,
    /// The name's width in cells, measured once where the tab is built.
    pub name_width: usize,
    /// More panes than the one named.
    pub more: usize,
    pub unsaved: bool,
}

impl Tab {
    pub fn new(number: String, name: String, more: usize, unsaved: bool) -> Self {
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

/// The tab pages of a [`TabLine`] as the row measures them.
pub fn tabs(line: &TabLine) -> Vec<Tab> {
    line.tabs
        .iter()
        .map(|entry| {
            Tab::new(
                entry.number.to_string(),
                entry.name.clone(),
                entry.more,
                entry.unsaved,
            )
        })
        .collect()
}

/// Rule 6 (`crate::view::tabline_fit::fit`): every label whole;
/// else names cut, 24 cells down to 6; else the others short and the
/// current name cut the same way; else a run of short labels around the
/// current one, `‹` `›` where tab pages go on.
pub fn fit(tabs: &[Tab], current: usize, columns: usize) -> Fit {
    let labels: Vec<Label> = tabs.iter().map(Tab::label).collect();
    fit_algo::fit(&labels, current, columns)
}

/// What a run of cells on the row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The number, `+k` and the blanks around them.
    Plain,
    Name,
    Unsaved,
    /// `‹` or `›`.
    More,
}

/// One run of the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub part: Part,
    /// On the current label.
    pub here: bool,
    /// The tab page a click on the run picks; `None` on `‹` and `›`.
    pub tab: Option<usize>,
}

/// The row as runs of text.
pub fn runs(tabs: &[Tab], current: usize, columns: usize) -> Vec<Run> {
    let fit = fit(tabs, current, columns);
    let mut runs = Vec::new();
    let mut push = |text: String, part: Part, here: bool, tab: Option<usize>| {
        runs.push(Run {
            text,
            part,
            here,
            tab,
        });
    };
    if fit.first > 0 {
        push("‹".to_owned(), Part::More, false, None);
    }
    for (index, tab) in tabs.iter().enumerate().take(fit.end).skip(fit.first) {
        let here = index == current;
        let at = Some(index);
        let mut plain = format!(" {}", tab.number);
        if fit_algo::named(fit, index, current) {
            plain.push(' ');
            push(plain, Part::Plain, here, at);
            push(
                clip_end(&tab.name, fit.cap).into_owned(),
                Part::Name,
                here,
                at,
            );
            plain = String::new();
        }
        if tab.more > 0 {
            plain.push_str(&format!(" +{}", tab.more));
        }
        if tab.unsaved {
            push(plain, Part::Plain, here, at);
            push(" ●".to_owned(), Part::Unsaved, here, at);
            plain = String::new();
        }
        plain.push(' ');
        push(plain, Part::Plain, here, at);
    }
    if fit.end < tabs.len() {
        push("›".to_owned(), Part::More, false, None);
    }
    runs
}

/// The tab page whose label covers screen column `column` of a row of
/// `columns` cells; `None` on an arrow, past the last label, or when there
/// is no tab line (fewer than two tab pages).
pub fn tab_at(line: &TabLine, columns: usize, column: usize) -> Option<usize> {
    if line.tabs.len() < 2 {
        return None;
    }
    let mut from = 0usize;
    for run in runs(&tabs(line), line.current, columns) {
        let to = from.saturating_add(width(&run.text));
        if column < to {
            return if column >= from && column < columns {
                run.tab
            } else {
                None
            };
        }
        from = to;
    }
    None
}
