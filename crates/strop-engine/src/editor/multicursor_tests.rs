//! Multicursor cascade tests (0013, many-selections RFC): cursors that meet
//! merge, Space c and Space C stack cursors, `Q` plants cursors that stay,
//! edits cascade, Esc collapses, undo takes the whole cascade back as one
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
        e.feed_text(" cgg");
        assert_eq!(e.sels().heads(), vec![0]);
    }

    /// #354: `Q w w Q` leaves two cursors two words apart; Esc ends
    /// planting and then motions move both; a second Esc leaves one.
    #[test]
    fn q_plants_cursors_that_stay() {
        let mut e = Editor::new(Buffer::from_text("one two three\n"));
        e.feed_text("Q");
        assert!(e.planting());
        assert_eq!(e.message, "planting · 2 cursors");
        e.feed_text("wwQ");
        assert_eq!(e.sels().heads(), vec![8, 0]);
        e.feed(strop_core::frontend_input::Key::Esc);
        assert!(!e.planting());
        assert_eq!(e.message, "2 cursors");
        e.feed_text("w");
        let mut heads = e.sels().heads();
        heads.sort_unstable();
        assert_eq!(heads, vec![4, 12]);
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(e.sels().count(), 1);
    }

    /// #354: an edit typed while planting ends it and acts at every cursor.
    #[test]
    fn an_edit_ends_planting_and_acts_at_every_cursor() {
        let mut e = Editor::new(Buffer::from_text("one two three\n"));
        e.feed_text("QwwQx");
        assert!(!e.planting());
        assert_eq!(text(&e), "ne two hree\n");
        assert_eq!(e.sels().count(), 2);
        // Q twice on one place takes the planted cursor back
        let mut e = Editor::new(Buffer::from_text("one two\n"));
        e.feed_text("QQw<esc>");
        assert_eq!(e.sels().count(), 1);
        assert_eq!(e.head(), 4);
    }

    /// Many-selections RFC, problem table: `Space c dd` on two lines left
    /// two cursors on one byte and a `2×` that lied.
    #[test]
    fn deleting_both_lines_leaves_one_cursor() {
        let mut e = Editor::new(Buffer::from_text("aa\nbb\ncc\n"));
        e.feed_text(" cdd");
        assert_eq!(text(&e), "cc\n");
        assert_eq!(e.sels().count(), 1);
    }

    #[test]
    fn space_c_stacks_down_a_column() {
        let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
        e.feed_text(" c"); // cursor below joins
        assert_eq!(e.sels().heads(), vec![0, 4]);
        e.feed_text(" c");
        assert_eq!(
            e.extra_selections()
                .iter()
                .map(|s| s.head)
                .collect::<Vec<_>>(),
            vec![4, 8]
        ); // "three" starts at 8
        e.feed_text(" c"); // no fourth line
        assert_eq!(
            e.extra_selections()
                .iter()
                .map(|s| s.head)
                .collect::<Vec<_>>(),
            vec![4, 8]
        );
    }

    #[test]
    fn delete_cascades_and_undoes_as_one_unit() {
        let mut e = Editor::new(Buffer::from_text("foo a\nfoo b\n"));
        e.feed_text(" c"); // cursors on both "foo"s
        e.feed_text("dw");
        assert_eq!(text(&e), "a\nb\n");
        e.feed_text("u"); // ONE undo for the whole cascade
        assert_eq!(text(&e), "foo a\nfoo b\n");
    }

    #[test]
    fn change_flows_into_mirrored_insert() {
        let mut e = Editor::new(Buffer::from_text("x = 1\ny = 2\n"));
        e.feed_text(" c");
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
        e.feed_text(" c");
        e.feed_text(" c");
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
        e.feed_text("Q"); // planted on the primary at 0: one place
        e.feed_text("dw"); // one delete, not two
        assert_eq!(text(&e), "here\n");
        e.feed_text("u");
        e.feed_text("Qi"); // insert mirrors once, not twice
        e.feed_text("Z");
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(text(&e), "Zword here\n");
    }

    /// #350: `Space C` stacks upward; both take a count.
    #[test]
    fn space_capital_c_stacks_up_and_counts_add_that_many() {
        let mut e = Editor::new(Buffer::from_text("a\nb\nc\nd\n"));
        e.feed_text("G");
        e.feed_text(" C");
        let mut heads = e.sels().heads();
        heads.sort_unstable();
        assert_eq!(heads, vec![4, 6]);
        e.feed_text("<esc>gg2 c");
        let mut heads = e.sels().heads();
        heads.sort_unstable();
        assert_eq!(heads, vec![0, 2, 4]);
        e.feed_text("<esc>gg C");
        assert_eq!(e.message, "no line above");
    }

    #[test]
    fn paste_cascades_to_every_cursor() {
        let mut e = Editor::new(Buffer::from_text("aa\nbb\n"));
        e.feed_text("yiw"); // yank "aa"
        e.feed_text(" c"); // cursor joins on line 2
        e.feed_text("e"); // word end on both
        e.feed_text("p"); // paste "aa" after each cursor (vim: no space magic)
        assert_eq!(text(&e), "aaaa\nbbaa\n");
    }

    #[test]
    fn n_cascades_to_every_cursor() {
        let mut e = Editor::new(Buffer::from_text("1 foo\n2 foo\n3 foo\n"));
        e.feed_text(" c"); // extra on line 2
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
