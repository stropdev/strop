use super::*;
use crate::golden_tests::{frame, settle_analysis};
use crate::Editor;
use strop_core::{theme::ThemeId, Buffer};

#[test]
fn golden_hover_moves_above_and_keeps_the_line_it_explains() {
    let source = "use ledger::Entry;\n\nfn record() {\n    ledger.push(value);\n}\n\n\n\n\n\n\n\n    ledger.push(value);\n\n";
    let mut editor = Editor::new(Buffer::from_text(source));
    editor.fixture_path(Some("ledger.rs".into()));
    editor.set_theme(ThemeId::Copper);
    for (line, place, columns, height) in [(4, "below", 80, 22), (13, "above", 48, 16)] {
        editor.feed_text(&format!("{line}G^fp"));
        editor.fixture_set_hover_card(Some("```rust\npub fn push(&mut self, value: T)\n```\n\n# Examples\n\n- Use `push` to append an entry.\n\n```rust\nledger.push(value);\n```\n\nConversions preserve the original entry and its timestamp.".into())).unwrap();
        let grid = frame(&mut editor, &mut settle_analysis(), (columns, height));
        let text = crate::grid_text(&grid, height);
        let lines: Vec<_> = text.lines().collect();
        let head = lines
            .iter()
            .position(|s| s.contains("pub fn push"))
            .expect(&text);
        let row = usize::from(line - 1u16);
        assert!(lines[row].contains("ledger.push(value);"), "{text}");
        if place == "below" {
            assert!(lines[row + 1].contains("── hover ──"), "{text}");
            assert_eq!(head, row + 2, "{text}");
            assert!(text.contains("• Use push"));
            assert!(text.contains("any key"));
        } else {
            assert!(head < row && lines[row - 1].contains("more row"), "{text}");
        }
        assert!(
            !text.contains('`') && !text.contains("# Examples"),
            "{text}"
        );
        crate::golden::assert_golden(&format!("hover-{place}-copper-{columns}x{height}"), &grid);
        editor.feed_text("x");
    }
}

#[test]
fn clipping_counts_wrapped_display_rows_and_preserves_utf8_boundaries() {
    let card = UnderCard {
        content: strop_engine::view::DocumentationView {
            text: "¢\n\n界界界界\nabcdef\nend".into(),
            spans: vec![],
            truncated: false,
        },
        signature_end: Some(3),
    };
    let rows = Rows::layout(&card, 4, 3);
    assert_eq!(rows.rule, Some(1));
    assert_eq!(&card.content.text[rows.visible[0].clone()], "¢");
    assert_eq!(&card.content.text[rows.visible[1].clone()], "界界");
    assert_eq!(rows.hidden, 4);
}
