//! The per-frame style table (0088 §2): every colour a renderer paints
//! comes from one `Tokens` value built once per frame from the editor's
//! palette and passed by reference. Nothing in `render/` names a hex
//! value or reads a global.

use ratatui::style::{Color, Modifier, Style};
use strop_core::theme::{Rgb, Theme, ThemeId};

#[cfg(test)]
pub(crate) mod roles;

pub(crate) const fn color(value: Rgb) -> Color {
    Color::Rgb(value.r, value.g, value.b)
}

/// Syntax inks, one per `strop_syntax::Class` family.
#[derive(Clone, Copy)]
pub(crate) struct SyntaxInks {
    pub keyword: Color,
    pub function: Color,
    pub r#type: Color,
    pub string: Color,
    pub number: Color,
    pub constant: Color,
    pub attribute: Color,
    pub operator: Color,
    pub punctuation: Color,
    pub comment: Color,
    pub variable: Color,
    pub namespace: Color,
    pub heading: Color,
    pub link: Color,
    pub code: Color,
}

/// The only places the editor marks with its accent (A6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccentRole {
    CurrentLineNumber,
    BlockBracket,
    Caret,
    SelectedRowBar,
    ActiveTab,
    PositionText,
    ActivePaneBar,
}

impl AccentRole {
    pub(crate) const ALL: [Self; 7] = [
        Self::CurrentLineNumber,
        Self::BlockBracket,
        Self::Caret,
        Self::SelectedRowBar,
        Self::ActiveTab,
        Self::PositionText,
        Self::ActivePaneBar,
    ];
}

/// The mode chip's inks.
#[derive(Clone, Copy)]
pub(crate) struct ModeInks {
    pub insert: Color,
    pub visual: Color,
    pub pending: Color,
    pub excerpt: Color,
}

/// One ink for each diagnostic severity.
#[derive(Clone, Copy)]
pub(crate) struct DiagnosticInks {
    pub error: Color,
    pub warning: Color,
    pub info: Color,
    pub hint: Color,
}

/// What a change is written in, and the bands behind changed lines and words.
#[derive(Clone, Copy)]
pub(crate) struct DiffColours {
    pub add: Color,
    pub del: Color,
    pub change: Color,
    pub add_bg: Color,
    pub del_bg: Color,
    pub add_strong_bg: Color,
    pub del_strong_bg: Color,
}

/// The token set as toolkit colours.
#[derive(Clone, Copy)]
pub(crate) struct Tokens {
    pub id: ThemeId,
    // planes and overlays
    pub base: Color,
    pub surface: Color,
    pub raised: Color,
    pub cursorline: Color,
    pub selection: Color,
    pub preview: Color,
    pub flash: Color,
    pub pair: Color,
    // inks
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub faint: Color,
    pub guide: Color,
    pub on_accent: Color,
    accent: Color,
    pub mode: ModeInks,
    pub diag: DiagnosticInks,
    pub diff: DiffColours,
    pub syn: SyntaxInks,
}

impl Tokens {
    pub(crate) fn new(id: ThemeId) -> Self {
        let theme: &Theme = id.palette();
        let (bg, fg, syn) = (theme.bg, theme.fg, theme.syn);
        Self {
            id,
            base: color(bg.base),
            surface: color(bg.surface),
            raised: color(bg.raised),
            cursorline: color(bg.cursorline),
            selection: color(bg.selection),
            preview: color(bg.preview),
            flash: color(bg.flash),
            pair: color(bg.pair),
            text: color(fg.text),
            secondary: color(fg.secondary),
            muted: color(fg.muted),
            faint: color(fg.faint),
            guide: color(fg.guide),
            on_accent: color(fg.on_accent),
            accent: color(theme.accent),
            mode: ModeInks {
                insert: color(theme.mode.insert),
                visual: color(theme.mode.visual),
                pending: color(theme.mode.pending),
                excerpt: match id {
                    ThemeId::Copper => Color::Rgb(0xc9, 0xb2, 0xc4),
                    ThemeId::CopperLight => Color::Rgb(0x57, 0x44, 0x8a),
                    ThemeId::Alder => Color::Rgb(0xd3, 0xb2, 0xb1),
                    ThemeId::Carbide => Color::Rgb(0xd8, 0xb4, 0xf8),
                },
            },
            diag: DiagnosticInks {
                error: color(theme.diag.error),
                warning: color(theme.diag.warning),
                info: color(theme.diag.info),
                hint: color(theme.diag.hint),
            },
            diff: DiffColours {
                add: color(theme.diff.add),
                del: color(theme.diff.del),
                change: color(theme.diff.change),
                add_bg: color(bg.diff_add),
                del_bg: color(bg.diff_del),
                add_strong_bg: color(bg.diff_add_strong),
                del_strong_bg: color(bg.diff_del_strong),
            },
            syn: SyntaxInks {
                keyword: color(syn.keyword),
                function: color(syn.function),
                r#type: color(syn.r#type),
                string: color(syn.string),
                number: color(syn.number),
                constant: color(syn.constant),
                attribute: color(syn.attribute),
                operator: color(syn.operator),
                punctuation: color(syn.punctuation),
                comment: color(syn.comment),
                variable: color(syn.variable),
                namespace: color(syn.namespace),
                heading: color(syn.heading),
                link: color(syn.link),
                code: color(syn.code),
            },
        }
    }

    pub(crate) fn here(&self, role: AccentRole) -> Style {
        debug_assert!(AccentRole::ALL.contains(&role));
        let ink = Style::default().fg(self.accent);
        match role {
            AccentRole::PositionText | AccentRole::ActiveTab => ink.add_modifier(Modifier::BOLD),
            AccentRole::CurrentLineNumber
            | AccentRole::BlockBracket
            | AccentRole::Caret
            | AccentRole::SelectedRowBar
            | AccentRole::ActivePaneBar => ink,
        }
    }

    /// Only the active source pane fills the number, not its position below.
    pub(crate) fn filled_line_number(&self) -> Style {
        Style {
            fg: Some(self.on_accent),
            bg: self.here(AccentRole::CurrentLineNumber).fg,
            ..Style::default()
        }
        .add_modifier(Modifier::BOLD)
    }

    /// Diagnostic severity → ink; one source for the gutter sign, the
    /// EOL note, the statusline counts and the diagnostics picker.
    pub(crate) fn severity(
        &self,
        severity: strop_engine::view::rows::diagnostics::DiagnosticSeverity,
    ) -> Color {
        use strop_engine::view::rows::diagnostics::DiagnosticSeverity as Severity;
        match severity {
            Severity::Error => self.diag.error,
            Severity::Warning => self.diag.warning,
            Severity::Information => self.diag.info,
            Severity::Hint => self.diag.hint,
        }
    }

    /// Git gutter sign → ink; one source for the gutter column and the
    /// scrollbar overview.
    pub(crate) fn git_sign(&self, sign: strop_engine::view::hunks::Sign) -> Color {
        use strop_engine::view::hunks::Sign;
        match sign {
            Sign::Add => self.diff.add,
            Sign::Change => self.diff.change,
            Sign::DeleteAfter => self.diff.del,
        }
    }

    /// The same half-cell thumb on a pane or a card.
    pub(crate) fn scrollbar_thumb(&self) -> Color {
        color(self.id.palette().fg.scrollbar)
    }

    /// Syntax class → ink (one projection; `:theme` swaps the palette).
    pub(crate) fn class(&self, class: strop_syntax::Class) -> Color {
        use strop_syntax::Class as C;
        match class {
            C::Keyword => self.syn.keyword,
            C::Function | C::FunctionDefinition | C::TypeDefinition => self.text,
            C::Type => self.syn.r#type,
            C::String => self.syn.string,
            C::Comment | C::Quote => self.syn.comment,
            C::Number => self.syn.number,
            C::Operator => self.syn.operator,
            C::Punctuation => self.syn.punctuation,
            C::Constant => self.syn.constant,
            C::Attribute => self.syn.attribute,
            C::Variable => self.syn.variable,
            C::Heading | C::List => self.syn.heading,
            C::Link | C::Tag => self.syn.link,
            C::Code => self.syn.code,
        }
    }

    /// One style projection for panes and picker previews; overlays
    /// compose later. Comments are italic by contract (rule 7).
    pub(crate) fn syntax(&self, span: &strop_syntax::Span) -> Style {
        let mut style = Style::default().fg(self.class(span.class));
        use strop_syntax::Class::{FunctionDefinition, TypeDefinition};
        if span.emphasis.bold || matches!(span.class, FunctionDefinition | TypeDefinition) {
            style = style.add_modifier(Modifier::BOLD);
        }
        if span.emphasis.italic || matches!(span.class, strop_syntax::Class::Comment) {
            style = style.add_modifier(Modifier::ITALIC);
        }
        if span.emphasis.underline {
            style = style.add_modifier(Modifier::UNDERLINED);
        }
        if span.emphasis.strikethrough {
            style = style.add_modifier(Modifier::CROSSED_OUT);
        }
        style
    }

    /// Completion/symbol kind → ink. One vocabulary projection shared by
    /// the picker's chips and the completion menu (0050 §4): four quiet
    /// families — callables, types, data, modules — unknown kinds neutral.
    pub(crate) fn kind(&self, kind: &str) -> Color {
        match kind {
            "fn" | "meth" | "new" | "func" | "ctor" => self.syn.function,
            "struct" | "class" | "iface" | "enum" | "variant" | "T" | "type" | "unit" | "impl" => {
                self.syn.r#type
            }
            "const" | "var" | "field" | "prop" | "value" => self.syn.string,
            "mod" | "ns" | "pkg" => self.syn.namespace,
            _ => self.secondary,
        }
    }

    /// Completion provenance → quiet ink. The ASCII tag stays the icon
    /// (no Nerd Font glyphs): language service in the type ink, buffer
    /// words in the string ink.
    pub(crate) fn source(&self, source: &str) -> Color {
        match source {
            "lsp" => self.syn.r#type,
            "buf" => self.syn.string,
            _ => self.muted,
        }
    }

    /// A semantic ink that clears 4.5:1 on the surface can fall short on
    /// a tint or selected band. Keep that plane and fall back to text.
    pub(crate) fn readable(&self, ink: Color, background: Color) -> Color {
        let (Color::Rgb(r, g, b), Color::Rgb(br, bg, bb)) = (ink, background) else {
            return self.text;
        };
        color(self.id.palette().readable(
            Rgb { r, g, b },
            Rgb {
                r: br,
                g: bg,
                b: bb,
            },
        ))
    }

    /// The base is pre-checked and the structural guides are not text.
    pub(crate) fn readable_source(&self, cell: Style) -> Style {
        match (cell.fg, cell.bg) {
            (Some(ink), Some(bg))
                if bg != self.base
                    && ink != self.text
                    && ink != self.guide
                    && ink != self.faint =>
            {
                cell.fg(self.readable(ink, bg))
            }
            _ => cell,
        }
    }

    /// Pull a colour toward the base for the picker's dimmed backdrop.
    pub(crate) fn dim(&self, c: Color) -> Color {
        let Color::Rgb(r, g, b) = c else {
            return c;
        };
        let base = self.id.palette().bg.base;
        let share = |cell: u8, of: u16| {
            u16::from(cell)
                .saturating_mul(of)
                .checked_div(100)
                .unwrap_or(0)
        };
        let m = |a: u8, b: u8| {
            u8::try_from(share(a, 45).saturating_add(share(b, 55))).unwrap_or(u8::MAX)
        };
        Color::Rgb(m(r, base.r), m(g, base.g), m(b, base.b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_syntax::{Class, Emphasis, Span};

    #[test]
    fn definitions_and_calls_share_ink_not_weight() {
        for id in ThemeId::ALL {
            let t = Tokens::new(id);
            let style = |class| {
                t.syntax(&Span {
                    start: 0,
                    end: 4,
                    class,
                    emphasis: Emphasis::default(),
                })
            };
            let plain = Style::default().fg(t.text);
            assert_eq!(style(Class::Function), plain);
            for definition in [Class::FunctionDefinition, Class::TypeDefinition] {
                assert_eq!(style(definition), plain.add_modifier(Modifier::BOLD));
            }
            assert_eq!(style(Class::Type), Style::default().fg(t.syn.r#type));
        }
    }
}
