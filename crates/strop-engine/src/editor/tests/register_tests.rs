//! Cell/shape boundaries independently probed against Neovim buffer operations.
use super::*;
use crate::editor::registers::RegisterShape;
use strop_core::id::DisplayColumn;

fn editor(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}
fn block(editor: &mut Editor, rows: &str, width: usize) {
    editor.yank_register(None, Register::blockwise(rows, DisplayColumn::new(width)));
}

#[test]
fn block_paste_before_after_and_count_preserve_rectangle_shape() {
    for (keys, expected, head) in [
        ("P", "abcbcdef\nghihijkl\n", 1),
        ("p", "abbccdef\nghhiijkl\n", 2),
        ("2p", "abbcbccdef\nghhihiijkl\n", 2),
    ] {
        let mut e = editor("abcdef\nghijkl\n");
        block(&mut e, "bc\nhi", 2);
        e.set_head(1);
        e.feed_text(keys);
        assert_eq!(e.buf().text().to_string(), expected);
        assert_eq!(e.head(), head);
        e.feed_text("u");
        assert_eq!(e.buf().text().to_string(), "abcdef\nghijkl\n");
    }
}

#[test]
fn counted_block_after_a_wide_character_extends_an_unterminated_last_row() {
    let original = "界z\nq";
    let mut e = editor(original);
    block(&mut e, "x\ny\nzz", 2);
    e.feed_text("2p");
    // Pad between copies and before following text, never at EOL. The
    // second and third block rows both insert at the original EOF.
    assert_eq!(e.buf().text(), "界x x z\nq y y\n  zzzz\n");
    assert_eq!(e.head(), "界".len());
    e.feed_text("u");
    assert_eq!(e.buf().text(), original);
}

#[test]
fn configured_tabs_and_empty_rows_keep_block_paste_columns() {
    let mut e = editor("\tabcdef\n\tghijkl\n");
    e.world.config.tab_size = 4;
    block(&mut e, "bc\nhi", 2);
    e.set_head(1);
    e.feed_text("p");
    assert_eq!(e.buf().text().to_string(), "\tabcbcdef\n\tghihijkl\n");
    assert_eq!(e.head(), 2);
    let mut e = editor("abcde\n\nxyz\n");
    block(&mut e, "ab\nxy", 2);
    e.set_head(6);
    e.feed_text("p");
    assert_eq!(e.buf().text().to_string(), "abcde\nab\nxyxyz\n");
}

#[test]
fn block_eol_register_width_counts_cells_and_keeps_ragged_bytes() {
    let mut e = editor("aZq\n\t界xy\nab\n");
    e.feed_text("3|<c-v>$2jy");
    assert_eq!(e.register(None).text, "q\n  界xy\n");
    assert_eq!(
        e.register(None).shape,
        RegisterShape::Blockwise {
            width: DisplayColumn::new(6)
        },
    );
}

#[test]
fn tab_intersection_preserves_unselected_cells_and_full_tabs() {
    let mut e = editor("aXbc\n\tz\n");
    e.world.config.tab_size = 4;
    e.feed_text("l<c-v>jld");
    assert_eq!(e.register(None).text, "Xbc\n   z");
    assert_eq!(e.buf().text().to_string(), "a\n \n");
    e.feed_text("u");
    assert_eq!(e.buf().text().to_string(), "aXbc\n\tz\n");
    let mut e = editor("\tz\n\tw\n");
    e.feed_text("<c-v>jy");
    assert_eq!(e.register(None).text, "\t\n\t");
    assert_eq!(
        e.register(None).shape,
        RegisterShape::Blockwise {
            width: DisplayColumn::new(4)
        }
    );
}

#[test]
fn block_paste_creates_crlf_rows_without_mixing_endings() {
    let mut e = editor("ab\r\ncd\r\n");
    block(&mut e, "x\ny", 1);
    e.set_head(4);
    e.feed_text("p");
    assert_eq!(e.buf().text().to_string(), "ab\r\ncxd\r\n y\r\n");
    e.feed_text("u");
    assert_eq!(e.buf().text().to_string(), "ab\r\ncd\r\n");
}

#[test]
fn multibyte_characterwise_paste_lands_on_a_character_boundary() {
    let mut e = editor("a÷b\n");
    e.yank_register(None, Register::characterwise("÷"));
    e.set_head(1);
    e.feed_text("p");
    assert_eq!(e.buf().text().to_string(), "a÷÷b\n");
    assert_eq!(e.head(), 3);
}

#[test]
fn a_plain_yank_reaches_the_system_clipboard_and_a_delete_does_not() {
    // 0092 §1.4: yank, then the terminal's paste carries it
    let mut e = editor("one two\nthree\n");
    e.feed_text("yiw");
    assert_eq!(e.clipboard.write.take().as_deref(), Some("one"));
    assert_eq!(e.register(Some('+')).text, "one");
    e.feed_text("jdd");
    assert_eq!(
        e.clipboard.write, None,
        "a delete never overwrites the clipboard"
    );
    e.feed_text("x");
    assert_eq!(e.clipboard.write, None);
    e.feed_text("\"ayiw");
    assert_eq!(
        e.clipboard.write, None,
        "a named yank stays in its register"
    );
    assert_eq!(e.register(Some('+')).text, "one");
    e.feed_text("Vy");
    assert_eq!(e.clipboard.write.take().as_deref(), Some("ne two\n"));
    // too large to push through the terminal: kept, and said
    let mut e = editor(&"x".repeat((1 << 20) + 1));
    e.feed_text("yy");
    assert_eq!(e.clipboard.write, None);
    assert!(e.world.message.contains("too large"), "{}", e.world.message);
    // (a linewise register ends in a break, as in Vim)
    assert_eq!(e.register(None).text.len(), (1 << 20) + 2);
}
