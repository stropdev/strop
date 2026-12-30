//! Golden frames for the pending-key cards (pending-key cards RFC §2) at
//! 100×30 in every palette: one per kind of card. None may need a "more"
//! footer at that size: every prefix card fits.

use super::golden_tests::{editor, plate, settle_analysis, workspace};

const SIZE: (u16, u16) = (100, 30);

fn card(name: &str, keys: &str) {
    let root = workspace();
    let mut editor = editor(&root);
    // something in two registers, for the register card
    editor.feed_text("\"ayyj\"byyk");
    editor.feed_text(keys);
    let grid = plate(
        &format!("card-{name}"),
        &mut editor,
        &mut settle_analysis(),
        SIZE,
    );
    let text = crate::grid_text(&grid, SIZE.1);
    assert!(!text.contains(" more"), "{name}: the card is cut\n{text}");
}

#[test]
fn narrow_cards_count_the_unseen_choices() {
    let root = workspace();
    for (keys, name, group) in [(" ", "space", "Find"), ("g", "g", "Go to")] {
        let mut editor = editor(&root);
        editor.feed_text(keys);
        let grid = plate(
            &format!("card-{name}"),
            &mut editor,
            &mut settle_analysis(),
            (48, 24),
        );
        let text = crate::grid_text(&grid, 24);
        assert!(text.contains(group) && text.contains(" more"), "{text}");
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
