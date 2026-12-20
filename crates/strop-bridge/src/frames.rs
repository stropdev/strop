//! A frame carries whole changed rows. Only an acknowledgement establishes
//! a diff base; a painted but superseded grid is never a base.
use super::{CursorStyle, Facts, Focus, Frame, Run};
use std::io;

pub struct Grid {
    pub size: (u16, u16),
    pub rows: Vec<Vec<Run>>,
    pub cursor: Option<(u16, u16)>,
    pub cursor_style: CursorStyle,
    pub focus: Focus,
    pub text_input: bool,
    /// Already limited to the agreed capabilities (`Facts::only`).
    pub facts: Facts,
}
#[derive(Default)]
pub struct Frames {
    acked: Option<Grid>,
    flight: Option<Grid>,
    pending: Option<Grid>,
    full: bool,
    seq: u64,
}
impl Frames {
    pub fn offer(&mut self, grid: Grid, full: bool) {
        self.full |= full;
        self.pending = Some(grid);
    }
    pub fn acknowledge(&mut self, seq: u64) -> io::Result<()> {
        if seq == 0 || seq > self.seq {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown frame acknowledgement",
            ));
        }
        if seq == self.seq {
            if let Some(grid) = self.flight.take() {
                self.acked = Some(grid);
            }
        }
        Ok(())
    }
    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        #[cfg(not(feature = "mutant-early-flight"))]
        if self.flight.is_some() {
            return Ok(None);
        }
        let Some(grid) = self.pending.take() else {
            return Ok(None);
        };
        let seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| io::Error::other("frame sequence exhausted"))?;
        // The mutant repeats a frame number once a frame has been acknowledged.
        #[cfg(feature = "mutant-frame-seq-stuck")]
        let seq = if self.acked.is_some() { self.seq } else { seq };
        let base = self
            .acked
            .as_ref()
            .filter(|base| !self.full && base.size == grid.size);
        debug_assert_eq!(grid.rows.len(), usize::from(grid.size.1));
        let rows: Vec<_> = grid
            .rows
            .iter()
            .enumerate()
            .filter(|(i, row)| base.and_then(|b| b.rows.get(*i)) != Some(*row))
            .filter_map(|(i, row)| Some((u16::try_from(i).ok()?, row.clone())))
            .collect();
        // Facts travel inside the frame, when they differ from the acknowledged frame's or the
        // frame is full; a side that agreed no capability sends none.
        let facts = (!grid.facts.is_empty() && base.is_none_or(|base| base.facts != grid.facts))
            .then(|| grid.facts.clone());
        // Nothing the client can see differs from what it has acknowledged: send nothing. A full
        // frame has no base, so it is never skipped. `flight` is empty here, so the acknowledged
        // grid is exactly what the client shows.
        if let Some(base) = base {
            if rows.is_empty()
                && facts.is_none()
                && base.cursor == grid.cursor
                && base.cursor_style == grid.cursor_style
                && base.focus == grid.focus
                && base.text_input == grid.text_input
            {
                return Ok(None);
            }
        }
        let frame = Frame {
            seq,
            size: grid.size,
            rows,
            cursor: grid.cursor,
            cursor_style: grid.cursor_style,
            focus: grid.focus,
            text_input: grid.text_input,
            facts,
        };
        self.seq = seq;
        self.flight = Some(grid);
        self.full = false;
        Ok(Some(frame))
    }
}
