//! Rendering: the render tree's root. Panes and diff decoration live
//! in `buffer`/`diff` (0010 §3); `statusline` owns the modeline and
//! `echo` the message row above it. Colours come from one per-frame
//! `Tokens` (`style.rs`, 0088 §2) and chrome from one primitive module
//! (`card.rs`); this module owns the welcome card and the cursor. While a
//! command line is open it is the bottom row (`cmdline`).
//! Overlay precedence (0001 §5.8 subset): search/incsearch < operator
//! preview < cursor. One accent colour (0001 §4).
#![deny(unreachable_pub)]

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

#[cfg(test)]
use strop_engine::editor::{self, Editor};
#[cfg(test)]
use strop_engine::keymap;
use strop_paint::View;

use buffer::paint::Scratch;

mod blame_card;
mod block;
#[cfg(test)]
mod block_frame_tests;
mod buffer;
pub(crate) mod card;
#[cfg(test)]
mod cards_tests;
mod cmdline;
mod completion;
pub(crate) mod diff;
mod documentation;
mod echo;
#[cfg(test)]
mod echo_tests;
mod field;
pub(crate) mod file_name;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod git_fixtures;
#[cfg(test)]
mod golden;
#[cfg(test)]
mod golden_block_tests;
#[cfg(test)]
mod golden_cards_tests;
#[cfg(test)]
mod golden_git_tests;
#[cfg(test)]
mod golden_indent_tests;
#[cfg(test)]
mod golden_modeline_tests;
#[cfg(test)]
mod golden_mouse_tests;
#[cfg(test)]
mod golden_selections_tests;
#[cfg(test)]
mod golden_tabs_tests;
#[cfg(test)]
mod golden_tests;
mod help;
mod hover_card;
mod menu;
#[path = "picker/mod.rs"]
mod picker;
mod recovery_card;
mod statusline;
pub(crate) mod style;
mod tabline;
#[cfg(test)]
mod tabline_tests;
mod terminal;
#[cfg(test)]
mod terminal_tests;
#[cfg(test)]
mod theme_tests;
#[cfg(test)]
mod welcome_tests;
mod which_key;

pub(crate) use style::Tokens;

/// The tokens a fresh `Editor` renders with (its default palette) —
/// the one place render tests take colours from.
#[cfg(test)]
pub(crate) fn tokens() -> Tokens {
    Tokens::new(strop_core::theme::ThemeId::default())
}

/// Toolkit rect → engine cell geometry (AR01: geometry enters the engine
/// only through this conversion; cells, never pixels).
pub(crate) fn to_cells(rect: Rect) -> strop_paint::CellRect {
    strop_paint::CellRect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Engine cell geometry → toolkit rect.
pub(crate) fn from_cells(cells: strop_paint::CellRect) -> Rect {
    Rect {
        x: cells.x,
        y: cells.y,
        width: cells.width,
        height: cells.height,
    }
}

/// AR01: paint is a readonly presentation query. The admitted engine
/// update (`Editor::prepare_view`, engine-side) owns hunk refresh,
/// visible-analysis/preview admission and viewport adjustment; the frame
/// boundary (`frame_capture::draw`, or the test `paint` helper) runs it
/// before this function. Paint may update its own frontend caches (the
/// ratatui cell buffer), never engine authority.
pub(crate) fn render(
    view: &View<'_>,
    scratch: &mut Scratch,
    frame: &mut Frame,
) -> Option<(u16, u16)> {
    let mut cursor = None;
    let area = frame.area();
    if !view.has_panes {
        return cursor;
    }
    // A frontend that skipped preparation paints a stale-revision view:
    // loud in tests, and never an engine mutation in any build.
    debug_assert_eq!(
        view.focus.geometry,
        strop_paint::ViewGeometry {
            columns: area.width,
            rows: area.height,
        },
        "paint without prepare_view for this geometry"
    );
    // One style table per frame (0088 §2): built here, borrowed below.
    let t = Tokens::new(view.focus.theme);

    let pane_area = buffer::active_area(&view.focus.layout, area);
    // A picker that owns the frame clears every cell of the pane layer:
    // painting it would be erased unseen (RFC 2026-11-28 D8).
    let covered = view
        .picker
        .as_ref()
        .and_then(|glue| glue.prepared?.layout.cleared(to_cells(area)))
        .is_some_and(|cleared| {
            covers(
                from_cells(cleared),
                buffer::layer_bounds(&view.focus.layout, area),
            )
        });
    if !covered {
        // pane geometry (heights feed the vertical viewport, widths the
        // horizontal origin) is decided per pane inside render_panes —
        // the full-area numbers were wrong in splits (0031 R6)
        buffer::render_panes(view, &t, scratch, frame, area, &mut cursor);
        tabline::render(&view.tab_line, &t, frame, area);
        // The welcome card is part of the pane layer: every card, the echo
        // row and the statusline paint over it, never the reverse.
        render_welcome(view.cards.welcome, &t, frame);
        echo::render(view.echo.as_ref(), view.caret, &t, frame, area);
    }
    cmdline::render(view.cmdline.as_ref(), &t, frame, area, &mut cursor);
    let caret = if view.cmdline.is_none() && !view.focus.terminal_input {
        place_buffer_cursor(view, frame, &mut cursor)
    } else {
        None
    };
    picker::render_picker(view, &t, frame, &mut cursor);
    recovery_card::render(view.cards.recovery.as_ref(), &t, frame);
    blame_card::render_blame_card(view.cards.blame.as_ref(), &t, frame);
    hover_card::render(view.cards.under.as_deref(), &t, frame, pane_area, caret);
    completion::render(view.completion.as_ref(), &t, frame, pane_area, caret);
    which_key::render_which_key(
        view.which_key.as_ref(),
        view.echo.as_ref(),
        &t,
        frame,
        caret,
    );
    // The active key row is never part of a dimmed picker backdrop.
    statusline::render(view.bottom.as_ref(), &t, frame, area);
    // Every widget can display external text (paths, LSP messages, shell output).
    // Enforce the printable-cell invariant at the final emission boundary too.
    for cell in &mut frame.buffer_mut().content {
        if cell.symbol().chars().any(char::is_control) {
            cell.set_symbol("\u{fffd}");
        }
    }
    cursor
}

/// Whether rectangle `a` holds every cell of `b` (the proved
/// `strop_kernel::viewport::covers`).
fn covers(a: Rect, b: Rect) -> bool {
    let cells = |r: Rect| strop_kernel::viewport::Rect {
        x: usize::from(r.x),
        y: usize::from(r.y),
        width: usize::from(r.width),
        height: usize::from(r.height),
    };
    strop_kernel::viewport::covers(cells(a), cells(b))
}

/// The readonly paint of a `View` built once for this frame, after the
/// admitted preparation for the frame's geometry. Returns where the caret
/// goes, if anywhere.
pub fn paint(view: &View<'_>, painter: &mut Painter, frame: &mut Frame) -> Option<(u16, u16)> {
    render(view, &mut painter.scratch, frame)
}

/// The frame boundary for tests: the admitted preparation for this frame's
/// geometry, then the readonly paint.
#[cfg(test)]
pub(crate) fn draw(
    editor: &mut Editor,
    painter: &mut Painter,
    frame: &mut Frame,
) -> Option<(u16, u16)> {
    let area = frame.area();
    editor.prepare_view(strop_paint::ViewGeometry {
        columns: area.width,
        rows: area.height,
    });
    let view = strop_engine::editor::paint_view::view(editor);
    paint(&view, painter, frame)
}

/// What the painter keeps between frames, so a steady frame allocates
/// nothing for it: the row scratch text. One per presentation.
#[derive(Default)]
pub struct Painter {
    scratch: Scratch,
}

impl Painter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Paint the buffer panes alone, as [`draw`] does inside a frame (what
    /// the allocation ceiling of a steady frame measures separately).
    pub fn paint_panes(&mut self, view: &View<'_>, frame: &mut Frame) {
        let area = frame.area();
        let t = Tokens::new(view.focus.theme);
        buffer::render_panes(view, &t, &mut self.scratch, frame, area, &mut None);
    }
}

/// The frame as text, one line per row: what a test looks at.
#[cfg(test)]
pub(crate) fn frame_string(editor: &mut Editor, cols: u16, rows: u16) -> std::io::Result<String> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows))?;
    let mut painter = Painter::new();
    terminal.draw(|frame| {
        draw(editor, &mut painter, frame);
    })?;
    Ok(grid_text(terminal.backend().buffer(), rows))
}

/// The rows `0..rows` of a grid as text, a line each.
pub fn grid_text(buffer: &ratatui::buffer::Buffer, rows: u16) -> String {
    let mut out = String::new();
    for y in 0..rows {
        for symbol in row_symbols(buffer, y) {
            out.push_str(symbol);
        }
        out.push('\n');
    }
    out
}

/// TestBackend retains covered cells beneath wide glyphs. Those cells are
/// not visible terminal text and must not leak into textual frame dumps.
pub fn row_symbols(buffer: &ratatui::buffer::Buffer, row: u16) -> impl Iterator<Item = &str> {
    let mut column = buffer.area.x;
    let right = buffer.area.right();
    std::iter::from_fn(move || {
        if column >= right {
            return None;
        }
        let symbol = buffer[(column, row)].symbol();
        let covered = ratatui::text::Span::raw(symbol).width().max(1);
        column += covered.min(usize::from(right - column)) as u16;
        Some(symbol)
    })
}

/// `draw` for tests that only look at the cells.
#[cfg(test)]
pub(crate) fn paint_editor(editor: &mut Editor, frame: &mut Frame) {
    draw(editor, &mut Painter::new(), frame);
}

/// Where the caret goes: the last painter to ask wins, so a picker's field
/// takes it from the buffer behind.
pub(crate) fn place_cursor(frame: &mut Frame, cursor: &mut Option<(u16, u16)>, at: (u16, u16)) {
    *cursor = Some(at);
    frame.set_cursor_position(at);
}

fn place_buffer_cursor(
    view: &View<'_>,
    frame: &mut Frame,
    cursor: &mut Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    // one projection shared with every painted caret: vertical top +
    // horizontal origin + fixed inset, checked, narrowed once
    let at = view.caret?;
    place_cursor(frame, cursor, at);
    Some(at)
}

/// First-launch card: brand + the keys that matter. Only on an
/// empty scratch buffer — once you're editing, it never intrudes.
fn render_welcome(shown: bool, t: &Tokens, frame: &mut Frame) {
    if !shown {
        return;
    }
    let area = frame.area();
    let keys = [
        ("space", "everything"),
        ("space ?", "keybindings"),
        (":w", "save"),
    ];
    let keys_row: usize = keys
        .iter()
        .map(|(key, desc)| {
            strop_paint::clip::width(key) + 2 + 1 + strop_paint::clip::width(desc) + 3
        })
        .sum();
    let tagline = "Vim's keys. Nothing to configure.";
    // Only keys that do what the card says (0091 B10).
    let note = "space f finds a file · space / searches the project";
    let content = keys_row
        .max(strop_paint::clip::width(note))
        .max(strop_paint::clip::width(tagline))
        + 4;
    // The card is alone on an empty screen: it takes the width its lines
    // need (clipping the first thing a user reads helps nobody) and
    // falls back to the 60 % rule only on terminals too narrow for that.
    let fits = u16::try_from(content)
        .ok()
        .filter(|content| content + 4 <= area.width);
    let (w, h) = (
        fits.unwrap_or_else(|| card::card_width(content, area.width)),
        9u16,
    );
    if area.width < w + 4 || area.height < h + 4 {
        return;
    }
    let rect = Rect {
        x: (area.width - w) / 2,
        y: (area.height - h) / 3,
        width: w,
        height: h,
    };
    let inner = card::Card::new("").render(frame, rect, t);
    let mut chips = Vec::new();
    for (index, (key, desc)) in keys.iter().enumerate() {
        if index > 0 {
            chips.push(Span::raw("   "));
        }
        chips.push(card::keycap(key, t));
        chips.push(Span::styled(
            format!(" {desc}"),
            Style::default().fg(t.muted),
        ));
    }
    let lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            "strop",
            Style::default().fg(t.text).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(tagline, Style::default().fg(t.secondary))),
        Line::from(""),
        Line::from(chips),
        Line::from(""),
        Line::from(Span::styled(note, Style::default().fg(t.muted))),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}
