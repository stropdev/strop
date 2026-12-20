//! The modeline (0032, 0088 §2, 0098): one quiet row on the surface
//! plane at the terminal's bottom edge.
//!
//! `  NORMAL    main*  crates/strop/src/render/statusline.rs ●  impl Modeline › gather     d2        LSP!  ●1 ▲2   17%   98:9  `
//!
//! The left half says what this is: a fixed 10-cell mode chip, so the
//! path never jumps; recording; branch; file; the breadcrumb — the
//! symbols that contain the cursor, outer to inner, in a slot as wide as
//! the file's widest (0107). The right half says what
//! is happening: the pending keys in their slot (the grammar's spec
//! footer, in the accent — 0001 §4), then diagnostics only when
//! non-zero, a 4-cell `LSP!` badge only on failure, `Spaces:N` only
//! when it differs from the configured default, and where the cursor
//! is, in fixed-width fields. Messages never live here: they have their
//! own echo row (`render/echo.rs`).
//!
//! Distances come from one scale (0098 §3.1): marks are glued to their
//! owner, one cell parts the members of a group, two cells part groups.
//! Every width is a display cell, never a character. Which part gives
//! way under pressure is `layout.rs`'s one table: the lowest part
//! shrinks to its floor before it is dropped — the directory first, the
//! filename last. Service failures keep their badge through every
//! degradation, including the chip-and-position-only fallback.

use std::borrow::Cow;

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use strop_paint::StatusLine;

use super::card::{hint_spans, Hint};
use super::file_name;
use super::style::Tokens;
use strop_paint::clip::{clip_end, clip_start, width};

pub(super) mod chip;
mod layout;
mod scope;
mod services;
#[cfg(test)]
mod tests;

use layout::{Grants, Part};

pub(super) fn render(status: Option<&StatusLine>, t: &Tokens, frame: &mut Frame, area: Rect) {
    // no status: no pane, or the command line has the row (0110 §3.1)
    let Some(status) = status else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return; // a 0-sized resize must not underflow (0027 §2)
    }
    let cells = usize::from(area.width);
    let row = Modeline::gather(status, t);
    let spans = match row.fit(cells) {
        Some(grants) => row.spans(t, &grants),
        None => {
            let (chip, chip_cells) = row.bare(cells);
            row.bare_spans(t, &chip, chip_cells, cells)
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

/// The row to lay out: the engine's [`StatusLine`] (reached through
/// `Deref`) and the chip as painted. Width fitting borrows the fields;
/// spans are allocated only for the final row.
struct Modeline<'s> {
    status: &'s StatusLine,
    chip: String, // exactly `chip::WIDTH` cells
    chip_color: Color,
}

impl std::ops::Deref for Modeline<'_> {
    type Target = StatusLine;

    fn deref(&self) -> &StatusLine {
        self.status
    }
}

impl<'s> Modeline<'s> {
    fn gather(status: &'s StatusLine, t: &Tokens) -> Self {
        let (chip, chip_color) = chip::chip(&status.mode_chip, t);
        Self {
            status,
            chip,
            chip_color,
        }
    }

    /// The finished row: the left half, the flexible gap, the right
    /// half. Each part is cut to the cells the plan gave it.
    fn spans<'a>(&'a self, t: &Tokens, grants: &Grants) -> Vec<Span<'a>> {
        let muted = Style::default().fg(t.muted);
        let warning = Style::default().fg(t.warning);
        let mut row = Row {
            spans: vec![self.chip_span(t, self.chip.as_str())],
        };
        if grants.get(Part::Rec).is_some() {
            row.group();
            row.push(
                self.rec.as_str(),
                Style::default().fg(t.error).add_modifier(Modifier::BOLD),
            );
        }
        if let Some(cells) = grants.get(Part::Git) {
            let marks =
                usize::from(self.worktree_dirty).saturating_add(usize::from(self.staged_mark));
            row.group();
            row.push(
                clip_end(&self.git_context, cells.saturating_sub(marks)),
                muted,
            );
            if self.worktree_dirty {
                row.push("*", warning);
            }
            if self.staged_mark {
                row.push("+", warning);
            }
        }
        if let Some(cells) = grants.get(Part::Name) {
            row.group();
            if let Some(cells) = grants.get(Part::Namespace) {
                row.push(clip_end(&self.namespace, cells.saturating_sub(1)), muted);
                row.pad(1);
            }
            // the file-name idiom (0088 §2 "File names"), row weight:
            // the modeline is one quiet row, not a heading
            if let Some(cells) = grants.get(Part::Dir) {
                row.push(clip_start(&self.dir, cells), file_name::dir_style(t));
            }
            row.push(
                clip_end(&self.name, self.name_cells(cells)),
                file_name::name_style(file_name::Role::Row, t),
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
        if let (Some(cells), Some((names, _))) = (grants.get(Part::Scope), &self.scope) {
            row.group();
            scope::draw(&mut row, names, cells, t);
        }
        row.pad(grants.spare());
        if let Some(cells) = grants.get(Part::Spec) {
            row.group();
            row.push(clip_end(&self.spec, cells), Style::default().fg(t.accent));
            // typed keys grow to the right inside their slot
            row.pad(grants.get(Part::SlotPad).unwrap_or(0));
        }
        if grants.get(Part::Attention).is_some() {
            for badge in &self.attention {
                row.group();
                row.push(*badge, warning);
            }
        }
        if let Some(cells) = grants.get(Part::Hints) {
            let hints: Vec<Hint<'_>> = self
                .hints
                .iter()
                .take(self.hints_shown(cells))
                .map(|(key, desc)| Hint { key, desc })
                .collect();
            let mut spans = hint_spans(&hints, usize::MAX, t);
            // drop the footer's own edge padding: groups here are parted
            // by the row's separator like every other group
            spans.pop();
            let used: usize = spans.iter().skip(1).map(|span| width(&span.content)).sum();
            row.group();
            row.spans.extend(spans.into_iter().skip(1));
            row.pad(cells.saturating_sub(used));
        }
        if let Some(badge) = self
            .services
            .as_ref()
            .filter(|_| grants.get(Part::Services).is_some())
        {
            row.group();
            row.spans.push(services::span(badge, t));
        }
        if grants.get(Part::Diag).is_some() {
            row.group();
            if self.errors > 0 {
                row.push(format!("●{}", self.errors), Style::default().fg(t.error));
            }
            if self.warnings > 0 {
                if self.errors > 0 {
                    row.pad(1);
                }
                row.push(format!("▲{}", self.warnings), warning);
            }
        }
        if grants.get(Part::Indent).is_some() {
            row.group();
            row.push(self.indent.as_str(), muted);
        }
        if let Some((current, total)) = self.search.filter(|_| grants.get(Part::Search).is_some()) {
            let cells = layout::digits(total);
            row.group();
            row.push(format!("{current:>cells$}/{total}"), muted);
        }
        if let Some(percent) = self.percent.filter(|_| grants.get(Part::Percent).is_some()) {
            row.group();
            row.push(format!("{percent:>3}%"), muted);
        }
        // Borrow one separator cell for the leading edge of the position
        // chip. The digits, colon and every other field stay put.
        let lead = if self.source_position { " " } else { "" };
        row.pad(layout::SEP.saturating_sub(lead.len()));
        row.push(
            format!(
                "{lead}{:>line$}:{:<col$}",
                self.line,
                self.col,
                line = self.line_cells(),
                col = self.col_cells()
            ),
            self.position_style(t),
        );
        row.spans
    }

    fn position_style(&self, t: &Tokens) -> Style {
        if self.source_position {
            t.source_position()
        } else {
            Style::default().fg(t.secondary)
        }
    }

    fn chip_span<'a>(&self, t: &Tokens, text: impl Into<Cow<'a, str>>) -> Span<'a> {
        Span::styled(
            text,
            Style::default()
                .fg(t.on_accent)
                .bg(self.chip_color)
                .add_modifier(Modifier::BOLD),
        )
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
            spans.push(self.chip_span(t, shown));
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
