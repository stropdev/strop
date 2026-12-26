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
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use strop_paint::{EchoKind, EchoView};

use super::card::{hint_spans, Hint};
use super::style::Tokens;
use strop_paint::clip::{width, wrap};

struct Echo {
    glyph: &'static str,
    color: Color,
    text: String,
    hint: Option<Hint<'static>>,
}

fn gather(view: &EchoView, t: &Tokens) -> Echo {
    let (glyph, color) = match view.kind {
        // a failed command says so in error ink (0110 §3.2)
        EchoKind::Failed | EchoKind::Failure => ("✗", t.error),
        EchoKind::Message => ("›", t.text),
        EchoKind::Warning => ("▲", t.warning),
        EchoKind::Info => ("●", t.info),
        EchoKind::Io => ("…", t.muted),
    };
    let hint = match view.kind {
        EchoKind::Failure | EchoKind::Warning | EchoKind::Info => Some(if view.actions {
            Hint {
                key: "space a",
                desc: "actions",
            }
        } else {
            Hint {
                key: ":explain",
                desc: "why",
            }
        }),
        EchoKind::Failed | EchoKind::Message | EchoKind::Io => None,
    }
    .filter(|_| view.second.is_none());
    Echo {
        glyph,
        color,
        text: view.text.clone(),
        hint,
    }
}

/// The most rows a message wraps to before it clips (`:messages` keeps
/// the whole text).
const MAX_ROWS: usize = 3;

/// The echo laid out for one width: wrapped body rows and the hint that
/// rides the last row.
struct Layout {
    echo: Echo,
    rows: Vec<String>,
    second_start: Option<usize>,
    hint: Vec<Span<'static>>,
    hint_w: usize,
}

fn layout(view: Option<&EchoView>, t: &Tokens, cells: usize) -> Option<Layout> {
    let view = view?;
    let echo = gather(view, t);
    let text = strop_core::layout::printable_text(echo.text.replace('\n', " · "));
    let hint = echo
        .hint
        .map(|hint| hint_spans(&[hint], cells.checked_div(2).unwrap_or(0), t))
        .unwrap_or_default();
    let hint_w: usize = hint.iter().map(|span| width(&span.content)).sum();
    let body = cells.saturating_sub(hint_w.saturating_add(3));
    let reserved = usize::from(view.second.is_some());
    let mut rows = wrap(&text, body, MAX_ROWS.saturating_sub(reserved));
    let second_start = view.second.as_ref().map(|second| {
        let start = rows.len();
        rows.extend(wrap(second, body, MAX_ROWS.saturating_sub(start)));
        start
    });
    Some(Layout {
        echo,
        rows,
        second_start,
        hint,
        hint_w,
    })
}

/// How many rows the echo paints this frame (0 when no message is live):
/// cards above the statusline make room for them.
pub(super) fn rows(view: Option<&EchoView>, t: &Tokens, columns: u16) -> u16 {
    layout(view, t, usize::from(columns)).map_or(0, |layout| {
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
    if area.width < 8 || area.height < 4 {
        return;
    }
    let cells = usize::from(area.width);
    let Some(layout) = layout(view, t, cells) else {
        return;
    };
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
    let notice = layout.second_start.is_some();
    let style = Style::default().fg(if notice { t.text } else { layout.echo.color });
    for index in 0..count {
        let body = layout
            .rows
            .get(usize::from(index))
            .cloned()
            .unwrap_or_default();
        let last = index.saturating_add(1) == count;
        let lead = if index == 0 {
            let glyph = style.fg(layout.echo.color);
            Span::styled(
                format!(" {} ", layout.echo.glyph),
                if notice {
                    glyph
                } else {
                    glyph.add_modifier(Modifier::BOLD)
                },
            )
        } else if layout.second_start == Some(usize::from(index)) {
            Span::styled(" › ", style.fg(t.muted))
        } else {
            Span::styled("   ", style.add_modifier(Modifier::BOLD))
        };
        let pad = cells.saturating_sub(width(&body).saturating_add(3).saturating_add(if last {
            layout.hint_w
        } else {
            0
        }));
        let mut spans = vec![lead, Span::styled(body, style), Span::raw(" ".repeat(pad))];
        if last {
            spans.extend(layout.hint.iter().cloned());
        }
        let rect = Rect {
            y: top.saturating_add(index),
            height: 1,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(Style::default().bg(t.surface)),
            rect,
        );
    }
}
