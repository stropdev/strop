//! Occurrence selection tests (0049 §7, many-selections RFC §5):
//! seed-by-word, add-next with wrap-once and the newest primary,
//! select-all, `Space m x`, literal visual seeds, real selections through
//! the operator cascade, Esc clearing.

#[cfg(test)]
mod tests {
    use crate::editor::{Editor, Mode};
    use strop_core::frontend_input::Key;
    use strop_core::Buffer;

    fn text(e: &Editor) -> String {
        e.buf().text().to_string()
    }

    /// (anchor, head) of every selection, in document order.
    fn spans(e: &Editor) -> Vec<(usize, usize)> {
        let mut spans: Vec<(usize, usize)> = std::iter::once(e.sels().primary())
            .chain(e.extra_selections().iter().copied())
            .map(|s| (s.anchor, s.head))
            .collect();
        spans.sort_unstable_by_key(|&(anchor, head)| anchor.min(head));
        spans
    }

    #[test]
    fn seed_selects_the_word_under_the_caret() {
        let mut e = Editor::new(Buffer::from_text("alpha beta alpha\n"));
        e.set_head(7); // on "beta" = [6, 10)
        e.occurrence_next_pub();
        assert_eq!(e.mode, Mode::Visual);
        assert_eq!((e.anchor(), e.head()), (6, 9));
        assert_eq!(e.message, "1 occurrence of \"beta\"");
    }

    #[test]
    fn caret_on_whitespace_seeds_nothing() {
        let mut e = Editor::new(Buffer::from_text("foo  bar\n"));
        e.set_head(4); // between the words
        e.occurrence_next_pub();
        assert_eq!(e.mode, Mode::Normal);
        assert_eq!(e.message, "no word under cursor");
        assert!(e.selecting.occurrence.is_none());
        assert_eq!(e.sels().count(), 1);
    }

    #[test]
    fn add_next_walks_document_order_and_wraps_once() {
        // foo at [0,3), [8,11), [16,19)
        let mut e = Editor::new(Buffer::from_text("foo bar foo baz foo\n"));
        e.set_head(9);
        e.occurrence_next_pub();
        assert_eq!(spans(&e), vec![(8, 10)]);
        e.occurrence_next_pub(); // forward first
        assert_eq!(spans(&e), vec![(8, 10), (16, 18)]);
        assert_eq!(e.message, "2 occurrences of \"foo\"");
        e.occurrence_next_pub(); // wraps to the top, once
        assert_eq!(spans(&e), vec![(0, 2), (8, 10), (16, 18)]);
        assert_eq!(
            e.sels().primary().range(),
            (0, 2),
            "the wrapped one is newest"
        );
        assert_eq!(e.message, "3 occurrences of \"foo\"");
        e.occurrence_next_pub(); // exhausted: no duplicates cycled in
        assert_eq!(spans(&e), vec![(0, 2), (8, 10), (16, 18)]);
        assert_eq!(e.message, "no more occurrences of \"foo\"");
    }

    #[test]
    fn select_all_covers_every_match() {
        let mut e = Editor::new(Buffer::from_text("foo bar foo baz foo\n"));
        e.set_head(1);
        e.occurrence_all_pub();
        assert_eq!(e.mode, Mode::Visual);
        assert_eq!(spans(&e), vec![(0, 2), (8, 10), (16, 18)]);
        assert_eq!(e.message, "3 occurrences of \"foo\"");
        // everything is selected: the next add reports exhaustion
        e.occurrence_next_pub();
        assert_eq!(e.message, "no more occurrences of \"foo\"");
    }

    /// Many-selections RFC §5: `gb` makes the match it adds primary, and
    /// `Space m x` drops it: the match is skipped, never offered again.
    #[test]
    fn space_m_x_skips_the_newest_occurrence() {
        // foo at [0,3), [4,7), [8,11)
        let mut e = Editor::new(Buffer::from_text("foo foo foo\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        assert_eq!(e.sels().primary().range(), (4, 6), "the newest is primary");
        e.feed_text(" mx");
        assert_eq!(spans(&e), vec![(0, 2)], "the dropped match is unselected");
        assert_eq!(e.sels().primary().range(), (0, 2));
        assert_eq!(e.message, "1 occurrence of \"foo\"");
        e.occurrence_next_pub(); // continues past the dropped one
        assert_eq!(spans(&e), vec![(0, 2), (8, 10)]);
        e.occurrence_next_pub(); // the dropped one is never re-offered
        assert_eq!(e.message, "no more occurrences of \"foo\"");
        assert_eq!(spans(&e), vec![(0, 2), (8, 10)]);
    }

    #[test]
    fn a_dropped_occurrence_stays_out_of_select_all() {
        let mut e = Editor::new(Buffer::from_text("foo foo foo\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        e.feed_text(" mx");
        e.occurrence_all_pub();
        assert_eq!(spans(&e), vec![(0, 2), (8, 10)]);
        assert_eq!(e.message, "2 occurrences of \"foo\"");
    }

    #[test]
    fn dropping_walks_back_through_the_adds_then_ends_the_session() {
        let mut e = Editor::new(Buffer::from_text("foo foo foo\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        assert_eq!(spans(&e), vec![(0, 2), (4, 6), (8, 10)]);
        e.feed_text(" mx");
        assert_eq!(spans(&e), vec![(0, 2), (4, 6)]);
        assert_eq!(e.sels().primary().range(), (4, 6), "the one added before");
        assert_eq!(e.message, "2 occurrences of \"foo\"");
        e.feed_text(" mx");
        assert_eq!(spans(&e), vec![(0, 2)]);
        e.feed_text(" mx"); // dropping the seed ends the session
        assert_eq!(e.mode, Mode::Normal);
        assert_eq!(spans(&e), vec![(0, 0)]);
        assert_eq!(e.message, "occurrence selection cleared");
        assert!(e.selecting.occurrence.is_none());
        e.feed_text(" mx");
        assert_eq!(e.message, "one selection: nothing to drop");
    }

    #[test]
    fn visual_selection_seeds_literal_text_not_a_pattern() {
        // `.` in the needle must NOT match "axb"
        let mut e = Editor::new(Buffer::from_text("a.b axb a.b\n"));
        e.set_head(0);
        e.feed_text("vll"); // select "a.b"
        e.occurrence_next_pub();
        assert_eq!(e.message, "1 occurrence of \"a.b\"");
        e.occurrence_next_pub();
        // only the other literal "a.b" — "axb" at [4,7) is no match
        assert_eq!(spans(&e), vec![(0, 2), (8, 10)]);
        e.occurrence_next_pub();
        assert_eq!(e.message, "no more occurrences of \"a.b\"");
    }

    #[test]
    fn unicode_seeds_stay_on_char_boundaries() {
        // é = [0,2), second é = [7,9)
        let mut e = Editor::new(Buffer::from_text("é foo é\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        assert_eq!(spans(&e), vec![(0, 0)]); // head clamps off the continuation byte
        e.occurrence_next_pub();
        assert_eq!(spans(&e), vec![(0, 0), (7, 7)]);
        assert_eq!(e.message, "2 occurrences of \"é\"");
    }

    #[test]
    fn motions_move_heads_and_keep_anchors() {
        // foo at [0,3) and [8,11); head 10 has room to walk right
        let mut e = Editor::new(Buffer::from_text("foo bar foo x\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        assert_eq!(spans(&e), vec![(0, 2), (8, 10)]);
        e.feed_text("l"); // visual motion: heads walk, anchors sit
        assert_eq!(spans(&e), vec![(0, 3), (8, 11)]);
    }

    #[test]
    fn change_cascades_and_undoes_as_one_group() {
        let mut e = Editor::new(Buffer::from_text("foo a\nfoo b\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        assert_eq!(spans(&e), vec![(0, 2), (6, 8)]);
        e.feed_text("c");
        assert_eq!(e.mode, Mode::Insert);
        e.feed_text("bar");
        e.feed(Key::Esc);
        assert_eq!(text(&e), "bar a\nbar b\n");
        e.feed_text("u"); // ONE undo for delete + mirrored insert
        assert_eq!(text(&e), "foo a\nfoo b\n");
    }

    #[test]
    fn delete_cascades_across_occurrences() {
        let mut e = Editor::new(Buffer::from_text("foo a\nfoo b\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        e.feed_text("d");
        assert_eq!(text(&e), " a\n b\n");
        assert_eq!(e.mode, Mode::Normal);
        e.feed_text("u");
        assert_eq!(text(&e), "foo a\nfoo b\n");
    }

    #[test]
    fn yank_cascades_and_keeps_the_selections() {
        let mut e = Editor::new(Buffer::from_text("foo a\nfoo b\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        e.feed_text("y");
        assert_eq!(text(&e), "foo a\nfoo b\n");
        assert_eq!(e.register(None).text, "foo\nfoo"); // helix join rule
        assert_eq!(e.mode, Mode::Visual, "yank keeps the selections");
        assert_eq!(spans(&e), vec![(0, 2), (6, 8)]);
    }

    #[test]
    fn esc_finishes_visual_then_normal_esc_clears_the_session() {
        let mut e = Editor::new(Buffer::from_text("foo a\nfoo b\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.occurrence_next_pub();
        e.feed(Key::Esc); // finish Visual first — selections survive
        assert_eq!(e.mode, Mode::Normal);
        assert_eq!(e.sels().count(), 2);
        e.feed(Key::Esc); // Normal Esc clears extras + occurrence state
        assert_eq!(e.sels().count(), 1);
        assert_eq!(spans(&e), vec![(8, 8)]); // the caret stays on the newest
        assert_eq!(e.message, "1 cursor");
    }

    #[test]
    fn edits_make_the_session_reseed_instead_of_acting_on_ghosts() {
        let mut e = Editor::new(Buffer::from_text("foo foo\n"));
        e.set_head(0);
        e.occurrence_next_pub();
        e.feed_text("x"); // visual delete consumes the selection
        assert_eq!(text(&e), " foo\n");
        assert_eq!(e.mode, Mode::Normal);
        // the session's ranges are gone: gb seeds fresh from the caret
        // (the delete landed it on the space before the second "foo")
        e.set_head(1);
        e.occurrence_next_pub();
        assert_eq!(e.message, "1 occurrence of \"foo\"");
        assert_eq!(spans(&e), vec![(1, 3)]);
    }
}
