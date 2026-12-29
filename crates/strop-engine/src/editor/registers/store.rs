//! Unit tests for `crate::world::registers::RegisterStore`.

use crate::world::registers::{Origin, Register, RegisterError, RegisterShape, RegisterStore};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appending_to_a_block_keeps_a_block_as_wide_as_its_widest_part() {
        let cols = strop_core::id::DisplayColumn::new;
        let mut block = Register::blockwise("ab\ncd".to_owned(), cols(2));
        block.append(&Register::blockwise("efgh\nijkl".to_owned(), cols(4)));
        assert_eq!(block.text, "ab\ncd\nefgh\nijkl");
        assert_eq!(block.shape, RegisterShape::Blockwise { width: cols(4) });

        let mut block = Register::blockwise("ab\ncd".to_owned(), cols(2));
        block.append(&Register::characterwise("xyz".to_owned()));
        assert_eq!(block.text, "ab\ncd\nxyz");
        assert_eq!(block.shape, RegisterShape::Blockwise { width: cols(3) });
    }

    fn text(store: &RegisterStore, name: char) -> String {
        store.get(Some(name)).unwrap().text.clone()
    }

    const DELETE: Origin = Origin::Delete { reg_one: false };

    #[test]
    fn unnamed_yank_fills_zero_and_named_yank_leaves_it() {
        let mut store = RegisterStore::default();
        store
            .write(None, Register::characterwise("one"), Origin::Yank)
            .unwrap();
        store
            .write(Some('a'), Register::characterwise("two"), Origin::Yank)
            .unwrap();
        assert_eq!(text(&store, '0'), "one");
        assert_eq!(text(&store, 'a'), "two");
        assert_eq!(text(&store, '"'), "two", "unnamed follows the last write");
        assert_eq!(store.get(None).unwrap().text, "two");
    }

    #[test]
    fn line_deletes_shift_the_numbered_history_and_nine_falls_off() {
        let mut store = RegisterStore::default();
        for line in 1..=10 {
            store
                .write(None, Register::linewise(format!("{line}\n")), DELETE)
                .unwrap();
        }
        assert_eq!(text(&store, '1'), "10\n");
        assert_eq!(text(&store, '9'), "2\n");
        assert_eq!(text(&store, '-'), "", "a line delete is not a small one");
        assert_eq!(text(&store, '0'), "", "a delete never touches the yank");
    }

    #[test]
    fn small_delete_goes_to_minus_unless_a_register_is_named() {
        let mut store = RegisterStore::default();
        store
            .write(None, Register::characterwise("w"), DELETE)
            .unwrap();
        assert_eq!(text(&store, '-'), "w");
        assert_eq!(text(&store, '1'), "");
        store
            .write(Some('a'), Register::characterwise("x"), DELETE)
            .unwrap();
        assert_eq!(text(&store, '-'), "w", "a named small delete skips \"-");
        assert_eq!(text(&store, '1'), "");
        assert_eq!(text(&store, '"'), "x");
    }

    #[test]
    fn named_line_delete_still_fills_one_and_reg_one_motions_fill_both() {
        let mut store = RegisterStore::default();
        store
            .write(Some('a'), Register::linewise("l\n"), DELETE)
            .unwrap();
        assert_eq!(text(&store, 'a'), "l\n");
        assert_eq!(text(&store, '1'), "l\n");
        store
            .write(
                None,
                Register::characterwise("para"),
                Origin::Delete { reg_one: true },
            )
            .unwrap();
        assert_eq!(text(&store, '1'), "para");
        assert_eq!(text(&store, '2'), "l\n");
        assert_eq!(text(&store, '-'), "para");
    }

    #[test]
    fn uppercase_appends_and_linewise_wins() {
        let mut store = RegisterStore::default();
        store
            .write(Some('a'), Register::characterwise("one"), Origin::Yank)
            .unwrap();
        store
            .write(Some('A'), Register::characterwise(" two"), Origin::Yank)
            .unwrap();
        assert_eq!(text(&store, 'a'), "one two");
        assert_eq!(text(&store, '"'), "one two");
        store
            .write(Some('A'), Register::linewise("three\n"), Origin::Yank)
            .unwrap();
        let appended = store.get(Some('a')).unwrap();
        assert_eq!(appended.text, "one two\nthree\n");
        assert_eq!(appended.shape, RegisterShape::Linewise);
        store
            .write(Some('B'), Register::characterwise("fresh"), Origin::Yank)
            .unwrap();
        assert_eq!(text(&store, 'b'), "fresh", "appending to nothing sets");
    }

    #[test]
    fn black_hole_read_only_and_invalid_names() {
        let mut store = RegisterStore::default();
        store
            .write(None, Register::characterwise("keep"), Origin::Yank)
            .unwrap();
        assert_eq!(
            store.write(Some('_'), Register::linewise("gone\n"), DELETE),
            Ok(None)
        );
        assert_eq!(text(&store, '"'), "keep");
        assert_eq!(text(&store, '1'), "");
        assert_eq!(text(&store, '_'), "");
        for name in ['.', ':', '/', '%', '#'] {
            assert_eq!(
                store.write(Some(name), Register::characterwise("x"), Origin::Yank),
                Err(RegisterError::ReadOnly(name))
            );
        }
        assert_eq!(
            store.write(Some('!'), Register::characterwise("x"), Origin::Yank),
            Err(RegisterError::Invalid('!'))
        );
        assert_eq!(text(&store, '"'), "keep");
    }

    #[test]
    fn a_plain_yank_is_published_and_deletes_and_named_yanks_are_not() {
        let mut store = RegisterStore::default();
        assert_eq!(
            store.write(None, Register::characterwise("word"), Origin::Yank),
            Ok(Some("word".into()))
        );
        assert_eq!(text(&store, '+'), "word");
        assert_eq!(
            store.write(Some('0'), Register::characterwise("zero"), Origin::Yank),
            Ok(Some("zero".into()))
        );
        assert_eq!(
            store.write(Some('a'), Register::characterwise("named"), Origin::Yank),
            Ok(None)
        );
        assert_eq!(
            store.write(None, Register::linewise("line\n"), DELETE),
            Ok(None)
        );
        assert_eq!(
            store.write(None, Register::characterwise("x"), DELETE),
            Ok(None)
        );
        assert_eq!(
            text(&store, '+'),
            "zero",
            "the clipboard keeps the last yank"
        );
    }

    #[test]
    fn plus_and_star_are_one_clipboard_cell_and_publish() {
        let mut store = RegisterStore::default();
        assert_eq!(
            store.write(Some('+'), Register::characterwise("clip"), Origin::Yank),
            Ok(Some("clip".into()))
        );
        assert_eq!(text(&store, '*'), "clip");
        assert_eq!(text(&store, '"'), "clip");
        assert_eq!(text(&store, '0'), "");
    }
}
