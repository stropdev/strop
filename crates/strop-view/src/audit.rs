//! What must hold of every frame, whatever it shows (#1200). Each plate's
//! scene is audited in every palette at every design width; a frame that
//! breaks a rule fails its test and says where.
use std::fmt::Write;

use ratatui::buffer::{Buffer, Cell};
use ratatui::style::{Color, Modifier};
use strop_engine::view::keyrow::{BottomRow, KeyRow};

use crate::editor::Editor;
use crate::style::roles::inks;
use crate::style::Tokens;
use crate::theme_tests::contrast;

pub(crate) const WIDTHS: [u16; 6] = [48, 60, 80, 100, 120, 140];

/// Glyphs that draw a line or a mark; they carry no words.
const DRAWN: &str = "─━│┃┄┆╌╭╮╰╯├┤┬┴┼┏┓┗┛┣┫▁▂▃▄▅▆▇█▉▊▋▌▍▎▏▐░▒·⋯";

struct Audit<'a> {
    t: &'a Tokens,
    grid: &'a Buffer,
    broken: Vec<String>,
}

/// The rules a grid of cells must keep on its own.
pub(crate) fn assert_frame(name: &str, t: &Tokens, grid: &Buffer) {
    let mut audit = Audit::new(t, grid);
    audit.cells();
    audit.finish(name);
}

/// As [`assert_frame`], and what the editor's state says must be on it.
pub(crate) fn assert_editor(name: &str, t: &Tokens, grid: &Buffer, editor: &Editor) {
    let mut audit = Audit::new(t, grid);
    audit.cells();
    if let Some(BottomRow::Keys(row)) = strop_engine::editor::paint_view::bottom_row(editor) {
        audit.key_row(&row);
    }
    if editor.picker_open() {
        audit.list();
    }
    audit.finish(name);
}

impl<'a> Audit<'a> {
    fn new(t: &'a Tokens, grid: &'a Buffer) -> Self {
        Self {
            t,
            grid,
            broken: Vec::new(),
        }
    }

    fn fail(&mut self, rule: &str, (x, y): (u16, u16), why: impl std::fmt::Display) {
        self.broken.push(format!("{rule} at {x},{y}: {why}"));
    }

    fn finish(self, name: &str) {
        if self.broken.is_empty() {
            return;
        }
        let mut out = format!(
            "{name} in {}: {} broken rules",
            self.t.id.name(),
            self.broken.len()
        );
        for broken in self.broken.iter().take(8) {
            let _ = write!(out, "\n  {broken}");
        }
        panic!(
            "{out}\n\n{}",
            crate::grid_text(self.grid, self.grid.area.height)
        );
    }

    fn cells(&mut self) {
        let area = self.grid.area;
        for y in 0..area.height {
            let mut covered = 0;
            for x in 0..area.width {
                let cell = &self.grid[(x, y)];
                if covered > 0 {
                    covered -= 1;
                    continue;
                }
                covered = self.glyph(cell, (x, y));
                if !crate::golden::blank(cell) {
                    self.legible(cell, (x, y));
                }
                self.accent(cell, (x, y));
            }
        }
    }

    /// INV-GRID: printable, and a wide glyph has all its cells. Returns how
    /// many cells after this one it covers.
    fn glyph(&mut self, cell: &Cell, (x, y): (u16, u16)) -> u16 {
        let symbol = cell.symbol();
        if symbol.chars().any(char::is_control) {
            self.fail("GRID", (x, y), format!("control character {symbol:?}"));
        }
        let covers = ratatui::text::Span::raw(symbol).width().max(1) as u16 - 1;
        if x + covers >= self.grid.area.width {
            self.fail("GRID", (x, y), format!("{symbol:?} is cut in half"));
        }
        covers
    }

    /// INV-CONTRAST: words read at 4.5:1 on the plane they are painted on,
    /// quiet ones and lone marks (`~`, `⋮`, `›`) at 3:1. Drawn lines are not
    /// words; a pane dimmed behind a dock is inactive.
    fn legible(&mut self, cell: &Cell, at: (u16, u16)) {
        if cell.symbol().chars().all(|glyph| DRAWN.contains(glyph)) {
            return;
        }
        let ink = inks(self.t, cell.fg, cell.bg).ink();
        if ink.as_deref().is_some_and(|ink| ink.starts_with("dim("))
            || matches!((cell.fg, cell.bg), (Color::Reset, _) | (_, Color::Reset))
        {
            return;
        }
        let quiet = matches!(
            ink.as_deref(),
            Some("muted" | "syn_comment" | "faint" | "guide")
        );
        let ratio = contrast(cell.fg, cell.bg);
        if ratio < if quiet { 3.0 } else { 4.5 } {
            self.fail(
                "CONTRAST",
                at,
                format!("{:?} in {ink:?} is {ratio:.2}:1", cell.symbol()),
            );
        }
    }

    /// INV-ACCENT: the accent marks where you are and nothing else (A6).
    fn accent(&mut self, cell: &Cell, at: (u16, u16)) {
        let accent = crate::style::color(self.t.id.palette().accent);
        let glyph = cell.symbol();
        let number = glyph.trim().is_empty() || glyph.bytes().all(|byte| byte.is_ascii_digit());
        if cell.bg == accent && !number {
            self.fail("ACCENT", at, format!("{glyph:?} on the accent"));
        }
        let mark = matches!(glyph, "▌" | "▏" | "❯" | "╭" | "╰" | "│" | ":");
        let tab = at.1 == 0 && cell.modifier.contains(Modifier::BOLD);
        if cell.fg == accent && !number && !mark && !tab {
            self.fail("ACCENT", at, format!("{glyph:?} in the accent"));
        }
    }

    fn row(&self, y: u16) -> String {
        crate::row_symbols(self.grid, y).collect()
    }

    /// INV-KEYCAP: each key shown is a whole chord beside its whole label.
    fn key_row(&mut self, row: &KeyRow) {
        let y = self.grid.area.height - 1;
        let painted = self.row(y);
        let mut rest = painted.as_str();
        let mut shown = 0;
        for hint in &row.hints {
            let full = (hint.keys, hint.label.as_ref());
            let found = [Some(full), hint.short]
                .into_iter()
                .flatten()
                .filter_map(|(keys, label)| {
                    let pair = format!(" {keys} {label} ");
                    let padded = format!("{rest} ");
                    padded.find(&pair).map(|start| start + pair.len() - 1)
                })
                .min();
            if let Some(end) = found {
                shown += 1;
                rest = rest.get(end..).unwrap_or_default();
            }
        }
        let keys = self.bold_words(y);
        for word in keys {
            let known = row
                .hints
                .iter()
                .any(|hint| word == hint.keys || hint.short.is_some_and(|(keys, _)| word == keys));
            let other = [&row.pending, &row.position, &row.right]
                .into_iter()
                .flatten()
                .chain(row.context.iter().map(|(name, _)| name))
                .any(|text| text.contains(word.as_str()));
            if !known && !other && word != "REC" {
                self.fail("KEYCAP", (0, y), format!("{word:?} is no whole key"));
            }
        }
        if shown == 0 && row.hints.iter().any(|hint| hint.rank == 0) && self.grid.area.width >= 48 {
            self.fail("KEYCAP", (0, y), "no hint is shown whole");
        }
    }

    /// The bold runs on a key row after its mode chip.
    fn bold_words(&self, y: u16) -> Vec<String> {
        let mut words = vec![String::new()];
        for x in strop_engine::view::keyrow::CHIP_CELLS as u16..self.grid.area.width {
            let cell = &self.grid[(x, y)];
            if cell.modifier.contains(Modifier::BOLD) {
                if let Some(word) = words.last_mut() {
                    word.push_str(cell.symbol());
                }
            } else if words.last().is_some_and(|word| !word.is_empty()) {
                words.push(String::new());
            }
        }
        words
            .into_iter()
            .map(|word| word.trim().to_owned())
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// INV-ALIGN: one divider beside the list, and one right edge for its
    /// ruled headings.
    fn list(&mut self) {
        let last = self.grid.area.height - 1;
        let guide = self.t.guide;
        let mut divider: Option<(u16, u16)> = None;
        for y in 1..last {
            let Some(x) = (0..self.grid.area.width).find(|&x| {
                let cell = &self.grid[(x, y)];
                cell.symbol() == "│" && cell.fg == guide
            }) else {
                continue;
            };
            match divider {
                Some((first, _)) if first != x => {
                    self.fail("ALIGN", (x, y), format!("the divider was at {first}"));
                }
                Some(_) => {}
                None => divider = Some((x, y)),
            }
        }
        let width = divider.map_or(self.grid.area.width, |(x, _)| x);
        let mut edge: Option<u16> = None;
        for y in 1..last {
            let ruled = (0..width)
                .filter(|&x| {
                    let cell = &self.grid[(x, y)];
                    cell.symbol() == "─" && cell.fg == self.t.faint
                })
                .count();
            let counted = (0..width)
                .rev()
                .find(|&x| !crate::golden::blank(&self.grid[(x, y)]));
            let Some(end) = counted.filter(|&x| ruled > 2 && self.grid[(x, y)].symbol() != "─")
            else {
                continue;
            };
            if edge.is_some_and(|edge| edge != end) {
                self.fail("ALIGN", (end, y), format!("headings end at {edge:?}"));
            }
            edge = edge.or(Some(end));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;
    use ratatui::style::Style;
    use strop_core::theme::ThemeId;

    fn grid(t: &Tokens, rows: &[&str]) -> Buffer {
        let area = Rect::new(0, 0, 48, rows.len() as u16);
        let mut grid = Buffer::empty(area);
        grid.set_style(area, Style::default().fg(t.text).bg(t.base));
        for (y, row) in (0..).zip(rows) {
            grid.set_string(0, y, row, Style::default());
        }
        grid
    }

    /// The rules a frame breaks, by name.
    fn broken(t: &Tokens, grid: &Buffer, check: impl FnOnce(&mut Audit)) -> Vec<String> {
        let mut audit = Audit::new(t, grid);
        check(&mut audit);
        let rule = |why: &String| why.split(' ').next().unwrap_or_default().to_owned();
        audit.broken.iter().map(rule).collect()
    }

    /// Every rule finds a fault planted for it, in every palette.
    #[test]
    fn each_rule_catches_its_planted_fault() {
        for id in ThemeId::ALL {
            let t = &Tokens::new(id);
            let accent = crate::style::color(id.palette().accent);
            let sound = grid(t, &["words 界", "│", " 12"]);
            assert!(
                broken(t, &sound, |audit| audit.cells()).is_empty(),
                "{id:?}"
            );

            let mut control = sound.clone();
            control[(3, 0)].set_symbol("\t");
            assert_eq!(
                broken(t, &control, |audit| audit.cells()),
                ["GRID"],
                "{id:?}"
            );

            let mut half = sound.clone();
            half[(47, 0)].set_symbol("界");
            assert_eq!(broken(t, &half, |audit| audit.cells()), ["GRID"], "{id:?}");

            let mut weak = sound.clone();
            weak[(0, 0)].set_fg(t.guide);
            weak[(1, 0)].set_fg(t.raised);
            assert_eq!(
                broken(t, &weak, |audit| audit.cells()).last().unwrap(),
                "CONTRAST"
            );

            let mut ink = sound.clone();
            ink[(0, 1)].set_fg(accent);
            assert!(
                broken(t, &ink, |audit| audit.cells()).is_empty(),
                "{id:?}: a mark"
            );
            ink[(1, 2)].set_fg(accent);
            assert!(
                broken(t, &ink, |audit| audit.cells()).is_empty(),
                "{id:?}: a number"
            );
            ink[(0, 2)].set_symbol("w").set_fg(accent);
            assert_eq!(broken(t, &ink, |audit| audit.cells()), ["ACCENT"], "{id:?}");
        }
    }

    #[test]
    fn a_cut_key_and_a_bent_divider_are_caught() {
        let t = &Tokens::new(ThemeId::default());
        let mut editor = crate::test_editor(strop_core::Buffer::from_text("words\n"));
        editor.open_picker(strop_picker::Listing::Buffers);
        editor.wait_picker();
        let Some(BottomRow::Keys(row)) = strop_engine::editor::paint_view::bottom_row(&editor)
        else {
            panic!("an open picker names its keys");
        };
        let size = (120, 12);
        let painted = crate::golden_tests::frame(
            &mut editor,
            &mut crate::golden_tests::settle_analysis(),
            size,
        );
        assert!(broken(t, &painted, |audit| audit.key_row(&row)).is_empty());
        assert!(broken(t, &painted, |audit| audit.list()).is_empty());

        let mut cut = painted.clone();
        let y = size.1 - 1;
        let key = (strop_engine::view::keyrow::CHIP_CELLS as u16..size.0)
            .find(|&x| {
                let bold = |x| cut[(x, y)].modifier.contains(Modifier::BOLD);
                bold(x) && bold(x + 1) && cut[(x, y)].symbol() != " "
            })
            .expect("a key of two cells");
        cut[(key, y)].set_symbol(" ");
        assert_eq!(broken(t, &cut, |audit| audit.key_row(&row)), ["KEYCAP"]);

        let mut bent = painted.clone();
        for (x, y) in [(40, 4), (41, 5)] {
            bent[(x, y)].set_symbol("│").set_fg(t.guide);
        }
        assert!(broken(t, &bent, |audit| audit.list()).contains(&"ALIGN".to_owned()));
    }
}
