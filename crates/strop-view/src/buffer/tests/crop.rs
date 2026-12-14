//! Crop equivalence (RFC 2026-11-28 D3): the cell painter writes only the
//! visible window, so the window must equal the whole document painted and
//! cropped. An inactive pane painted at `(top, origin)` with `W×H` text
//! cells equals the same document painted at `(0, 0)` into an
//! `(origin + W)×(top + H)` pane and cropped, the fixed gutter kept, and a
//! glyph cut at an edge shown as blanks in its own style. Seeded random
//! buffers (ASCII, wide, combining, emoji, tabs, control characters, CRLF)
//! in every palette.

use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer as Grid, Cell};
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::Terminal;
use strop_core::id::DisplayColumn;
use strop_core::theme::ThemeId;

use super::super::{render_pane, PaneView};
use crate::editor::Editor;
use crate::Tokens;

/// xorshift64: deterministic and dependency-free.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "let",
    " ",
    "value",
    "_",
    "x",
    "=",
    "(",
    ")",
    ";",
    "  ",
    "漢",
    "字",
    "e\u{301}",
    "a\u{308}\u{301}",
    "\t",
    "\u{1}",
    "\u{7f}",
    "🙂",
    "👩\u{200d}💻",
    "\u{200b}",
    "é",
    "─",
    "x\t",
    "\r",
];

fn document(rng: &mut Seeded) -> String {
    let lines = 1 + rng.below(30);
    let newline = if rng.below(4) == 0 { "\r\n" } else { "\n" };
    let mut text = String::new();
    for _ in 0..lines {
        for _ in 0..rng.below(40) {
            text.push_str(PIECES[rng.below(PIECES.len())]);
        }
        text.push_str(newline);
    }
    text
}

fn paint(t: &Tokens, view: &PaneView, width: u16, height: u16) -> Grid {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| {
            render_pane(
                t,
                &mut Default::default(),
                frame,
                Rect::new(0, 0, width, height),
                view,
                None,
            )
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

/// A cut glyph's blank: its style, no glyph.
fn blank(of: &Cell) -> Cell {
    let mut cell = of.clone();
    cell.set_symbol(" ");
    cell
}

fn cells(symbol: &str) -> usize {
    Span::raw(symbol).width()
}

/// `whole` cropped to the window: the gutter's `inset` cells as they are,
/// text cells from `origin`, rows from `top`.
fn crop(
    whole: &Grid,
    inset: usize,
    origin: usize,
    top: usize,
    width: usize,
    height: usize,
) -> Grid {
    let area = Rect::new(0, 0, (inset + width) as u16, height as u16);
    let mut window = Grid::empty(area);
    for y in 0..height {
        for x in 0..inset + width {
            let from = if x < inset { x } else { x + origin };
            let at = |x: usize| &whole[(x as u16, (y + top) as u16)];
            let mut cell = at(from).clone();
            if x == inset && origin > 0 && cells(at(from - 1).symbol()) > 1 {
                // a wide glyph the left edge cuts
                cell = blank(at(from - 1));
            } else if x == inset + width - 1 && x >= inset && cells(cell.symbol()) > 1 {
                // a wide glyph the right edge cuts
                cell = blank(&cell);
            }
            window[(x as u16, y as u16)] = cell;
        }
    }
    window
}

fn first_difference(want: &Grid, got: &Grid) -> Option<(u16, u16)> {
    let area = want.area;
    (0..area.height)
        .flat_map(|y| (0..area.width).map(move |x| (x, y)))
        .find(|&at| want[at] != got[at])
}

#[test]
fn a_window_is_the_whole_document_cropped() {
    let mut rng = Seeded(0x05ee_d0d3);
    for case in 0..200 {
        let text = document(&mut rng);
        let editor = Editor::new(strop_core::Buffer::from_text(&text));
        let doc = editor.current();
        let lines = editor.buf().len_lines();
        let inset = editor.left_inset(doc);
        let top = rng.below(lines + 2);
        let origin = rng.below(30);
        let width = 1 + rng.below(40);
        let height = 1 + rng.below(12);
        let cursor = editor.buf().line_start(rng.below(lines));
        let over = strop_paint::overlays::Overlays::default();
        let body = strop_engine::editor::paint_view::pane_body(&editor, doc).unwrap();
        let view = |top, origin| PaneView {
            body: &body,
            doc,
            cursor,
            view_top: top,
            hscroll: DisplayColumn::new(origin),
            overlays: false,
            terminal: None,
            marks: &strop_paint::marks::NoMarks,
            now: 0,
            over: &over,
        };
        for theme in ThemeId::ALL {
            let t = Tokens::new(theme);
            let window = paint(
                &t,
                &view(top, origin),
                (inset + width) as u16,
                height as u16,
            );
            let whole = paint(
                &t,
                &view(0, 0),
                (inset + origin + width) as u16,
                (top + height) as u16,
            );
            let want = crop(&whole, inset, origin, top, width, height);
            if let Some(at) = first_difference(&want, &window) {
                panic!(
                    "case {case} {theme:?}: top {top} origin {origin} {width}x{height}, \
                     cell {at:?}: want {:?} got {:?}\ntext {text:?}",
                    want[at], window[at]
                );
            }
        }
    }
}
