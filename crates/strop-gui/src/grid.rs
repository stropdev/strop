use crate::{fallback, palette::Palette};
use strop_bridge::{Client, CursorStyle, Facts, Focus, Frame, Run};

pub use crate::metrics::Geometry;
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
        Palette::from_theme(self.facts.theme)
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
                let next_skip = self.run_at(x + 1, y).is_some_and(|r| r.6);
                fallback::cells(glyph, *count, next_skip)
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
        // Distinct inks so the test observes every field of the fact.
        let theme = strop_bridge::Theme {
            base: 0xf8f8f3,
            text: 0x20362d,
            accent: 0x1a6650,
            cursor: 0x593463,
        };
        grid.facts.theme = Some(theme);
        assert_eq!(
            grid.palette(),
            Palette {
                base: theme.base,
                text: theme.text,
                cursor: theme.cursor,
            }
        );
        grid.facts.theme = Some(strop_bridge::Theme {
            cursor: theme.base,
            ..theme
        });
        assert_eq!(grid.palette().cursor, theme.accent);
    }

    fn run(n: u16, glyph: &str, skip: bool) -> Run {
        Run(n, glyph.into(), 0, 0, 0, 0, skip)
    }
    /// A frame of `cols` x `rows` blank cells, every row sent, with the sequence `seq`.
    fn frame(seq: u64, cols: u16, rows: u16) -> Frame {
        Frame {
            seq,
            size: (cols, rows),
            rows: (0..rows)
                .map(|i| (i, vec![run(cols, " ", false)]))
                .collect(),
            cursor: None,
            cursor_style: CursorStyle {
                shape: strop_bridge::CursorShape::Block,
                blinking: false,
            },
            focus: Focus {
                pane: 0,
                document: 1,
                revision: seq,
            },
            text_input: false,
            facts: None,
        }
    }
    fn with_rows(mut f: Frame, rows: Vec<(u16, Vec<Run>)>) -> Frame {
        f.rows = rows;
        f
    }
    /// A grid that has accepted frame 1 (4 x 2).
    fn started() -> Grid {
        let mut grid = Grid::default();
        grid.apply(frame(1, 4, 2)).unwrap();
        grid
    }
    #[test]
    fn the_first_frame_is_one_and_each_next_follows_it() {
        let mut grid = Grid::default();
        for seq in [0, 2, 5] {
            assert!(grid.apply(frame(seq, 4, 2)).is_err(), "first frame {seq}");
        }
        assert_eq!(
            grid.apply(frame(1, 4, 2)).unwrap(),
            Client::FrameAck { seq: 1 }
        );
        for seq in [0, 1, 3] {
            assert!(grid.apply(frame(seq, 4, 2)).is_err(), "after 1: {seq}");
        }
        assert_eq!(
            grid.apply(frame(2, 4, 2)).unwrap(),
            Client::FrameAck { seq: 2 }
        );
    }
    #[test]
    fn a_sequence_that_cannot_advance_is_refused() {
        let mut grid = Grid {
            seq: u64::MAX,
            ..Grid::default()
        };
        assert!(grid.apply(frame(u64::MAX, 4, 2)).is_err());
        assert!(grid.apply(frame(0, 4, 2)).is_err());
    }
    #[test]
    fn each_bad_dimension_alone_refuses_the_frame() {
        // Valid in every other way: only the one condition is wrong.
        assert!(Grid::default().apply(frame(1, 2, 0)).is_err(), "no rows");
        let mut zero_columns = frame(1, 2, 2);
        zero_columns.size.0 = 0;
        zero_columns.rows = vec![(0, vec![]), (1, vec![])];
        assert!(Grid::default().apply(zero_columns).is_err(), "no columns");
    }
    #[test]
    fn the_cell_count_is_capped_at_131072() {
        assert!(
            Grid::default().apply(frame(1, 512, 256)).is_ok(),
            "at the cap"
        );
        assert!(Grid::default().apply(frame(1, 513, 256)).is_err(), "over");
        assert!(Grid::default().apply(frame(1, 256, 513)).is_err(), "over");
        // Their sum is small and their quotient is not 131072: only the product counts.
        assert!(Grid::default().apply(frame(1, 600, 300)).is_err());
        assert!(Grid::default().apply(frame(1, 1000, 100)).is_ok());
        assert!(Grid::default().apply(frame(1, u16::MAX, 3)).is_err());
    }
    #[test]
    fn a_resize_must_send_every_row_and_a_same_size_frame_may_send_some() {
        let mut grid = started();
        let partial = with_rows(frame(2, 4, 3), vec![(0, vec![run(4, " ", false)])]);
        assert!(grid.apply(partial).is_err(), "resized, one row of three");
        let partial = with_rows(frame(2, 4, 2), vec![(1, vec![run(4, "x", false)])]);
        assert!(grid.apply(partial).is_ok(), "same size, one row of two");
        assert_eq!(grid.rows[1], [run(4, "x", false)]);
        assert_eq!(grid.rows[0], [run(4, " ", false)], "the unsent row stays");
        let mut grown = frame(3, 4, 3);
        grown.rows[2].1 = vec![run(2, "a", false), run(2, "b", false)];
        grid.apply(grown).unwrap();
        assert_eq!((grid.size, grid.rows.len()), ((4, 3), 3));
        grid.apply(frame(4, 4, 1)).unwrap();
        assert_eq!((grid.size, grid.rows.len()), ((4, 1), 1), "shrunk");
    }
    #[test]
    fn each_bad_row_alone_refuses_the_frame() {
        let ok = vec![run(4, " ", false)];
        let bad = |rows: Vec<(u16, Vec<Run>)>| started().apply(with_rows(frame(2, 4, 2), rows));
        assert!(bad(vec![(0, ok.clone()), (1, ok.clone())]).is_ok());
        assert!(bad(vec![(2, ok.clone())]).is_err(), "index == rows");
        assert!(bad(vec![(9, ok.clone())]).is_err(), "index > rows");
        assert!(
            bad(vec![(1, ok.clone()), (1, ok.clone())]).is_err(),
            "repeated index"
        );
        assert!(
            bad(vec![(1, ok.clone()), (0, ok.clone())]).is_err(),
            "decreasing index"
        );
        assert!(
            bad(vec![(0, vec![run(0, "z", false), run(4, " ", false)])]).is_err(),
            "an empty run among runs that add up"
        );
        assert!(bad(vec![(0, vec![run(3, " ", false)])]).is_err(), "short");
        assert!(bad(vec![(0, vec![run(5, " ", false)])]).is_err(), "long");
        assert!(
            bad(vec![(0, vec![run(2, " ", false), run(3, " ", false)])]).is_err(),
            "runs add up to more"
        );
        assert!(
            bad(vec![(0, vec![run(2, " ", false), run(2, " ", false)])]).is_ok(),
            "runs add up"
        );
    }
    #[test]
    fn a_refused_frame_changes_nothing() {
        let mut grid = started();
        let mut bad = frame(2, 4, 2);
        bad.rows[1].1 = vec![run(3, "x", false)];
        bad.cursor = Some((1, 1));
        assert!(grid.apply(bad).is_err());
        assert_eq!(grid.rows[1], [run(4, " ", false)]);
        assert_eq!(grid.cursor, None);
        // The sequence did not move either: 2 is still the next.
        assert!(grid.apply(frame(2, 4, 2)).is_ok());
    }
    #[test]
    fn an_applied_frame_sets_the_cursor_focus_text_input_and_facts() {
        let mut grid = started();
        let mut next = frame(2, 4, 2);
        next.cursor = Some((3, 1));
        next.cursor_style.blinking = true;
        next.text_input = true;
        next.focus.pane = 7;
        next.facts = Some(Facts {
            mouse_capture: Some(true),
            ..Facts::default()
        });
        grid.apply(next).unwrap();
        let (pos, style) = grid.cursor.unwrap();
        assert_eq!((pos, style.blinking), ((3, 1), true));
        assert_eq!(grid.focus.unwrap().pane, 7);
        assert!(grid.text_input);
        assert_eq!(grid.facts.mouse_capture, Some(true));
        // A frame with no facts keeps the last ones; no cursor hides it.
        let mut quiet = frame(3, 4, 2);
        quiet.text_input = false;
        grid.apply(quiet).unwrap();
        assert_eq!(grid.facts.mouse_capture, Some(true));
        assert_eq!(grid.cursor, None);
        assert!(!grid.text_input);
        let mut changed = frame(4, 4, 2);
        changed.facts = Some(Facts::default());
        grid.apply(changed).unwrap();
        assert_eq!(grid.facts.mouse_capture, None);
    }
    #[test]
    fn a_run_is_found_by_the_column_it_covers() {
        let grid = Grid {
            rows: vec![vec![run(2, "a", false), run(3, "b", false)]],
            ..Grid::default()
        };
        let at = |x| grid.run_at(x, 0).map(|r| r.1.as_str());
        assert_eq!(
            [at(0), at(1), at(2), at(4), at(5)],
            [Some("a"), Some("a"), Some("b"), Some("b"), None]
        );
        assert!(grid.run_at(0, 1).is_none());
    }
    #[test]
    fn a_wide_glyph_is_two_cells_when_strop_marks_the_next_cell_skip() {
        let grid = Grid {
            rows: vec![vec![
                run(1, "\u{2605}", false),
                run(1, " ", true),
                run(1, "\u{2605}", false),
                run(1, " ", false),
            ]],
            ..Grid::default()
        };
        let widths: Vec<u32> = (0..4).map(|x| grid.cells_at(x, 0)).collect();
        assert_eq!(widths, [2, 1, 1, 1]);
    }
}
