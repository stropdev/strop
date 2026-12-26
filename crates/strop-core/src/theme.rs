//! Compiled-in palettes as one token set (0088 §3). Every surface reads
//! colours through these tokens; nothing downstream names a hex value.
//! The selected palette lives on the editor — there is no process-global
//! selection — and frontends build their per-frame style table from
//! `ThemeId::palette`.

mod alder;
mod carbide;
mod copper;
#[cfg(test)]
mod tests;

pub use alder::ALDER;
pub use carbide::CARBIDE;
pub use copper::{COPPER, COPPER_LIGHT};

/// An sRGB triple. Frontend and terminal layers convert to their own
/// color types; the seed itself stays representation-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

pub(crate) const fn hex(value: u32) -> Rgb {
    rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

/// The three planes and the overlays painted on them (0088 §2 rule 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backgrounds {
    /// The editor plane.
    pub base: Rgb,
    /// Cards, previews and the statusline.
    pub surface: Rgb,
    /// Selected rows and keycaps.
    pub raised: Rgb,
    pub cursorline: Rgb,
    pub selection: Rgb,
    /// The operator preview wash.
    pub preview: Rgb,
    /// The substitution flash.
    pub flash: Rgb,
    /// Matching-delimiter overlay.
    pub pair: Rgb,
    pub diff_add: Rgb,
    pub diff_del: Rgb,
    pub diff_add_strong: Rgb,
    pub diff_del_strong: Rgb,
}

/// Text inks and the structural inks used for guides and scrollbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Foregrounds {
    pub text: Rgb,
    pub secondary: Rgb,
    pub muted: Rgb,
    /// Borders, indent guides, inactive panes.
    pub faint: Rgb,
    pub guide: Rgb,
    /// Half-cell thumb, at least 3:1 on the base, panel and raised planes.
    pub scrollbar: Rgb,
    /// Text on the filled current number, mode chips and current hit.
    pub on_accent: Rgb,
}

/// Mode colours are their own tokens, never syntax slots (rule 2).
/// Normal is unfilled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    pub insert: Rgb,
    pub visual: Rgb,
    pub replace: Rgb,
    pub pending: Rgb,
    pub terminal: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diagnostics {
    pub error: Rgb,
    pub warning: Rgb,
    pub info: Rgb,
    pub hint: Rgb,
}

/// Foregrounds for `+`/`-` text and gutter signs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diffs {
    pub add: Rgb,
    pub del: Rgb,
    pub change: Rgb,
}

/// Language-independent syntax roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Syntax {
    pub keyword: Rgb,
    pub function: Rgb,
    pub r#type: Rgb,
    pub string: Rgb,
    pub number: Rgb,
    pub constant: Rgb,
    pub attribute: Rgb,
    pub operator: Rgb,
    pub punctuation: Rgb,
    /// Rendered italic (rule 7); never the same ink as punctuation
    /// unless the italic alone carries the distinction.
    pub comment: Rgb,
    pub variable: Rgb,
    pub property: Rgb,
    pub namespace: Rgb,
    pub heading: Rgb,
    pub link: Rgb,
    pub code: Rgb,
}

/// A complete palette: the 0087 §4.2 token set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub bg: Backgrounds,
    pub fg: Foregrounds,
    pub accent: Rgb,
    pub mode: Modes,
    pub diag: Diagnostics,
    pub diff: Diffs,
    pub syn: Syntax,
    /// The terminal's default 16-color set. Terminal programs choose their
    /// own foreground/background pairings and may override these defaults.
    pub ansi16: [Rgb; 16],
}

impl Theme {
    /// Preserve syntax colour unless the actual plane needs the primary text ink.
    pub fn readable(&self, ink: Rgb, background: Rgb) -> Rgb {
        fn channel(value: u8) -> f64 {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        let luminance =
            |c: Rgb| 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
        let (a, b) = (luminance(ink), luminance(background));
        if a.max(b) + 0.05 >= 4.5 * (a.min(b) + 0.05) {
            ink
        } else {
            self.fg.text
        }
    }

    /// The full 256-index default palette: the theme's ANSI-16, then
    /// the standard 6×6×6 color cube and grayscale ramp unchanged —
    /// programs addressing those indices expect the conventional ramp.
    pub const fn ansi256(&self) -> [Rgb; 256] {
        let mut colors = [rgb(0, 0, 0); 256];
        let mut index = 0;
        while index < 16 {
            colors[index] = self.ansi16[index];
            index += 1;
        }
        while index < 232 {
            let offset = index - 16;
            colors[index] = rgb(
                cube_level((offset / 36) as u8),
                cube_level(((offset % 36) / 6) as u8),
                cube_level((offset % 6) as u8),
            );
            index += 1;
        }
        while index < 256 {
            let level = 8 + 10 * (index - 232) as u8;
            colors[index] = rgb(level, level, level);
            index += 1;
        }
        colors
    }
}

/// One cube/grayscale component: the standard xterm ramp.
const fn cube_level(index: u8) -> u8 {
    if index == 0 {
        0
    } else {
        55 + 40 * index
    }
}

/// The compiled-in palettes, selectable by name (`:theme`, `--theme`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    #[default]
    Copper,
    CopperLight,
    Alder,
    Carbide,
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [Self::Copper, Self::CopperLight, Self::Alder, Self::Carbide];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Copper => "copper",
            Self::CopperLight => "copper-light",
            Self::Alder => "alder",
            Self::Carbide => "carbide",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Copper => "Copper",
            Self::CopperLight => "Copper Light",
            Self::Alder => "Alder",
            Self::Carbide => "Carbide",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Copper => "Warm charcoal, ivory and copper; the default",
            Self::CopperLight => "Warm paper, green-black ink and copper",
            Self::Alder => "Deep green with pale blue and raw sienna",
            Self::Carbide => "High-contrast dark for projectors and bright rooms",
        }
    }

    #[cfg(test)]
    pub(crate) const fn is_light(self) -> bool {
        matches!(self, Self::CopperLight)
    }

    /// Only config migration recognises removed names; they are not selectable aliases.
    pub fn replacement(name: &str) -> Option<Self> {
        match name {
            "hone" | "kiln" | "slate" | "paper-dark" => Some(Self::Copper),
            "vellum" | "paper" => Some(Self::CopperLight),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|id| id.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The names, comma-separated, for refusals and warnings.
    pub fn choices() -> String {
        Self::ALL
            .iter()
            .map(|id| id.name())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub const fn palette(self) -> &'static Theme {
        match self {
            Self::Copper => &COPPER,
            Self::CopperLight => &COPPER_LIGHT,
            Self::Alder => &ALDER,
            Self::Carbide => &CARBIDE,
        }
    }
}
