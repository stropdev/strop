//! Where a glyph goes in the cells strop gave it, without a window. The grid never shifts: a
//! glyph's columns come from strop's width rules (a wide glyph covers two cells, the second
//! a blank or `skip` cell), never from the font's advance. A glyph from a fallback font
//! (CJK, emoji, symbols the configured font lacks) may be wider than its cells, so it is
//! drawn smaller instead of spilling into its neighbours.
use unicode_width::UnicodeWidthStr;

/// The cells a glyph covers: 2 for a wide glyph (its cluster is two columns wide, or strop
/// marked the next cell `skip`), else 1. Only a lone cell can be wide; a repeated run is
/// one-cell glyphs.
pub fn cells(glyph: &str, count: u16, next_skip: bool) -> u32 {
    if count == 1 && (next_skip || UnicodeWidthStr::width(glyph) >= 2) {
        2
    } else {
        1
    }
}

/// The factor to draw a glyph at so it fits `span` logical pixels: 1 while it already fits
/// within one device pixel of slack (the font's advance is rounded to the device grid, so
/// ordinary glyphs are a little off the cell), else the ratio that shrinks it to the span.
pub fn fit(glyph_width: f32, span: f32, device_pixel: f32) -> f32 {
    if glyph_width <= span + device_pixel || glyph_width <= 0. || span <= 0. {
        1.
    } else {
        span / glyph_width
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_emoji_and_zwj_clusters_cover_two_cells() {
        assert_eq!(cells("\u{4e16}", 1, false), 2);
        assert_eq!(cells("\u{1f600}", 1, false), 2);
        // Family: three people joined by ZWJ, one cluster strop gives two columns.
        assert_eq!(
            cells("\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}", 1, false),
            2
        );
        assert_eq!(cells("\u{1f3f3}\u{fe0f}\u{200d}\u{1f308}", 1, false), 2);
    }

    #[test]
    fn strop_marking_the_next_cell_skip_makes_a_glyph_wide() {
        assert_eq!(cells("\u{2605}", 1, true), 2);
        assert_eq!(cells("\u{2605}", 1, false), 1);
    }

    #[test]
    fn combining_marks_and_box_drawing_stay_in_one_cell() {
        assert_eq!(cells("e\u{301}", 1, false), 1);
        assert_eq!(cells("a\u{20d7}\u{0323}", 1, false), 1);
        assert_eq!(cells("\u{2500}", 1, false), 1);
        assert_eq!(cells("\u{2588}", 1, false), 1);
    }

    #[test]
    fn a_repeated_run_is_single_cells_even_for_a_wide_glyph() {
        assert_eq!(cells("\u{4e16}", 3, false), 1);
        assert_eq!(cells(" ", 80, true), 1);
    }

    #[test]
    fn a_glyph_that_fits_is_drawn_at_full_size() {
        assert_eq!(fit(9., 9., 1.), 1.);
        // The advance is a little wider than the snapped cell: within a device pixel.
        assert_eq!(fit(9.4, 9., 1.), 1.);
        assert_eq!(fit(0., 9., 1.), 1.);
    }

    #[test]
    fn a_missing_measure_never_shrinks_a_glyph() {
        // No span to fit into, or no glyph: draw it as it is rather than at 0 or less.
        assert_eq!(fit(25., 0., 1.), 1.);
        assert_eq!(fit(25., -5., 1.), 1.);
        assert_eq!(fit(0., -5., 1.), 1.);
        assert_eq!(fit(-3., 9., 1.), 1.);
    }

    #[test]
    fn an_overwide_fallback_glyph_shrinks_into_its_cells() {
        // A colour emoji 1.4x a 9px cell pair is 25px: it must fit 18.
        let scale = fit(25., 18., 1.);
        assert!((scale - 0.72).abs() < 1e-6);
        assert!(25. * scale <= 18. + 1e-4);
        // The same glyph in a single cell (a symbol strop counts as narrow).
        assert!((fit(14., 9., 0.5) - 9. / 14.).abs() < 1e-6);
    }

    #[test]
    fn the_slack_is_one_device_pixel_at_the_current_scale() {
        // At 200% a device pixel is 0.5 logical: 9.6 in a 9 cell shrinks, 9.5 does not.
        assert_eq!(fit(9.5, 9., 0.5), 1.);
        assert!(fit(9.6, 9., 0.5) < 1.);
    }
}
