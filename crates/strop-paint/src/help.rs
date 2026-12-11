//! The help page's model: one [`LineKind`] per buffer line, so the
//! renderer reads a row's shape instead of guessing it from the text.
//! The engine's builder writes it beside the help buffer.

use std::ops::Range;

/// What a row's key cell holds, so the renderer knows how to read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    /// Keys as typed (`space f`, `ctrl-w h / j`).
    Keys,
    /// A command's usage (`:bd[elete][!] [number]`).
    Command,
    /// A query filter (`language:rust`).
    Filter,
    /// Words, not typed (`scope`, a language name).
    Label,
}

/// What one line of the help is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineKind {
    /// The first line: every section's name.
    Tabs,
    /// `strop {version}` and how to use the page; the byte ranges of
    /// its key runs.
    Hints {
        keys: Vec<Range<usize>>,
    },
    /// `━ Title ━`: a section of the page.
    TabHeading,
    /// `─ Title ─`: a part of a section.
    Heading,
    /// A row: what its key cell is, the cell's bytes (unpadded).
    Entry {
        cell: Cell,
        keys: Range<usize>,
        planned: bool,
    },
    /// A description's wrapped rest.
    Continuation {
        planned: bool,
    },
    Blank,
}

/// One section of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub title: &'static str,
    /// The name's bytes on the first line.
    pub name: Range<usize>,
    /// The line of its `━ Title ━` heading.
    pub heading: usize,
}

/// The help page beside its buffer: one kind per buffer line.
#[derive(Debug, Clone, Default)]
pub struct HelpPage {
    pub tabs: Vec<Tab>,
    pub lines: Vec<LineKind>,
}

impl HelpPage {
    /// The section that holds `line` (§4.1): on the first line the name
    /// at or left of the byte, above the first heading the first.
    pub fn tab_at(&self, line: usize, byte_in_line: usize) -> usize {
        let held = |tab: &Tab| {
            if line == 0 {
                tab.name.start <= byte_in_line
            } else {
                tab.heading <= line
            }
        };
        self.tabs.iter().rposition(held).unwrap_or(0)
    }

    /// The section titled `name`, case-insensitively.
    pub fn tab_named(&self, name: &str) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.title.eq_ignore_ascii_case(name.trim()))
    }
}
