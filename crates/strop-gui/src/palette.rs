//! The window's colours: the editor's theme when it sent one, else a compiled-in fallback.
//!
//! Pure and free of gpui, so the contrast rules are unit-tested without a window. The theme
//! arrives as `Facts.theme` behind `Capability::Theme` (bridge spec, "Facts"; #443).

/// The colours the window paints with, as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The margin, the root fill and every cell with the default background.
    pub base: u32,
    /// Every cell with the default foreground.
    pub text: u32,
    /// The cursor; the glyph under a block cursor is drawn in `base`.
    pub cursor: u32,
}

impl Palette {
    /// Used before the first frame that carries facts, and when the editor did not agree
    /// `theme`. It is the editor's Hone theme.
    pub const FALLBACK: Palette = Palette {
        base: 0x15171c,
        text: 0xe6e1d6,
        cursor: 0xe6e1d6,
    };

    /// The editor's colours (`base`, `text`, `cursor`), or the fallback without them.
    pub fn from_theme(theme: Option<(u32, u32, u32)>) -> Self {
        theme.map_or(Self::FALLBACK, |(base, text, cursor)| Palette {
            base,
            text,
            cursor: legible(cursor, base),
        })
    }

    /// The notice strip: the base nudged toward the text so it reads as a raised bar.
    pub fn strip(self) -> u32 {
        mix(self.base, self.text, 8)
    }

    /// Secondary text (the "waiting for WSL" placeholder): 60% of the way from base to text.
    pub fn muted(self) -> u32 {
        mix(self.base, self.text, 60)
    }
}

/// The cursor must stand out from the base by at least this ratio (#443).
const CURSOR_CONTRAST: f64 = 3.;

/// `cursor` if it meets `CURSOR_CONTRAST` on `base`, else black or white, whichever stands out more.
fn legible(cursor: u32, base: u32) -> u32 {
    if contrast(cursor, base) >= CURSOR_CONTRAST {
        cursor
    } else if contrast(0x000000, base) >= contrast(0xffffff, base) {
        0x000000
    } else {
        0xffffff
    }
}

/// `from` moved `percent` of the way to `to`, per channel.
pub fn mix(from: u32, to: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = ((from >> shift) & 0xff, (to >> shift) & 0xff);
        let value = (a * (100 - percent) + b * percent + 50) / 100;
        value << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn linear(channel: u32) -> f64 {
    let c = f64::from(channel) / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(rgb: u32) -> f64 {
    0.2126 * linear((rgb >> 16) & 0xff)
        + 0.7152 * linear((rgb >> 8) & 0xff)
        + 0.0722 * linear(rgb & 0xff)
}

/// The WCAG contrast ratio of two `0xRRGGBB` colours, 1.0 to 21.0.
pub fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(name, base, text)` for every `ThemeId::ALL` in `strop-core/src/theme/*.rs`
    /// (`bg.base`, `fg.text`). The editor sends the text colour as the cursor
    /// (`strop-server/src/ui_stdio/mod.rs::facts`). This crate is its own workspace and
    /// cannot read them, so a new or changed theme needs a row here.
    const THEMES: [(&str, u32, u32); 9] = [
        ("copper", 0x201e1c, 0xefebe3),
        ("copper-light", 0xf7f4ed, 0x1d2320),
        ("hone", 0x15171c, 0xe6e1d6),
        ("kiln", 0x141312, 0xf2eee6),
        ("slate", 0x1a1c20, 0xdcd9d2),
        ("carbide", 0x0b0c0f, 0xf4f2ec),
        ("vellum", 0xf6f2e9, 0x262a30),
        ("paper", 0xf8f8f3, 0x20362d),
        ("paper-dark", 0x151d19, 0xe3e9dd),
    ];

    #[test]
    fn dark_channels_use_the_linear_segment_and_light_ones_the_power_curve() {
        // 10/255 is under 0.04045: its luminance is c / 12.92, so black against
        // 0x0a0a0a is (10/255/12.92 + 0.05) / 0.05.
        assert!((contrast(0x0a0a0a, 0x000000) - 1.060_705_396_709_767_5).abs() < 1e-9);
        // 200/255 is on the curve: ((c + 0.055) / 1.055) ^ 2.4 = 0.577_580_44.
        let white = 1.05;
        let light = 0.577_580_440_429_650_6 + 0.05;
        assert!((contrast(0xc8c8c8, 0xffffff) - white / light).abs() < 1e-9);
    }

    #[test]
    fn contrast_matches_the_wcag_extremes() {
        assert!((contrast(0x000000, 0xffffff) - 21.).abs() < 1e-9);
        assert!((contrast(0x777777, 0x777777) - 1.).abs() < 1e-9);
        assert_eq!(contrast(0x123456, 0xabcdef), contrast(0xabcdef, 0x123456));
    }

    #[test]
    fn the_cursor_and_the_glyph_under_it_clear_three_to_one_on_every_theme() {
        for (name, base, text) in THEMES {
            let palette = Palette::from_theme(Some((base, text, text)));
            // The cursor against the cells around it, and the glyph (drawn in `base`)
            // against the cursor.
            let ratio = contrast(palette.cursor, palette.base);
            assert!(ratio >= 3., "{name}: cursor {ratio:.2}:1");
        }
    }

    #[test]
    fn the_notice_strip_keeps_its_text_readable_on_every_theme() {
        for (name, base, text) in THEMES {
            let palette = Palette::from_theme(Some((base, text, text)));
            assert_ne!(palette.strip(), base, "{name}: the strip is visible");
            let body = contrast(palette.text, palette.strip());
            assert!(body >= 4.5, "{name}: strip text {body:.2}:1");
            let muted = contrast(palette.muted(), palette.base);
            assert!(muted >= 3., "{name}: placeholder {muted:.2}:1");
        }
    }

    #[test]
    fn a_cursor_that_would_vanish_is_replaced() {
        let faint = Palette::from_theme(Some((0xf8f8f3, 0x20362d, 0xe8a848)));
        assert_eq!(faint.cursor, 0x000000);
        let dark = Palette::from_theme(Some((0x15171c, 0x20362d, 0x15171d)));
        assert_eq!(dark.cursor, 0xffffff);
        let fine = Palette::from_theme(Some((0x15171c, 0xe6e1d6, 0xe8a848)));
        assert_eq!(fine.cursor, 0xe8a848);
    }

    #[test]
    fn paper_gives_light_margins_and_the_default_stays_dark() {
        let paper = Palette::from_theme(Some((0xf8f8f3, 0x20362d, 0x20362d)));
        assert!(luminance(paper.base) > 0.9);
        assert!(luminance(Palette::from_theme(None).base) < 0.05);
    }

    #[test]
    fn without_a_theme_the_fallback_is_used_and_it_is_legible() {
        assert_eq!(Palette::from_theme(None), Palette::FALLBACK);
        let f = Palette::FALLBACK;
        assert!(contrast(f.cursor, f.base) >= 3.);
        assert!(contrast(f.text, f.strip()) >= 4.5);
    }

    #[test]
    fn mix_hits_both_ends_and_the_middle() {
        assert_eq!(mix(0x102030, 0xf0e0d0, 0), 0x102030);
        assert_eq!(mix(0x102030, 0xf0e0d0, 100), 0xf0e0d0);
        assert_eq!(mix(0x000000, 0xfefefe, 50), 0x7f7f7f);
    }
}
