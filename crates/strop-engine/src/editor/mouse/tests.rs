//! The mouse against the frame on screen: clicks, drags, the wheel, and
//! the painter-to-click round trip.

use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind, Wheel};
use strop_core::layout::{clip, RopeGraphemes};
use strop_core::Buffer;

use crate::editor::prepare::ViewGeometry;
use crate::editor::{Editor, Mode};

const GEOMETRY: ViewGeometry = ViewGeometry {
    columns: 60,
    rows: 12,
};

fn editor(text: &str) -> Editor {
    let mut editor = Editor::new(Buffer::from_text(text));
    editor.prepare_view(GEOMETRY);
    editor
}

fn send(editor: &mut Editor, kind: MouseKind, (column, row): (u16, u16), clicks: u8) {
    editor.handle_frontend_input(Input::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: Modifiers::default(),
        clicks,
    }));
}

fn press(editor: &mut Editor, at: (u16, u16)) {
    send(editor, MouseKind::Press(MouseButton::Left), at, 1);
    send(editor, MouseKind::Release(MouseButton::Left), at, 1);
}

/// The screen cell of text cell `cell` on screen row `row` of pane `pane`.
fn cell(editor: &Editor, pane: usize, row: usize, cell: usize) -> (u16, u16) {
    let prepared = editor.prepared_view().panes[pane];
    let inset = editor.left_inset(prepared.doc);
    let x = usize::from(prepared.budget.x) + inset + cell - prepared.hscroll.get();
    (
        u16::try_from(x).unwrap(),
        prepared.budget.y + u16::try_from(row).unwrap(),
    )
}

#[test]
fn a_click_lands_on_the_glyph_under_the_pointer() {
    // "a界\tb": cells a=0, 界=1-2, tab=3, b=4
    let mut editor = editor("first\na界\tb\n");
    for (column, byte) in [(0, 6), (1, 7), (2, 7), (3, 10), (4, 11)] {
        let at = cell(&editor, 0, 1, column);
        press(&mut editor, at);
        assert_eq!(editor.head(), byte, "cell {column}");
    }
    // past the end Normal stays on the last glyph
    let at = cell(&editor, 0, 1, 30);
    press(&mut editor, at);
    assert_eq!(editor.head(), 11);
    // the gutter is the line's first column, below the text the last line
    let prepared = editor.prepared_view().panes[0];
    press(&mut editor, (prepared.budget.x, prepared.budget.y));
    assert_eq!(editor.head(), 0);
    let at = cell(&editor, 0, 8, 2);
    press(&mut editor, at);
    assert_eq!(editor.head(), 7, "below the last line: the last line");
}

#[test]
fn in_insert_a_click_may_sit_after_the_last_glyph() {
    let mut editor = editor("one\ntwo\n");
    editor.feed_text("i");
    let at = cell(&editor, 0, 1, 9);
    press(&mut editor, at);
    assert_eq!(editor.mode, Mode::Insert);
    assert_eq!(editor.head(), 7);
}

#[test]
fn a_click_ends_visual_and_cancels_a_pending_operator() {
    let mut editor = editor("alpha beta\ngamma\n");
    editor.feed_text("d");
    let at = cell(&editor, 0, 1, 2);
    press(&mut editor, at);
    assert_eq!(editor.head(), 13);
    editor.feed_text("x");
    assert_eq!(editor.buf().text().to_string(), "alpha beta\ngama\n");
    editor.prepare_view(GEOMETRY);
    editor.feed_text("v");
    let at = cell(&editor, 0, 0, 6);
    press(&mut editor, at);
    assert_eq!(editor.mode, Mode::Normal);
    assert_eq!(editor.head(), 6);
}

#[test]
fn a_click_focuses_the_pane_under_the_pointer() {
    let mut editor = editor("left\nright\n");
    editor.feed_text(":vs<cr>");
    editor.prepare_view(GEOMETRY);
    let other = 1 - editor.active_pane;
    let at = cell(&editor, other, 1, 3);
    press(&mut editor, at);
    assert_eq!(editor.active_pane, other);
    assert_eq!(editor.head(), 8);
}

#[test]
fn a_click_on_a_frame_the_text_left_behind_is_dropped() {
    let mut editor = editor("one\ntwo\n");
    editor.feed_text("ddu");
    let before = editor.head();
    let at = cell(&editor, 0, 1, 1);
    press(&mut editor, at);
    assert_eq!(editor.head(), before, "the frame on screen is stale");
    editor.prepare_view(GEOMETRY);
    let at = cell(&editor, 0, 1, 1);
    press(&mut editor, at);
    assert_eq!(editor.head(), 5);
}

#[test]
fn a_drag_selects_from_the_press_to_the_pointer() {
    let mut editor = editor("alpha beta\ngamma delta\n");
    let left = MouseButton::Left;
    let at = cell(&editor, 0, 0, 2);
    send(&mut editor, MouseKind::Press(left), at, 1);
    let at = cell(&editor, 0, 1, 3);
    send(&mut editor, MouseKind::Drag(left), at, 1);
    let at = cell(&editor, 0, 1, 3);
    send(&mut editor, MouseKind::Release(left), at, 1);
    assert_eq!(editor.mode, Mode::Visual);
    assert_eq!((editor.anchor(), editor.head()), (2, 14));
    editor.feed_text("d");
    assert_eq!(editor.buf().text().to_string(), "ala delta\n");
}

#[test]
fn a_drag_past_the_bottom_edge_scrolls_a_line_per_report() {
    let text: String = (0..40).map(|n| format!("line {n}\n")).collect();
    let mut editor = editor(&text);
    let rows = usize::from(editor.prepared_view().panes[0].budget.height);
    let left = MouseButton::Left;
    let at = cell(&editor, 0, 0, 0);
    send(&mut editor, MouseKind::Press(left), at, 1);
    let below = (cell(&editor, 0, 0, 0).0, GEOMETRY.rows + 3);
    send(&mut editor, MouseKind::Drag(left), below, 1);
    send(&mut editor, MouseKind::Drag(left), below, 1);
    assert_eq!(editor.view_top(), 2);
    assert_eq!(editor.mode, Mode::Visual);
    assert_eq!(editor.buf().line_of(editor.head()), rows + 1);
}

#[test]
fn double_and_triple_clicks_select_the_word_and_the_line() {
    let mut editor = editor("alpha beta gamma\n");
    let at = cell(&editor, 0, 0, 7);
    send(&mut editor, MouseKind::Press(MouseButton::Left), at, 1);
    send(&mut editor, MouseKind::Press(MouseButton::Left), at, 2);
    assert_eq!(editor.mode, Mode::Visual);
    assert_eq!((editor.anchor(), editor.head()), (6, 9));
    send(&mut editor, MouseKind::Press(MouseButton::Left), at, 3);
    assert_eq!(editor.mode, Mode::VisualLine);
}

#[test]
fn a_right_press_extends_the_selection_to_the_pointer() {
    let mut editor = editor("alpha beta gamma\n");
    let at = cell(&editor, 0, 0, 2);
    press(&mut editor, at);
    let at = cell(&editor, 0, 0, 8);
    send(&mut editor, MouseKind::Press(MouseButton::Right), at, 1);
    assert_eq!(editor.mode, Mode::Visual);
    assert_eq!((editor.anchor(), editor.head()), (2, 8));
}

#[test]
fn the_wheel_scrolls_the_pane_under_the_pointer_and_the_next_frame_keeps_it() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let mut editor = editor(&text);
    editor.feed_text(":vs<cr>");
    editor.prepare_view(GEOMETRY);
    let active = editor.active_pane;
    let other = 1 - active;
    let over = cell(&editor, other, 2, 1);
    for _ in 0..2 {
        send(&mut editor, MouseKind::Wheel(Wheel::Down), over, 1);
    }
    assert_eq!(editor.active_pane, active, "the wheel does not focus");
    assert_eq!(editor.panes[other].view_top, 6);
    let head = editor.panes[other].sels.primary().head;
    assert_eq!(editor.buf().line_of(head), 6, "the cursor is pulled in");
    editor.prepare_view(GEOMETRY);
    assert_eq!(editor.panes[other].view_top, 6);
    // the focused pane: the next frame's follow leaves the wheel's top
    let here = cell(&editor, active, 2, 1);
    send(&mut editor, MouseKind::Wheel(Wheel::Down), here, 1);
    editor.prepare_view(GEOMETRY);
    assert_eq!(editor.view_top(), 3);
    assert_eq!(editor.buf().line_of(editor.head()), 3);
    send(&mut editor, MouseKind::Wheel(Wheel::Up), here, 1);
    assert_eq!(editor.view_top(), 0);
    assert_eq!(editor.buf().line_of(editor.head()), 3, "still on screen");
}

#[test]
fn the_wheel_sideways_scrolls_cells_and_pulls_the_cursor() {
    let mut editor = editor(&format!("{}\n", "x".repeat(200)));
    let over = cell(&editor, 0, 0, 1);
    send(&mut editor, MouseKind::Wheel(Wheel::Right), over, 1);
    assert_eq!(editor.view().hscroll.get(), 6);
    assert_eq!(editor.head(), 6);
    send(&mut editor, MouseKind::Wheel(Wheel::Left), over, 1);
    assert_eq!(editor.view().hscroll.get(), 0);
    assert_eq!(editor.head(), 6);
}

#[test]
fn set_mouse_turns_capture_off_and_on() {
    let mut editor = editor("one\ntwo\n");
    assert!(editor.mouse_capture(), "on by default");
    editor.feed_text(":set mouse=<cr>");
    assert!(!editor.mouse_capture());
    let at = cell(&editor, 0, 1, 1);
    press(&mut editor, at);
    assert_eq!(editor.head(), 0, "reports are not the editor's");
    editor.feed_text(":set mouse=a<cr>");
    assert!(editor.mouse_capture());
    let at = cell(&editor, 0, 1, 1);
    press(&mut editor, at);
    assert_eq!(editor.head(), 5);
}

#[test]
fn ctrl_y_keeps_the_screen_column_not_the_byte_column() {
    // the cursor on `X` of `abcdX`, below `ééééX`: Ctrl-Y lands on `X`
    let mut editor = Editor::new(Buffer::from_text("ééééX\nabcdX\n"));
    editor.feed_text("jG$");
    editor.scroll_to_cursor(1);
    assert_eq!(editor.view_top(), 1);
    editor.feed_text("<c-y>");
    assert_eq!(editor.view_top(), 0);
    assert_eq!(editor.head(), 8, "the X of ééééX");
}

#[test]
fn a_counted_ctrl_e_puts_the_cursor_where_vim_does_and_the_frame_shows_it() {
    let text: String = (0..100).map(|n| format!("{n}\n")).collect();
    let mut editor = Editor::new(Buffer::from_text(&text));
    editor.prepare_view(ViewGeometry {
        columns: 40,
        rows: 13,
    });
    let rows = editor.view_rows();
    editor.feed_text("95<c-e>");
    assert_eq!(editor.buf().line_of(editor.head()), 95, "Vim's cursor line");
    editor.prepare_view(ViewGeometry {
        columns: 40,
        rows: 13,
    });
    // the frame shows the last full screen, with the cursor on it
    assert_eq!(editor.view_top(), 100 - rows);
    assert_eq!(editor.buf().line_of(editor.head()), 95);
}

/// A small seeded generator: the property is deterministic.
struct Seed(u64);
impl Seed {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

/// For every glyph the painter draws (its iterator, its tab width and the
/// proved `clip`, at several origins), a click on each of its cells lands
/// on its byte.
#[test]
fn a_click_on_any_cell_the_painter_drew_lands_on_that_glyph() {
    const PIECES: &[&str] = &[
        "a", "b", "\t", "界", "😀", "e\u{301}", "\u{1b}", "\u{7f}", " ", "ﬁ", "가",
    ];
    let mut seed = Seed(0x5eed_cafe);
    for _ in 0..40 {
        let line: String = (0..seed.next(30) + 1)
            .map(|_| PIECES[seed.next(PIECES.len())])
            .collect();
        let mut editor = editor(&format!("{line}\n"));
        let doc = editor.current();
        let tab = editor.indentation_at(doc, 0).tab.max(1);
        let width =
            usize::from(editor.prepared_view().panes[0].budget.width) - editor.left_inset(doc);
        for origin in [0, 1, 3, 7] {
            editor.view_mut().hscroll = strop_core::id::DisplayColumn::new(origin);
            editor.prepare_view(GEOMETRY);
            editor.view_mut().hscroll = strop_core::id::DisplayColumn::new(origin);
            editor.prepared.panes[0].hscroll = strop_core::id::DisplayColumn::new(origin);
            for (glyph, _) in RopeGraphemes::new(line.as_str().into(), tab) {
                let Some(visible) = clip(glyph, strop_core::id::DisplayColumn::new(origin), width)
                else {
                    continue;
                };
                for k in 0..visible.width {
                    let target =
                        super::hit::glyph_byte(editor.buf(), 0, origin + visible.x + k, tab, false);
                    assert_eq!(target, glyph.byte, "{line:?} origin {origin} cell {k}");
                    let prepared = editor.prepared_view().panes[0];
                    let x = usize::from(prepared.budget.x) + editor.left_inset(doc) + visible.x + k;
                    let hit = super::hit::hit_in(
                        &editor,
                        0,
                        u16::try_from(x).unwrap(),
                        prepared.budget.y,
                        0,
                        false,
                    )
                    .expect("a hit on the frame on screen");
                    assert_eq!(hit.byte, glyph.byte, "{line:?} origin {origin} screen {x}");
                }
            }
        }
    }
}

#[test]
fn a_click_closes_a_pending_key_card_and_never_answers_it() {
    let mut text = String::from("(alpha) beta\ngamma\n");
    text.push_str(&"filler\n".repeat(40));
    let mut editor = editor(&text);
    let card = crate::editor::cards::pending_card;
    // the wheel leaves the card and its pending key alone
    editor.feed_text("m");
    assert!(card(&editor).is_some(), "`m` opens the match card");
    let over = cell(&editor, 0, 2, 1);
    send(&mut editor, MouseKind::Wheel(Wheel::Down), over, 1);
    assert!(
        card(&editor).is_some(),
        "the wheel does not answer the card"
    );
    send(&mut editor, MouseKind::Wheel(Wheel::Up), over, 1);
    editor.prepare_view(GEOMETRY);
    // a click cancels the pending key: the next key is a fresh command
    let at = cell(&editor, 0, 1, 2);
    press(&mut editor, at);
    assert!(card(&editor).is_none(), "the click closes the card");
    assert_eq!(editor.head(), 15);
    editor.feed_text("x");
    assert!(editor
        .buf()
        .text()
        .to_string()
        .starts_with("(alpha) beta\ngama\n"));
    // the marks card after `gm`: `x` after the click deletes, sets no mark
    editor.prepare_view(GEOMETRY);
    editor.feed_text("gm");
    assert!(card(&editor).is_some(), "`gm` opens the marks card");
    let at = cell(&editor, 0, 0, 1);
    press(&mut editor, at);
    assert!(card(&editor).is_none());
    editor.feed_text("x");
    assert!(editor.buf().text().to_string().starts_with("(lpha) beta\n"));
}

/// Many-selections RFC (as built): a click with several cursors leaves one,
/// at the pointer; while `Q` plants, a click moves only the main cursor and
/// the planted one stays; a drag selects one range and ends planting.
#[test]
fn clicks_and_drags_with_several_cursors() {
    let mut editor = editor("alpha beta\ngamma delta\n");
    editor.feed_text(" c");
    assert_eq!(editor.sels().count(), 2);
    let at = cell(&editor, 0, 0, 6);
    press(&mut editor, at);
    assert_eq!(editor.sels().heads(), vec![6]);
    editor.feed_text("0Q");
    let at = cell(&editor, 0, 1, 6);
    press(&mut editor, at);
    assert!(editor.planting());
    let mut heads = editor.sels().heads();
    heads.sort_unstable();
    assert_eq!(heads, vec![0, 17]);
    let left = MouseButton::Left;
    let at = cell(&editor, 0, 1, 0);
    send(&mut editor, MouseKind::Press(left), at, 1);
    let at = cell(&editor, 0, 1, 4);
    send(&mut editor, MouseKind::Drag(left), at, 1);
    assert!(!editor.planting());
    assert_eq!(editor.mode, Mode::Visual);
    assert_eq!(editor.sels().count(), 1);
}
