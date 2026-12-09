//! Lifted from editor/input/tests.rs.

#[test]
fn counts_on_both_sides_of_register_selector_multiply() {
    let original = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
    let mut editor = strop_engine::editor::Editor::new(strop_core::Buffer::from_text(original));

    editor.feed_text("2\"a3yy");

    assert_eq!(
        editor.register(Some('a')).text,
        "one\ntwo\nthree\nfour\nfive\nsix\n"
    );
    assert_eq!(editor.register(None), editor.register(Some('a')));
    assert_eq!(editor.observation().text, original);
    assert_eq!(editor.head(), 0);
}

/// #362: an arrow after an operator is its motion, as in Vim.
#[test]
fn arrows_home_and_end_after_an_operator_are_motions() {
    let text = "one two\nthree\nfour\n";
    for (keys, left) in [
        ("d<down>", "four\n"),
        ("jd<up>", "four\n"),
        ("wd<left>", "onetwo\nthree\nfour\n"),
        ("d<right>", "ne two\nthree\nfour\n"),
        ("wd<home>", "two\nthree\nfour\n"),
        ("wd<end>", "one \nthree\nfour\n"),
        ("d2<down>", ""),
        ("dv<down>", "three\nfour\n"),
    ] {
        let mut editor = strop_engine::editor::Editor::new(strop_core::Buffer::from_text(text));
        editor.feed_text(keys);
        assert_eq!(editor.observation().text, left, "{keys}");
    }
    // after a find the next key is its target: an arrow is no target
    let mut editor = strop_engine::editor::Editor::new(strop_core::Buffer::from_text(text));
    editor.feed_text("df<down>");
    assert_eq!(editor.observation().text, text);
}

/// #362: PageDown and PageUp are Ctrl-F and Ctrl-B.
#[test]
fn page_down_and_page_up_scroll_a_page() {
    let text: String = (0..100).map(|n| format!("{n}\n")).collect();
    let mut keys = strop_engine::editor::Editor::new(strop_core::Buffer::from_text(&text));
    let mut pages = strop_engine::editor::Editor::new(strop_core::Buffer::from_text(&text));
    for editor in [&mut keys, &mut pages] {
        editor.scroll_to_cursor(10);
    }
    keys.feed_text("<c-f><c-f><c-b>");
    pages.feed_text("<pagedown><pagedown><pageup>");
    assert_ne!(pages.head(), 0);
    assert_eq!(pages.head(), keys.head());
}
