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
}
