use crate::palette::Palette;
use strop_bridge::{Client, CursorStyle, Facts, Focus, Frame, Run};

#[derive(Clone, Copy)]
pub struct Geometry {
    pub scale: f32,
    pub width: u32,
    pub height: u32,
}
impl Geometry {
    pub fn new(advance: f32, line: f32, scale: f32) -> Self {
        Self {
            scale,
            width: (advance * scale).round().max(1.) as u32,
            height: (line * scale).round().max(1.) as u32,
        }
    }
    pub fn cells(self, width: f32, height: f32) -> (u16, u16) {
        let cols = ((width * self.scale).round() as u32 / self.width).clamp(1, u16::MAX.into());
        let rows = ((height * self.scale).round() as u32 / self.height)
            .clamp(1, (131072 / cols).min(u16::MAX.into()));
        (cols as u16, rows as u16)
    }
}
#[derive(Default)]
pub struct Grid {
    seq: u64,
    pub size: (u16, u16),
    pub rows: Vec<Vec<Run>>,
    pub cursor: Option<((u16, u16), CursorStyle)>,
    pub focus: Option<Focus>,
    pub text_input: bool,
    /// The last facts the editor sent; a frame carries them only when they changed.
    pub facts: Facts,
}
impl Grid {
    /// The editor's colours, or the compiled-in fallback until it has sent a theme.
    pub fn palette(&self) -> Palette {
        Palette::from_theme(self.facts.theme.map(|t| (t.base, t.text, t.cursor)))
    }
    /// The run that covers (x, y).
    pub fn run_at(&self, x: u16, y: u16) -> Option<&Run> {
        let mut column = 0u32;
        self.rows.get(usize::from(y))?.iter().find(|run| {
            column += u32::from(run.0);
            u32::from(x) < column
        })
    }
    /// The cells the glyph under (x, y) covers: 2 for a wide glyph, else 1 (#437), so a block
    /// or underline cursor is as wide as the glyph, as in a terminal.
    pub fn cells_at(&self, x: u16, y: u16) -> u32 {
        match self.run_at(x, y) {
            Some(Run(count, glyph, ..)) => {
                let width = unicode_width::UnicodeWidthStr::width(glyph.as_str());
                if *count == 1 && width >= 2 { 2 } else { 1 }
            }
            None => 1,
        }
    }
    pub fn apply(&mut self, frame: Frame) -> Result<Client, String> {
        let (cols, rows) = frame.size;
        if frame.seq != self.seq.checked_add(1).ok_or("frame sequence overflow")?
            || cols == 0
            || rows == 0
            || u32::from(cols) * u32::from(rows) > 131072
        {
            return Err("invalid frame sequence or dimensions".into());
        }
        let resize = self.size != frame.size;
        if resize && frame.rows.len() != usize::from(rows) {
            return Err("incomplete resized frame".into());
        }
        let mut previous = None;
        for (i, runs) in &frame.rows {
            if *i >= rows
                || previous.is_some_and(|p| p >= *i)
                || runs.iter().any(|r| r.0 == 0)
                || runs.iter().map(|r| usize::from(r.0)).sum::<usize>() != usize::from(cols)
            {
                return Err("invalid frame row".into());
            }
            previous = Some(*i);
        }
        self.rows.resize_with(usize::from(rows), Vec::new);
        for (i, runs) in frame.rows {
            self.rows[usize::from(i)] = runs;
        }
        self.size = frame.size;
        self.seq = frame.seq;
        self.cursor = frame.cursor.map(|pos| (pos, frame.cursor_style));
        self.focus = Some(frame.focus);
        self.text_input = frame.text_input;
        if let Some(facts) = frame.facts {
            self.facts = facts;
        }
        Ok(Client::FrameAck { seq: self.seq })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_only_whole_device_cells_after_every_scale_change() {
        for (scale, w, h) in [(1., 9, 19), (1.25, 11, 24), (1.5, 14, 29), (2., 18, 38)] {
            let g = Geometry::new(9., 19., scale);
            assert_eq!((g.width, g.height), (w, h));
            assert_eq!(
                g.cells(
                    (w * 80 + w - 1) as f32 / scale,
                    (h * 25 + h - 1) as f32 / scale
                ),
                (80, 25)
            );
        }
    }

    #[test]
    fn a_cursor_on_a_wide_glyph_covers_both_cells() {
        let cell = |count, glyph: &str| Run(count, glyph.into(), 0, 0, 0, 0, false);
        let grid = Grid {
            rows: vec![vec![
                cell(1, "a"),
                cell(1, "\u{4e16}"),
                cell(1, " "),
                cell(3, "b"),
            ]],
            ..Grid::default()
        };
        let widths: Vec<u32> = (0..6).map(|x| grid.cells_at(x, 0)).collect();
        assert_eq!(widths, [1, 2, 1, 1, 1, 1]);
        assert_eq!(grid.cells_at(0, 9), 1, "a row that is not there");
    }

    #[test]
    fn the_palette_follows_the_theme_fact_and_falls_back_without_it() {
        let mut grid = Grid::default();
        assert_eq!(grid.palette(), Palette::FALLBACK);
        grid.facts.theme = Some(strop_bridge::Theme {
            base: 0xf8f8f3,
            text: 0x20362d,
            accent: 0x1a6650,
            cursor: 0x20362d,
        });
        let palette = grid.palette();
        assert_eq!((palette.base, palette.cursor), (0xf8f8f3, 0x20362d));
    }
}
