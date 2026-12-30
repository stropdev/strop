//! The echo row (0088 §2): one row above the statusline, present only
//! while a message is live, so feedback can never hide an error in a
//! shared slot (0087 U1). A long message wraps to at most three rows
//! (B5) and clips after that; `:messages` keeps every message whole.
//! Precedence: the response to the last keypress
//! first — `Editor::message` is cleared on every key, so when it is set
//! it is fresh by construction — then retained feedback by severity
//! (failure > warning > info), then I/O activity. Errors stay until the
//! next keypress; the engine does not yet date its records, so retained
//! feedback stays until it is dismissed or resolved (`Space a`).

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;
use strop_engine::view::{EchoKind, EchoView};

use super::statusline::key_spans;
use super::style::Tokens;
use strop_engine::view::clip::{width, wrap};
use strop_engine::view::keyrow::fit_notice;

struct Echo {
    glyph: &'static str,
    color: Color,
    text: Color,
    bold_glyph: bool,
}

fn gather(view: &EchoView, t: &Tokens) -> Echo {
    let (glyph, color) = match view.kind {
        // a failed command says so in error ink (0110 §3.2)
        EchoKind::Failed => ("✗", t.diag.error),
        EchoKind::Message => ("›", t.text),
        EchoKind::Trail => ("‹", t.text),
        EchoKind::Question => ("›", t.muted),
        EchoKind::Warning => ("▲", t.diag.warning),
        EchoKind::Info => ("●", t.diag.info),
        EchoKind::Io => ("…", t.muted),
    };
    let plain = view.second.is_some() || view.kind == EchoKind::Question;
    Echo {
        glyph,
        color,
        text: if plain { t.text } else { color },
        bold_glyph: !plain,
    }
}

/// The most rows a message wraps to before it clips (`:messages` keeps
/// the whole text).
const MAX_ROWS: usize = 3;

/// Wrap before fitting hints: a long action can never cost a word.
struct Layout {
    echo: Echo,
    rows: Vec<String>,
    second_start: Option<usize>,
}

fn layout(view: &EchoView, t: &Tokens, cells: usize) -> Layout {
    let echo = gather(view, t);
    let text = strop_core::layout::printable_text(view.text.replace('\n', " · "));
    let body = cells.saturating_sub(3);
    let reserved = usize::from(view.second.is_some());
    let mut rows = wrap(&text, body, MAX_ROWS.saturating_sub(reserved));
    let second_start = view.second.as_ref().map(|second| {
        let start = rows.len();
        rows.extend(wrap(second, body, MAX_ROWS.saturating_sub(start)));
        start
    });
    Layout {
        echo,
        rows,
        second_start,
    }
}

/// How many rows the echo paints this frame (0 when no message is live):
/// cards above the statusline make room for them.
pub(super) fn rows(view: Option<&EchoView>, t: &Tokens, columns: u16) -> u16 {
    view.map_or(0, |view| {
        let layout = layout(view, t, usize::from(columns));
        u16::try_from(layout.rows.len().max(1)).unwrap_or(u16::MAX)
    })
}

/// Paint the rows above the statusline. They overlay the last pane rows,
/// so when the cursor line falls under them they step up above it: what
/// you are looking at stays visible while a message is live.
pub(super) fn render(
    view: Option<&EchoView>,
    caret: Option<(u16, u16)>,
    t: &Tokens,
    frame: &mut Frame,
    area: Rect,
) {
    if let Some(view) = view {
        paint(view, caret, t, frame, area, 0);
    }
}

/// A picker notice overlays the preview, not the editor behind it. Its
/// hints end at the same column as the count and open marks. The title
/// is outside the area so the reserved cursor row protects the field.
pub(super) fn render_picker(view: &EchoView, t: &Tokens, frame: &mut Frame, area: Rect) {
    let body = Rect {
        y: area.y.saturating_add(1),
        height: area.height.saturating_sub(1),
        ..area
    };
    paint(view, None, t, frame, body, 1);
}

fn paint(
    view: &EchoView,
    caret: Option<(u16, u16)>,
    t: &Tokens,
    frame: &mut Frame,
    area: Rect,
    hint_inset: usize,
) {
    if area.width < 8 || area.height < 4 {
        return;
    }
    let cells = usize::from(area.width);
    let layout = layout(view, t, cells);
    // never taller than the pane rows above the statusline, minus one
    // row for the cursor line to stay visible
    let fits = usize::from(area.height.saturating_sub(2));
    let count = u16::try_from(layout.rows.len().clamp(1, fits)).unwrap_or(u16::MAX);
    let mut bottom = area.bottom().saturating_sub(2);
    if let Some((_, row)) = caret {
        if row <= bottom && row.saturating_add(count) > bottom {
            bottom = row
                .saturating_sub(1)
                .max(area.y.saturating_add(count).saturating_sub(1));
        }
    }
    let top = bottom.saturating_add(1).saturating_sub(count);
    let style = Style::default().fg(layout.echo.text);
    for index in 0..count {
        let body = layout
            .rows
            .get(usize::from(index))
            .cloned()
            .unwrap_or_default();
        let last = index.saturating_add(1) == count;
        let lead = if index == 0 {
            let glyph = Style::default().fg(layout.echo.color);
            Span::styled(
                format!(" {} ", layout.echo.glyph),
                if layout.echo.bold_glyph {
                    glyph.add_modifier(Modifier::BOLD)
                } else {
                    glyph
                },
            )
        } else if layout.second_start == Some(usize::from(index)) {
            Span::styled(" › ", style.fg(t.muted))
        } else {
            Span::styled(
                "   ",
                if layout.echo.bold_glyph {
                    style.add_modifier(Modifier::BOLD)
                } else {
                    style
                },
            )
        };
        let spare = cells.saturating_sub(width(&body).saturating_add(3));
        let mut spans = vec![lead, Span::styled(body, style)];
        if last {
            spans.extend(key_spans(
                fit_notice(view.hints, view.right, spare.saturating_sub(hint_inset)),
                t,
            ));
        }
        let rect = Rect {
            y: top.saturating_add(index),
            height: 1,
            ..area
        };
        frame.render_widget(Clear, rect);
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface)),
            rect,
        );
    }
}
