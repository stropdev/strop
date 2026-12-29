use super::*;

#[test]
fn i_caret_tilde_s_work() {
    let mut e = Editor::new(Buffer::from_text("    let x = 1;\n"));
    e.feed_text("0^"); // ^ → first non-blank (4)
    assert_eq!(e.head(), 4);
    let mut e = Editor::new(Buffer::from_text("    let x = 1;\n"));
    e.feed_text("I"); // insert at first non-blank
    assert_eq!(e.world.mode, crate::editor::Mode::Insert);
    assert_eq!(e.head(), 4);
    e.feed(strop_core::frontend_input::Key::Esc);
    // ~ toggles case and advances
    let mut e = Editor::new(Buffer::from_text("abc\n"));
    e.feed_text("~~");
    assert_eq!(e.buf().text().to_string(), "ABc\n");
    // S = cc
    let mut e = Editor::new(Buffer::from_text("one\ntwo\n"));
    e.feed_text("SX");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.buf().text().to_string(), "X\ntwo\n");
}

#[test]
fn rejected_commands_report_and_leave_input_reusable() {
    // (`==` is an operator strop lacks: it takes its motion, then says so)
    for keys in ["==", "gZ", "dZ"] {
        let mut editor = Editor::new(Buffer::from_text("abc\n"));
        editor.feed_text(keys);
        assert!(
            !editor.world.message.is_empty(),
            "{keys} must report its rejection"
        );
        assert!(
            editor.editing.walker.is_ground(),
            "{keys} must release input ownership"
        );
        assert_eq!(editor.buf().text(), "abc\n");
        editor.feed_text("l");
        assert_eq!(editor.head(), 1, "a command after {keys} still executes");
    }
}
