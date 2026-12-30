//! The bottom row: the input owner’s keys, or the file-first modeline.
//! The left side names the file and scope; the right side carries pending
//! keys and live facts ending in the position. Messages have their own row.

use std::borrow::Cow;

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_engine::view::{
    keyrow::{fit, Piece},
    BottomRow, StatusLine,
};

use super::file_name;
use super::style::Tokens;
use strop_engine::view::clip::{clip_end, clip_start, width};

pub(super) mod chip;
mod layout;
mod scope;
#[cfg(test)]
mod tests;

use layout::{Grants, Part};

pub(super) fn render(bottom: Option<&BottomRow>, t: &Tokens, frame: &mut Frame, area: Rect) {
    // no status: no pane, or the command line has the row (0110 §3.1)
    let Some(bottom) = bottom else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return; // a 0-sized resize must not underflow (0027 §2)
    }
    let cells = usize::from(area.width);
    let row;
    let spans = match bottom {
        BottomRow::Keys(keys) => key_spans(fit(keys, area.width), t),
        BottomRow::Status(status) => {
            row = Modeline::gather(status, t);
            match row.fit(cells) {
                Some(grants) => row.spans(t, &grants),
                None => {
                    let (chip, chip_cells) = row.bare(cells);
                    row.bare_spans(t, &chip, chip_cells, cells)
                }
            }
        }
    };
    let rect = Rect {
        y: area.bottom().saturating_sub(1),
        height: 1,
        ..area
    };
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface)),
        rect,
    );
}

pub(super) fn key_spans<'a>(pieces: Vec<Piece<'a>>, t: &Tokens) -> Vec<Span<'a>> {
    let bold = Style::default().fg(t.text).add_modifier(Modifier::BOLD);
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Chip(chip, n) => {
                let (mut label, style) = chip::chip(chip, t);
                label.truncate(n);
                Span::styled(label, style)
            }
            Piece::Gap(n) => Span::raw(" ".repeat(n)),
            Piece::Keys(keys) => Span::styled(keys, bold),
            Piece::Name(name) => Span::styled(name, bold),
            Piece::Quiet(label) => Span::styled(label, Style::default().fg(t.muted)),
            Piece::Position(pos) => {
                Span::styled(pos, t.here(crate::style::AccentRole::PositionText))
            }
            Piece::Recording => Span::styled("REC", Style::default().fg(t.diag.error)),
        })
        .collect()
}

/// The row to lay out: the engine's [`StatusLine`] (reached through
/// `Deref`) and the chip as painted. Width fitting borrows the fields;
/// spans are allocated only for the final row.
struct Modeline<'s> {
    status: &'s StatusLine,
    chip: String, // exactly `chip::WIDTH` cells
    chip_style: Style,
}

impl std::ops::Deref for Modeline<'_> {
    type Target = StatusLine;

    fn deref(&self) -> &StatusLine {
        self.status
    }
}

impl<'s> Modeline<'s> {
    fn gather(status: &'s StatusLine, t: &Tokens) -> Self {
        let (chip, chip_style) = chip::chip(&status.mode_chip, t);
        Self {
            status,
            chip,
            chip_style,
        }
    }

    /// The finished row: the left half, the flexible gap, the right
    /// half. Each part is cut to the cells the plan gave it.
    fn spans<'a>(&'a self, t: &Tokens, grants: &Grants) -> Vec<Span<'a>> {
        let mut row = Row {
            spans: vec![Span::styled(self.chip.as_str(), self.chip_style)],
        };
        self.identity(&mut row, t, grants);
        self.slot(&mut row, t, grants);
        self.counts(&mut row, t, grants);
        self.context(&mut row, t, grants);
        row.pad(layout::SEP);
        row.push(
            format!(
                "{:>line$}:{:<col$}",
                self.line,
                self.col,
                line = self.line_cells(),
                col = self.col_cells()
            ),
            self.position_style(t),
        );
        row.spans
    }

    /// The buffer's name, where it lives and its marks.
    fn identity<'a>(&'a self, row: &mut Row<'a>, t: &Tokens, grants: &Grants) {
        let Some(cells) = grants.get(Part::Name) else {
            return;
        };
        let muted = Style::default().fg(t.muted);
        let warning = Style::default().fg(t.diag.warning);
        row.pad(1);
        if let Some(cells) = grants.get(Part::Namespace) {
            row.push(
                clip_end(&self.namespace, cells.saturating_sub(grants.identity_gap)),
                muted,
            );
            row.pad(grants.identity_gap);
        }
        if let Some(cells) = grants.get(Part::Dir) {
            row.push(clip_start(&self.dir, cells), muted);
        }
        row.push(
            clip_end(&self.name, self.name_cells(cells)),
            file_name::name_style(file_name::Role::Heading, t),
        );
        if self.dirty {
            row.push(" ●", warning);
        }
        if self.readonly {
            row.push(" [RO]", warning);
        }
        if let Some(mark) = &self.multicursor {
            row.pad(1);
            row.push(
                mark.as_str(),
                Style::default()
                    .fg(t.secondary)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    /// The scope chain, then the speculative spec in the flexible gap.
    fn slot<'a>(&'a self, row: &mut Row<'a>, t: &Tokens, grants: &Grants) {
        if let (Some(cells), Some((names, _))) = (grants.get(Part::Scope), &self.scope) {
            row.group();
            scope::draw(row, names, cells, t);
        }
        if let Some(cells) = grants.get(Part::Spec) {
            // Only spare cells go to the slot, never another fact's grant.
            let pad = layout::SLOT.saturating_sub(cells).min(grants.spare());
            row.pad(grants.spare().saturating_sub(pad));
            row.group();
            row.push(
                clip_end(&self.spec, cells),
                Style::default().fg(t.text).add_modifier(Modifier::BOLD),
            );
            row.pad(pad);
        } else {
            row.pad(grants.spare());
        }
    }

    /// What is selected, matched and wrong.
    fn counts<'a>(&'a self, row: &mut Row<'a>, t: &Tokens, grants: &Grants) {
        let warning = Style::default().fg(t.diag.warning);
        let secondary = Style::default().fg(t.secondary);
        if let Some(lines) = self
            .visual_lines
            .filter(|_| grants.get(Part::Visual).is_some())
        {
            row.group();
            row.push(
                format!("{lines} line{}", if lines == 1 { "" } else { "s" }),
                secondary,
            );
        }
        if let Some((current, total)) = self.search.filter(|_| grants.get(Part::Search).is_some()) {
            let cells = layout::digits(total);
            row.group();
            row.push(format!("{current:>cells$}/{total}"), secondary);
        }
        if grants.get(Part::Diag).is_some() {
            row.group();
            if self.errors > 0 {
                row.push(
                    format!("●{}", self.errors),
                    Style::default().fg(t.diag.error),
                );
            }
            if self.warnings > 0 {
                if self.errors > 0 {
                    row.pad(1);
                }
                row.push(format!("▲{}", self.warnings), warning);
            }
        }
        if self.failed_servers > 0 {
            row.group();
            let style = Style::default()
                .fg(t.diag.error)
                .add_modifier(Modifier::BOLD);
            row.push("LSP!", style);
            if self.failed_servers > 1 {
                row.push(self.failed_servers.to_string(), style);
            }
        }
    }

    /// The indent, the recording register and Git.
    fn context<'a>(&'a self, row: &mut Row<'a>, t: &Tokens, grants: &Grants) {
        let muted = Style::default().fg(t.muted);
        if grants.get(Part::Indent).is_some() {
            row.group();
            row.push(self.indent.as_str(), muted);
        }
        if grants.get(Part::Rec).is_some() {
            row.pad(grants.identity_gap);
            row.push(self.rec.as_str(), Style::default().fg(t.diag.error));
        }
        if let Some(cells) = grants.get(Part::Git) {
            let marks = self.git.mark_cells();
            row.group();
            row.push(
                clip_end(self.git.label(), cells.saturating_sub(marks)),
                muted,
            );
            if self.git.worktree_dirty() {
                row.push("*", muted);
            }
            if self.git.staged() {
                row.push("+", muted);
            }
        }
    }

    fn position_style(&self, t: &Tokens) -> Style {
        t.here(crate::style::AccentRole::PositionText)
    }

    fn bare_spans(
        &self,
        t: &Tokens,
        chip: &str,
        chip_cells: usize,
        cells: usize,
    ) -> Vec<Span<'static>> {
        let mut spans = Vec::new();
        if chip_cells >= 1 {
            // the leading cells carry the safety marks: cut, never elide
            let shown: String = unicode_segmentation::UnicodeSegmentation::graphemes(chip, true)
                .scan(0usize, |used, grapheme| {
                    *used = used.saturating_add(width(grapheme));
                    (*used <= chip_cells).then_some(grapheme)
                })
                .collect();
            spans.push(Span::styled(shown, self.chip_style));
        }
        spans.push(Span::styled(
            clip_end(
                &format!("{}:{}", self.line, self.col),
                cells.saturating_sub(chip_cells),
            )
            .into_owned(),
            self.position_style(t),
        ));
        spans
    }

    fn has_file(&self) -> bool {
        !self.dir.is_empty()
            || !self.name.is_empty()
            || self.dirty
            || self.readonly
            || self.multicursor.is_some()
    }

    fn show_diag(&self) -> bool {
        self.errors > 0 || self.warnings > 0
    }
}

/// The row under construction: spans, with the spacing scale's
/// distances as the only way to add blank cells.
struct Row<'a> {
    spans: Vec<Span<'a>>,
}

impl<'a> Row<'a> {
    fn push(&mut self, text: impl Into<Cow<'a, str>>, style: Style) {
        self.spans.push(Span::styled(text, style));
    }

    fn pad(&mut self, cells: usize) {
        if cells > 0 {
            self.spans.push(Span::raw(" ".repeat(cells)));
        }
    }

    /// The separator before a group.
    fn group(&mut self) {
        self.pad(layout::SEP);
    }
}
