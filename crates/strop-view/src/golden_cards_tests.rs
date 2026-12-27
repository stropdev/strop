//! Golden frames for the pending-key cards (pending-key cards RFC §2) at
//! 100×30 in `copper`: one per kind of card. None may need a "more"
//! footer at that size: every prefix card fits.

use super::golden::assert_golden;
use super::golden_tests::{editor, frame, settle_analysis, workspace};
use strop_core::theme::ThemeId;

const SIZE: (u16, u16) = (100, 30);

fn card(name: &str, keys: &str) {
    let root = workspace();
    let mut editor = editor(&root, ThemeId::Copper);
    // something in two registers, for the register card
    editor.feed_text("\"ayyj\"byyk");
    editor.feed_text(keys);
    let mut settle = settle_analysis();
    let grid = frame(&mut editor, &mut settle, SIZE);
    let text = super::golden::render_text(&grid);
    assert!(!text.contains(" more"), "{name}: the card is cut\n{text}");
    assert_golden(&format!("card-{name}-copper-{}x{}", SIZE.0, SIZE.1), &grid);
}

#[test]
fn narrow_cards_count_the_unseen_choices() {
    let root = workspace();
    for (keys, name, group) in [(" ", "space", "Find"), ("g", "g", "Go to")] {
        let mut editor = editor(&root, ThemeId::Copper);
        editor.feed_text(keys);
        let grid = frame(&mut editor, &mut settle_analysis(), (48, 24));
        let text = crate::grid_text(&grid, 24);
        assert!(text.contains(group) && text.contains(" more"), "{text}");
        assert_golden(&format!("card-{name}-copper-48x24"), &grid);
    }
}

#[test]
fn card_g() {
    card("g", "g");
}

#[test]
fn card_z() {
    card("z", "z");
}

#[test]
fn card_ctrl_w() {
    card("ctrl-w", "<c-w>");
}

#[test]
fn card_brackets() {
    card("open-bracket", "[");
    card("close-bracket", "]");
}

#[test]
fn card_space() {
    card("space", " ");
}

#[test]
fn card_registers() {
    card("registers", "\"");
}

#[test]
fn card_operator() {
    card("delete", "d");
}

#[test]
fn card_objects() {
    card("delete-inside", "di");
}

#[test]
fn card_match() {
    card("match", "m");
}

#[test]
fn card_pairs() {
    card("pair-find", "md");
    card("pair-wrap", "mr(");
    card("pair-after-a-motion", "msiw");
    card("pair-visual", "vems");
}

#[test]
fn card_marks() {
    card("marks", "gm");
}
