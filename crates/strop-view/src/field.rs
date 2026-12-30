//! One printable cell projection for modal input fields, independent of grammar.
use super::style::Tokens;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use strop_core::id::DisplayColumn;
use strop_core::layout::{clip, printable_grapheme, LineLayout, RopeGraphemes};
use strop_picker::query::{HighlightSpan, Role};

pub(super) struct FieldLine {
    pub line: Line<'static>,
    pub cursor: Option<u16>,
    /// The cells of the first diagnosed span (an error or an unfinished
    /// value), as (column, width), when it is on screen: where a located
    /// message points (0109 decision 3).
    pub marked: Option<(u16, u16)>,
}

/// Only unqualified text takes the field's ink. Query syntax and
/// diagnostics keep their own roles even when the value is tinted.
pub(super) struct FieldInk<'a> {
    pub literal: Style,
    pub highlights: &'a [HighlightSpan],
}

/// Keep a cell free for the input, even when the label needs an ellipsis.
fn label_spans(label: &str, budget: usize, style: Style) -> (Vec<Span<'static>>, usize) {
    let mut spans = Vec::new();
    if label.is_empty() {
        return (spans, 0);
    }
    let text = format!("{label} ");
    let label = strop_engine::view::clip::clip_end(&text, budget);
    let mut prefix = 0;
    for (glyph, grapheme) in RopeGraphemes::new(label.as_ref().into(), 4) {
        let Some(visible) = clip(glyph, DisplayColumn::new(0), budget) else {
            continue;
        };
        let text = if visible.complete {
            printable_grapheme(&grapheme).to_string()
        } else {
            " ".repeat(visible.width)
        };
        spans.push(Span::styled(text, style));
        prefix = visible.x.saturating_add(visible.width);
    }
    (spans, prefix)
}

pub(super) fn project(
    t: &Tokens,
    label: &str,
    value: &str,
    caret: usize,
    active: bool,
    width: u16,
    ink: FieldInk<'_>,
) -> FieldLine {
    if width == 0 {
        return FieldLine {
            line: Line::default(),
            cursor: None,
            marked: None,
        };
    }
    let (mut spans, prefix) = label_spans(
        label,
        usize::from(width.saturating_sub(1)),
        Style::default().fg(if active { t.text } else { t.muted }),
    );
    let available = usize::from(width).saturating_sub(prefix);
    let layout = LineLayout::build(value, 4);
    let caret_cell = layout.cell_at_byte(caret.min(value.len())).get();
    let origin = DisplayColumn::new(caret_cell.saturating_sub(available.saturating_sub(1)));
    let mut used = 0usize;
    let diagnosed = ink
        .highlights
        .iter()
        .find(|span| matches!(span.role, Role::Error | Role::Incomplete))
        .map(|span| span.range.clone());
    let unmarked = if ink.highlights.is_empty() {
        ink.literal
    } else {
        // Spaces between query tokens don't belong to either token.
        Style::default().fg(t.text)
    };
    let mut marked: Option<(usize, usize)> = None;
    for (glyph, grapheme) in RopeGraphemes::new(value.into(), 4) {
        if glyph.cell.get() >= origin.get().saturating_add(available) {
            break;
        }
        let Some(visible) = clip(glyph, origin, available) else {
            continue;
        };
        let style = ink
            .highlights
            .iter()
            .rev()
            .find(|span| span.range.contains(&glyph.byte))
            .map_or(unmarked, |span| role_style(t, span.role, ink.literal));
        let text = if visible.complete && grapheme != "\t" {
            printable_grapheme(&grapheme).to_string()
        } else {
            " ".repeat(visible.width)
        };
        spans.push(Span::styled(text, style));
        if diagnosed
            .as_ref()
            .is_some_and(|range| range.contains(&glyph.byte))
        {
            let start = marked.map_or(visible.x, |(start, _)| start);
            marked = Some((start, visible.x.saturating_add(visible.width)));
        }
        used = visible.x.saturating_add(visible.width);
    }
    if active && caret == value.len() && used < available {
        spans.push(Span::styled("▏", t.here(crate::style::AccentRole::Caret)));
    }
    FieldLine {
        line: Line::from(spans),
        cursor: active.then_some(
            u16::try_from(prefix.saturating_add(caret_cell.saturating_sub(origin.get())))
                .unwrap_or(u16::MAX),
        ),
        marked: marked.map(|(start, end)| {
            (
                u16::try_from(prefix.saturating_add(start)).unwrap_or(u16::MAX),
                u16::try_from(end.saturating_sub(start)).unwrap_or(u16::MAX),
            )
        }),
    }
}

fn role_style(t: &Tokens, role: Role, literal: Style) -> Style {
    match role {
        Role::QualifierKey | Role::Punctuation => Style::default()
            .fg(t.syn.keyword)
            .add_modifier(Modifier::BOLD),
        Role::Operator => Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        Role::Literal => literal,
        Role::Value => Style::default()
            .fg(t.syn.r#type)
            .add_modifier(Modifier::BOLD),
        Role::Regex => Style::default().fg(t.syn.keyword),
        Role::Negation | Role::Error => Style::default()
            .fg(t.diag.error)
            .add_modifier(Modifier::UNDERLINED),
        Role::Incomplete => Style::default().fg(t.muted).add_modifier(Modifier::ITALIC),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caret_and_text_share_unicode_tab_and_resize_geometry() {
        let text = "界e\u{301}\talpha界omega";
        for width in [1, 4, 12, 40] {
            for caret in [0, 3, 6, text.len()] {
                let t = Tokens::new(strop_core::theme::ThemeId::Copper);
                let projection = project(
                    &t,
                    "find",
                    text,
                    caret,
                    true,
                    width,
                    FieldInk {
                        literal: Style::default().fg(t.text),
                        highlights: &[],
                    },
                );
                assert!(projection.line.width() <= usize::from(width));
                assert!(projection.cursor.is_some_and(|column| column < width));
                assert!(projection
                    .line
                    .spans
                    .iter()
                    .all(|span| !span.content.chars().any(char::is_control)));
            }
        }
    }
}
