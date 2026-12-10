//! Multicursor cascade tests (0013, many-selections RFC): cursors that meet
//! merge, edits cascade, Esc collapses, undo takes the whole cascade back as one
//! unit. Motions move every cursor (nvim 0.13 semantics).

#[cfg(test)]
mod tests {
    use crate::editor::Editor;
    use strop_core::Buffer;

    fn text(e: &Editor) -> String {
        e.buf().text().to_string()
    }

    /// Many-selections RFC §2: cursors that meet merge, so the count
    /// stays true.
    #[test]
    fn cursors_that_meet_become_one() {
        let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
        // two cursors driven onto one byte merge
        e.fixture_add_cursor_below();
        e.feed_text("gg");
        assert_eq!(e.sels().heads(), vec![0]);
    }

    /// Many-selections RFC, problem table: `dd` on two stacked cursors left
    /// two cursors on one byte and a `2×` that lied.
    #[test]
    fn deleting_both_lines_leaves_one_cursor() {
        let mut e = Editor::new(Buffer::from_text("aa\nbb\ncc\n"));
        e.fixture_add_cursor_below();
        e.feed_text("dd");
        assert_eq!(text(&e), "cc\n");
        assert_eq!(e.sels().count(), 1);
    }

    #[test]
    fn delete_cascades_and_undoes_as_one_unit() {
        let mut e = Editor::new(Buffer::from_text("foo a\nfoo b\n"));
        e.fixture_add_cursor_below(); // cursors on both "foo"s
        e.feed_text("dw");
        assert_eq!(text(&e), "a\nb\n");
        e.feed_text("u"); // ONE undo for the whole cascade
        assert_eq!(text(&e), "foo a\nfoo b\n");
    }

    #[test]
    fn change_flows_into_mirrored_insert() {
        let mut e = Editor::new(Buffer::from_text("x = 1\ny = 2\n"));
        e.fixture_add_cursor_below();
        e.feed_text("cw"); // change both first words
        e.feed_text("val");
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(text(&e), "val = 1\nval = 2\n");
        e.feed_text("u"); // change + insert = one unit
        assert_eq!(text(&e), "x = 1\ny = 2\n");
    }

    #[test]
    fn esc_collapses_to_primary() {
        let mut e = Editor::new(Buffer::from_text("a\nb\nc\n"));
        e.fixture_add_cursor_below();
        e.fixture_add_cursor_below();
        assert_eq!((e.sels().count() - 1), 2);
        e.feed(strop_core::frontend_input::Key::Esc);
        assert!(e
            .extra_selections()
            .iter()
            .map(|s| s.head)
            .collect::<Vec<_>>()
            .is_empty());
    }

    #[test]
    fn stacked_cursors_edit_once() {
        let mut e = Editor::new(Buffer::from_text("word here\n"));
        // a second cursor on the primary's own byte merges into it
        e.fixture_sels_mut().plant_extra(0);
        assert_eq!(e.sels().count(), 1);
        e.feed_text("dw"); // one delete, not two
        assert_eq!(text(&e), "here\n");
        e.feed_text("u");
        e.fixture_sels_mut().plant_extra(0);
        e.feed_text("i"); // insert mirrors once, not twice
        e.feed_text("Z");
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(text(&e), "Zword here\n");
    }

    #[test]
    fn paste_cascades_to_every_cursor() {
        let mut e = Editor::new(Buffer::from_text("aa\nbb\n"));
        e.feed_text("yiw"); // yank "aa"
        e.fixture_add_cursor_below(); // cursor joins on line 2
        e.feed_text("e"); // word end on both
        e.feed_text("p"); // paste "aa" after each cursor (vim: no space magic)
        assert_eq!(text(&e), "aaaa\nbbaa\n");
    }

    #[test]
    fn n_cascades_to_every_cursor() {
        let mut e = Editor::new(Buffer::from_text("1 foo\n2 foo\n3 foo\n"));
        e.fixture_add_cursor_below(); // extra on line 2
        e.feed_text("/foo\r");
        assert_eq!(e.head(), 2);
        assert_eq!(
            e.extra_selections()
                .iter()
                .map(|s| s.head)
                .collect::<Vec<_>>(),
            vec![8]
        ); // foo on line 2 starts at 8
    }
}
