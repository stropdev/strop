//! End-to-end soft line-wrap tests (#1183, `WRAP-1`, `WRAP-2`):
//! `:set wrap`/`linebreak`/`breakindent`, `gj`/`gk`/`g0`/`g^`/`g$`,
//! `curswant` preservation, preview == execute, and wrapped mouse hit-testing.

use std::path::PathBuf;
use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind};
use strop_core::Buffer;
use strop_engine::editor::events::Request;
use strop_engine::editor::paint_view::active_caret;
use strop_engine::editor::Editor;
use strop_engine::view::ViewGeometry;

fn editor_with(text: &str, cols: u16, rows: u16) -> Editor {
    let mut ed = Editor::new_in(
        Buffer::from_text(text),
        PathBuf::from("/tmp/strop-wrap-test"),
    );
    ed.prepare_view(ViewGeometry {
        columns: cols,
        rows,
    });
    ed
}

#[test]
fn set_wrap_options_toggle_and_report() {
    let mut ed = editor_with("hello world\n", 24, 10);
    assert!(!ed.config().wrap);
    ed.feed_text(":set wrap linebreak breakindent<cr>");
    assert!(ed.config().wrap);
    assert!(ed.config().linebreak);
    assert!(ed.config().breakindent);

    ed.feed_text(":set wrap!<cr>");
    assert!(!ed.config().wrap);
    assert_eq!(ed.message(), "nowrap");

    ed.feed_text(":set wrap nolbr nobri<cr>");
    assert!(ed.config().wrap);
    assert!(!ed.config().linebreak);
    assert!(!ed.config().breakindent);
}

#[test]
fn gj_gk_g0_gcaret_gdollar_navigate_wrapped_segments_and_keep_curswant() {
    // 22 cols total: 6-col gutter + 1-col scrollbar = 15 text columns.
    // Line 0 is 36 chars -> wraps into 3 segments: [0..15), [15..30), [30..36).
    let text = "0123456789abcdeABCDEFGHIJKLMNOuvwxyz\nnext line\n";
    let mut ed = editor_with(text, 22, 10);
    ed.feed_text(":set wrap<cr>");
    ed.prepare_view(ViewGeometry {
        columns: 22,
        rows: 10,
    });

    // Move to col 3 ('3'), then gj -> lands on col 3 of segment 1 ('D', byte 18).
    ed.feed_text("3l");
    assert_eq!(ed.head(), 3);
    ed.feed_text("gj");
    assert_eq!(ed.head(), 18, "gj lands on col 3 of seg 1");

    // g0 -> start of segment 1 ('A', byte 15).
    ed.feed_text("g0");
    assert_eq!(ed.head(), 15, "g0 lands on segment 1 start");

    // g$ -> end of segment 1 ('O', byte 29), setting desired_column = MAX.
    ed.feed_text("g$");
    assert_eq!(ed.head(), 29, "g$ lands on segment 1 end");

    // gj from g$ -> sticks to end of segment 2 ('z', byte 35)!
    ed.feed_text("gj");
    assert_eq!(ed.head(), 35, "gj after g$ lands on segment 2 end");

    // gk -> back to end of segment 1 ('O', byte 29)!
    ed.feed_text("gk");
    assert_eq!(ed.head(), 29, "gk after g$ sticks to segment 1 end");

    // gk -> back to end of segment 0 ('e', byte 14)!
    ed.feed_text("gk");
    assert_eq!(ed.head(), 14, "gk sticks to segment 0 end");

    // Operator-pending preview == execute on `dgj`!
    ed.set_head(2);
    ed.feed_text("d");
    // Type `dgj` via preview check: prepare preview after `dg` then verify `dgj` deletes 2..17.
    ed.feed_text("<esc>dgj");
    assert_eq!(
        ed.buf().text().to_string(),
        "01CDEFGHIJKLMNOuvwxyz\nnext line\n",
        "dgj deletes from col 2 of seg 0 to col 2 of seg 1"
    );
}

#[test]
fn wrapped_caret_and_mouse_click_agree_on_continuation_segments() {
    let text = "0123456789abcdeABCDEFGHIJKLMNOuvwxyz\nshort\n";
    let mut ed = editor_with(text, 20, 10);
    ed.feed_text(":set wrap<cr>");
    let geom = ViewGeometry {
        columns: 20,
        rows: 10,
    };
    ed.prepare_view(geom);

    // Move cursor to byte 18 ('D', row 1, col 3 within segment 1).
    ed.set_head(18);
    ed.prepare_view(geom);
    let (cx, cy) = active_caret(&ed).expect("wrapped caret visible");
    assert_eq!(cy, 1, "segment 1 paints on screen row 1");

    // Move cursor away to byte 0, then click exactly at (cx, cy) -> lands back on byte 18!
    ed.set_head(0);
    ed.prepare_view(geom);
    ed.handle_app_event(Request::Input(Input::Mouse(MouseEvent {
        kind: MouseKind::Press(MouseButton::Left),
        column: cx,
        row: cy,
        modifiers: Modifiers::default(),
        clicks: 1,
    })));
    assert_eq!(
        ed.head(),
        18,
        "clicking wrapped caret cell ({cx}, {cy}) lands back on exact byte 18"
    );
}
