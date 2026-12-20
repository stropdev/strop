//! Cell metrics and re-layout decisions without a window: what one cell is in device pixels
//! at a scale factor, how many cells a window holds, and when the editor must be told. The
//! painter and the pointer both read the same snapped device cell (`Geometry`), so a scale
//! change moves them together. Nothing here knows GPUI, so it is tested on any host.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub scale: f32,
    pub width: u32,
    pub height: u32,
}
impl Geometry {
    /// A cell from the font's logical advance and line height at `scale`, snapped to whole
    /// device pixels so the grid has no seams at fractional scales.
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

/// The `Resize` to send for a window that now holds `dims` cells, or none while the editor
/// already has that size. A scale change that keeps the cell count sends nothing; the
/// editor sees only cell resizes, as the TUI does on SIGWINCH.
pub fn resize_to_send(sent: Option<(u16, u16)>, dims: (u16, u16)) -> Option<(u16, u16)> {
    (sent != Some(dims)).then_some(dims)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 9 x 19 logical cell in a 1000 x 720 logical window, at each scale Windows offers.
    type Case = (f32, (u32, u32), (u16, u16));
    const CASES: [Case; 5] = [
        (1., (9, 19), (111, 37)),
        (1.25, (11, 24), (113, 37)),
        (1.5, (14, 29), (107, 37)),
        (1.75, (16, 33), (109, 38)),
        (2., (18, 38), (111, 37)),
    ];

    #[test]
    fn the_cell_is_recomputed_and_snapped_at_every_scale() {
        for (scale, (w, h), _) in CASES {
            let g = Geometry::new(9., 19., scale);
            assert_eq!((g.width, g.height), (w, h), "scale {scale}");
        }
    }

    #[test]
    fn a_fixed_window_holds_the_expected_cells_at_every_scale() {
        for (scale, _, cells) in CASES {
            let g = Geometry::new(9., 19., scale);
            assert_eq!(g.cells(1000., 720.), cells, "scale {scale}");
        }
    }

    #[test]
    fn only_whole_device_cells_fit() {
        for (scale, (w, h), _) in CASES {
            let g = Geometry::new(9., 19., scale);
            assert_eq!(
                g.cells(
                    (w * 80 + w - 1) as f32 / scale,
                    (h * 25 + h - 1) as f32 / scale
                ),
                (80, 25),
                "scale {scale}"
            );
        }
    }

    #[test]
    fn a_degenerate_window_still_has_one_cell() {
        let g = Geometry::new(9., 19., 1.5);
        assert_eq!(g.cells(0., 0.), (1, 1));
        assert_eq!(Geometry::new(0., 0., 1.).width, 1);
    }

    #[test]
    fn the_window_never_holds_more_cells_than_a_frame_may() {
        let one = Geometry::new(1., 1., 1.);
        // Columns stop at u16::MAX, and rows at what is left of the 131072-cell frame.
        assert_eq!(one.cells(70000., 70000.), (65535, 2));
        assert_eq!(one.cells(1000., 1_000_000.), (1000, 131));
        assert_eq!(one.cells(100., 1_000_000.), (100, 1310));
        // Under the cap, rows are the window's own.
        assert_eq!(one.cells(100., 50.), (100, 50));
        assert_eq!(one.cells(10., 70000.), (10, 13107));
        assert_eq!(one.cells(1., 70000.), (1, 65535));
    }

    #[test]
    fn a_resize_is_sent_only_when_the_cell_count_changes() {
        assert_eq!(resize_to_send(None, (80, 24)), Some((80, 24)));
        assert_eq!(resize_to_send(Some((80, 24)), (80, 24)), None);
        assert_eq!(resize_to_send(Some((80, 24)), (80, 25)), Some((80, 25)));
        // The same logical window at 100% and 200% holds the same cells: nothing to send.
        let at = |scale| Geometry::new(9., 19., scale).cells(1000., 720.);
        assert_eq!(resize_to_send(Some(at(1.)), at(2.)), None);
        // Rounding at 125% adds columns: one Resize.
        assert_eq!(resize_to_send(Some(at(1.)), at(1.25)), Some((113, 37)));
    }
}
