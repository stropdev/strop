//! The names a plate records colours under, and which of them a painted
//! colour can stand for in one palette. Two tokens may share a colour in one
//! palette and not in another, so a colour answers with every role it fits:
//! the roles that fit in all palettes are what the painter meant.
use ratatui::style::Color;
use strop_core::theme::ThemeId;

use super::Tokens;

const PLANES: usize = 12;
const ROLES: usize = 47;

/// Every token by name, planes first. Order settles a tie: the more general
/// role comes first in its half.
fn table(t: &Tokens) -> [(&'static str, Color); ROLES] {
    let syn = &t.syn;
    [
        ("base", t.base),
        ("surface", t.surface),
        ("raised", t.raised),
        ("cursorline", t.cursorline),
        ("selection", t.selection),
        ("preview", t.preview),
        ("flash", t.flash),
        ("pair", t.pair),
        ("diff_add_bg", t.diff.add_bg),
        ("diff_del_bg", t.diff.del_bg),
        ("diff_add_strong_bg", t.diff.add_strong_bg),
        ("diff_del_strong_bg", t.diff.del_strong_bg),
        ("text", t.text),
        ("secondary", t.secondary),
        ("muted", t.muted),
        ("faint", t.faint),
        ("guide", t.guide),
        ("on_accent", t.on_accent),
        ("accent", t.accent),
        ("scrollbar", t.scrollbar_thumb()),
        ("mode_insert", t.mode.insert),
        ("mode_visual", t.mode.visual),
        ("mode_pending", t.mode.pending),
        ("mode_excerpt", t.mode.excerpt),
        ("error", t.diag.error),
        ("warning", t.diag.warning),
        ("info", t.diag.info),
        ("hint", t.diag.hint),
        ("diff_add", t.diff.add),
        ("diff_del", t.diff.del),
        ("diff_change", t.diff.change),
        ("syn_keyword", syn.keyword),
        ("syn_function", syn.function),
        ("syn_type", syn.r#type),
        ("syn_string", syn.string),
        ("syn_number", syn.number),
        ("syn_constant", syn.constant),
        ("syn_attribute", syn.attribute),
        ("syn_operator", syn.operator),
        ("syn_punctuation", syn.punctuation),
        ("syn_comment", syn.comment),
        ("syn_variable", syn.variable),
        ("syn_namespace", syn.namespace),
        ("syn_heading", syn.heading),
        ("syn_link", syn.link),
        ("syn_code", syn.code),
        ("default", Color::Reset),
    ]
}

/// How a painter may change a token before it reaches a cell.
#[derive(Clone, Copy)]
enum Shade {
    Plain,
    /// Toward the text, over a tint (`diff_line::over_tint`).
    Lifted,
    /// Toward the base, behind a dock ([`Tokens::dim`]).
    Dimmed,
}

const SHADES: [(Shade, &str); 3] = [
    (Shade::Plain, ""),
    (Shade::Lifted, "lift"),
    (Shade::Dimmed, "dim"),
];

impl Shade {
    fn of(self, t: &Tokens, color: Color) -> Color {
        match self {
            Self::Plain => color,
            Self::Lifted => crate::block::diff_line::over_tint(t, color),
            Self::Dimmed => t.dim(color),
        }
    }
}

/// The roles one painted colour fits: a mask of [`table`] for each shade.
#[derive(Clone, Copy)]
pub(crate) struct Roles([u64; SHADES.len()]);

impl Roles {
    pub(crate) const ANY: Self = Self([u64::MAX; SHADES.len()]);

    pub(crate) fn and(self, other: Self) -> Self {
        let mut both = self;
        for (mask, other) in both.0.iter_mut().zip(other.0) {
            *mask &= other;
        }
        both
    }

    /// The first role that fits, by the order given and unshaded first.
    fn label(self, order: impl Iterator<Item = usize> + Clone) -> Option<String> {
        let names = table(&Tokens::new(ThemeId::default())).map(|(name, _)| name);
        let mut shades = self.0.into_iter().zip(SHADES);
        shades.find_map(|(mask, (_, shade))| {
            let role = order.clone().find(|role| mask >> role & 1 == 1)?;
            Some(if shade.is_empty() {
                names[role].to_owned()
            } else {
                format!("{shade}({})", names[role])
            })
        })
    }

    pub(crate) fn ink(self) -> Option<String> {
        self.label((PLANES..ROLES).chain(0..PLANES))
    }

    pub(crate) fn plane(self) -> Option<String> {
        self.label(0..ROLES)
    }
}

pub(crate) fn planes(t: &Tokens, color: Color) -> Roles {
    Roles(SHADES.map(|(shade, _)| {
        table(t).iter().enumerate().fold(0, |mask, (role, token)| {
            mask | u64::from(shade.of(t, token.1) == color) << role
        })
    }))
}

/// As [`planes`], and an ink too weak for its ground may be painted as text
/// ([`Tokens::readable`]).
pub(crate) fn inks(t: &Tokens, color: Color, ground: Color) -> Roles {
    let mut roles = planes(t, color);
    let table = table(t);
    for (mask, (shade, _)) in roles.0.iter_mut().zip(SHADES) {
        if color != shade.of(t, t.text) {
            continue;
        }
        for (_, plane) in table.iter().filter(|(_, plane)| {
            *plane == ground || (matches!(shade, Shade::Dimmed) && t.dim(*plane) == ground)
        }) {
            for (role, (_, ink)) in table.iter().enumerate() {
                *mask |= u64::from(t.readable(*ink, *plane) == t.text) << role;
            }
        }
    }
    roles
}
