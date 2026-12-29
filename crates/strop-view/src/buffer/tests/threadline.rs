//! Threadline links the current number and modeline without moving any text.
use super::*;
use crate::style::Tokens;
use ratatui::{buffer::Buffer as Grid, style::Modifier};
use strop_core::theme::ThemeId;

fn draw(editor: &mut Editor, columns: u16, rows: u16) -> Grid {
    let mut terminal = viewport_terminal(columns, rows);
    terminal.draw(|f| crate::paint_editor(editor, f)).unwrap();
    editor.wait_analysis();
    terminal.draw(|f| crate::paint_editor(editor, f)).unwrap();
    terminal.backend().buffer().clone()
}

#[test]
fn the_number_and_position_match_and_only_the_inner_block_is_bracketed() {
    let mut e = crate::test_editor(Buffer::from_text(&format!(
        "{}impl Ledger {{\n    // Add an entry.\n    fn record() {{\n        if ok {{\n            push();\n        }}\n    }}\n}}\n",
        "\n".repeat(11)
    )));
    e.set_head(e.buf().line_start(15) + 12);
    for id in ThemeId::ALL {
        e.set_theme(id);
        let grid = draw(&mut e, 100, 30);
        let t = Tokens::new(id);
        assert_eq!(row_symbols(&grid, 0, 15, 6).concat(), "  16  ");
        assert_eq!(row_symbols(&grid, 93, 29, 7).concat(), " 16:13 ");
        for cell in (94..99).map(|x| &grid[(x, 29)]) {
            assert_eq!(
                (cell.fg, cell.bg),
                (crate::style::color(t.id.palette().accent), t.surface),
                "{id:?}"
            );
            assert!(cell.modifier.contains(Modifier::BOLD));
        }
        for cell in (1..5).map(|x| &grid[(x, 15)]) {
            assert_eq!(
                (cell.fg, cell.bg),
                (t.on_accent, crate::style::color(t.id.palette().accent)),
                "{id:?}"
            );
            assert!(cell.modifier.contains(Modifier::BOLD));
        }
        assert_eq!(grid[(3, 14)].fg, t.muted);
        assert_eq!(grid[(92, 29)].bg, t.surface);
        assert_eq!(
            row_symbols(&grid, 6, 15, 19).concat(),
            "│   │ │     push();"
        );
        for (row, symbol) in [(14, "╭"), (15, "│"), (16, "╰")] {
            assert_eq!(grid[(12, row)].symbol(), symbol);
            assert_eq!(
                grid[(12, row)].fg,
                crate::style::color(t.id.palette().accent)
            );
            assert_eq!(grid[(10, row)].fg, t.guide);
        }
        assert_eq!(grid[(12, 15)].bg, t.cursorline);
        assert_eq!(grid[(12, 13)].symbol(), " ");
        assert_eq!(grid[(12, 17)].symbol(), " ");
    }
}

#[test]
fn tabs_and_siblings_follow_the_visible_guide_not_a_fixed_depth() {
    let mut e = crate::test_editor(Buffer::from_text(
        "root\n\tone\n\t\tfirst\n\ttwo\n\t\tsecond\nend\n",
    ));
    e.set_head(e.buf().line_start(2) + 2);
    let grid = draw(&mut e, 50, 8);
    assert_eq!(row_symbols(&grid, 6, 1, 7).concat(), "│ ╭ one");
    assert_eq!(row_symbols(&grid, 6, 2, 13).concat(), "│ ╰     first");
    assert_eq!(row_symbols(&grid, 6, 3, 7).concat(), "│   two");
    assert_eq!(row_symbols(&grid, 6, 4, 14).concat(), "│   │   second");

    e.set_head(e.buf().line_start(4) + 2);
    let moved = draw(&mut e, 50, 8);
    assert_eq!(moved[(10, 2)].fg, crate::tokens().guide);
    assert_eq!(moved[(8, 3)].symbol(), "╭");
    assert_eq!(moved[(8, 4)].symbol(), "╰");
}

#[test]
fn sideways_clipping_keeps_the_remaining_guide_and_the_narrow_position() {
    let mut e = crate::test_editor(Buffer::from_text("root\n    if ok {\n        x\n    }\n"));
    e.set_head(e.buf().line_start(2) + 8);
    let grid = draw(&mut e, 12, 6);
    assert_eq!(e.view().hscroll.get(), 4);
    assert_eq!(row_symbols(&grid, 0, 2, 11).concat(), "   3  │   x");
    assert_eq!(grid[(6, 2)].fg, crate::tokens().guide);
    assert_eq!(row_symbols(&grid, 9, 5, 3).concat(), "3:9");
    assert_eq!(grid[(10, 5)].bg, crate::tokens().surface);
    assert_eq!(
        grid[(10, 5)].fg,
        crate::style::color(crate::tokens().id.palette().accent)
    );
}

#[test]
fn only_the_driven_split_links_to_the_position() {
    let mut e = crate::test_editor(Buffer::from_text("root\n  if ok {\n    x\n  }\n"));
    e.set_head(e.buf().line_start(2) + 4);
    e.split(true, None);
    let grid = draw(&mut e, 81, 8);
    let t = crate::tokens();
    assert_eq!(grid[(3, 3)].fg, crate::style::color(t.id.palette().accent));
    assert_eq!(grid[(3, 3)].bg, t.base);
    assert_eq!(grid[(8, 3)].fg, t.guide);
    assert_eq!(grid[(44, 3)].bg, crate::style::color(t.id.palette().accent));
    assert_eq!(row_symbols(&grid, 47, 3, 5).concat(), "││  x");
    assert_eq!(grid[(48, 3)].fg, crate::style::color(t.id.palette().accent));
}

#[test]
fn a_clipped_block_does_not_grow_corners_at_the_screen_edges() {
    let mut e = crate::test_editor(Buffer::from_text(&format!(
        "root\n    if ok {{\n{}    }}\n",
        "        x\n".repeat(20)
    )));
    e.set_head(e.buf().line_start(10) + 8);
    let grid = draw(&mut e, 30, 5);
    assert!(e.view_top() > 2);
    for y in 0..4 {
        assert_eq!(grid[(8, y)].symbol(), "│");
        assert_eq!(
            grid[(8, y)].fg,
            crate::style::color(crate::tokens().id.palette().accent)
        );
        assert_eq!(grid[(14, y)].symbol(), "x");
    }
}

#[test]
fn numbered_output_has_a_plain_number_and_accent_position() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text(":explain\r");
    let grid = draw(&mut e, 80, 12);
    let t = crate::tokens();
    assert_eq!(grid[(3, 0)].symbol(), "1");
    assert_eq!(grid[(3, 0)].fg, crate::style::color(t.id.palette().accent));
    assert_eq!(grid[(3, 0)].bg, t.cursorline);
    assert_eq!(row_symbols(&grid, 75, 11, 3).concat(), "1:1");
    assert_eq!(grid[(76, 11)].bg, t.surface);
    assert_eq!(
        grid[(76, 11)].fg,
        crate::style::color(t.id.palette().accent)
    );
}
