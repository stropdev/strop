//! The echo row's contract (0088 §2, 0087 U1): precedence, glyphs,
//! hints and clipping, on the real painted frame.
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::Buffer;

use crate::editor::Editor;
use crate::tokens;

fn grid(editor: &mut Editor, columns: u16, height: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(columns, height)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn row(grid: &ratatui::buffer::Buffer, y: u16) -> String {
    crate::row_symbols(grid, y).collect()
}

#[test]
fn golden_retained_action_beside_the_message() {
    let mut editor = crate::test_editor(Buffer::from_text("scratch\n"));
    editor.fixture_feedback_info("Remote connection restored");
    for columns in [36, 80] {
        crate::golden_tests::plate(
            "echo-action",
            &mut editor,
            &mut crate::golden_tests::settle_analysis(),
            (columns, 6),
        );
    }
}

/// U1: the response to the last key is never hidden by retained info
/// feedback — the echo row shows the fresh message first.
#[test]
fn a_fresh_message_outranks_retained_info_feedback() {
    let mut editor = crate::test_editor(Buffer::from_text("alpha\n"));
    editor.fixture_feedback_info("Remote connection restored");
    let frame = grid(&mut editor, 80, 6);
    let echo = row(&frame, 4);
    assert!(echo.contains("● Remote connection restored"), "{echo:?}");
    assert!(echo.ends_with(" space a actions "), "{echo:?}");
    editor.set_message("unsaved changes — :e! to force");
    let frame = grid(&mut editor, 80, 6);
    let echo = row(&frame, 4);
    assert!(
        echo.contains("› unsaved changes — :e! to force"),
        "{echo:?}"
    );
    assert!(!echo.contains("Remote connection"), "{echo:?}");
    assert!(
        !row(&frame, 5).contains("unsaved"),
        "messages never enter the statusline: {:?}",
        row(&frame, 5)
    );
}

/// Failure feedback wears the error glyph and its hint on the surface
/// plane; with nothing live the row is not painted at all.
#[test]
fn failures_wear_the_error_glyph_and_an_empty_row_is_not_painted() {
    let mut editor = crate::test_editor(Buffer::from_text("unsaved\n"));
    let frame = grid(&mut editor, 80, 6);
    assert_eq!(
        row(&frame, 4).trim(),
        "~",
        "no echo row without a message: {:?}",
        row(&frame, 4)
    );
    editor.feed_text(":w\r");
    editor.set_message("");
    let frame = grid(&mut editor, 80, 6);
    let echo = row(&frame, 4);
    assert!(echo.contains("✗ local save failed"), "{echo:?}");
    assert!(echo.ends_with(" space a actions "), "{echo:?}");
    let glyph = (0..80).find(|&x| frame[(x, 4)].symbol() == "✗").unwrap();
    assert_eq!(frame[(glyph, 4)].fg, tokens().diag.error);
    assert_eq!(frame[(glyph, 4)].bg, tokens().surface);
}

/// B5: a long message wraps to at most three rows above the statusline,
/// continuation rows aligned under the text, and clips whole graphemes
/// only on the last row, at every width.
#[test]
fn long_messages_wrap_to_three_rows_then_clip() {
    let mut editor = crate::test_editor(Buffer::from_text("alpha\n"));
    editor.set_message("界".repeat(60));
    for columns in [40u16, 24, 9] {
        let frame = grid(&mut editor, columns, 8);
        assert!(
            row(&frame, 4).starts_with(" › 界"),
            "{columns}: {:?}",
            row(&frame, 4)
        );
        assert!(
            row(&frame, 5).starts_with("   界"),
            "{columns}: {:?}",
            row(&frame, 5)
        );
        assert!(row(&frame, 6).ends_with('…') || row(&frame, 6).trim_end().ends_with('…'));
        assert!(
            row(&frame, 3).trim() == "~",
            "three rows only: {:?}",
            row(&frame, 3)
        );
    }
    editor.set_message("short");
    let frame = grid(&mut editor, 40, 8);
    assert!(
        row(&frame, 6).starts_with(" › short"),
        "{:?}",
        row(&frame, 6)
    );
    assert_eq!(row(&frame, 5).trim(), "~", "one row for a short message");
}

/// The rows step up above the cursor line instead of covering it.
#[test]
fn wrapped_rows_never_cover_the_cursor_line() {
    let text: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut editor = crate::test_editor(Buffer::from_text(&text));
    editor.feed_text("G");
    editor.set_message(format!("{} end", "word ".repeat(12)));
    // 10 rows: panes 0..=8, statusline 9; the cursor (last line) sits on
    // row 8 where the echo would end.
    let frame = grid(&mut editor, 30, 10);
    let caret_row = (0..10)
        .find(|&y| row(&frame, y).contains("line 9"))
        .expect("cursor line visible");
    let echo_rows: Vec<u16> = (0..10)
        .filter(|&y| row(&frame, y).contains("word"))
        .collect();
    assert!(!echo_rows.is_empty());
    assert!(
        echo_rows.iter().all(|&y| y < caret_row),
        "echo {echo_rows:?} above the cursor row {caret_row}"
    );
}

/// The picker owns the frame: no echo row paints beneath its card.
#[test]
fn the_echo_row_yields_to_an_open_picker() {
    let mut editor = crate::test_editor(Buffer::from_text("alpha\n"));
    editor.set_message("a message that must not leak under the card");
    editor.open_picker(strop_picker::Listing::Buffers);
    editor.wait_picker();
    let frame = grid(&mut editor, 100, 30);
    let text: String = (0..30).map(|y| row(&frame, y)).collect();
    assert!(!text.contains("must not leak"), "{text}");
}

/// The row paints from an `EchoView` alone, and steps up above a caret
/// that would fall under it: no `Editor` is built.
#[test]
fn the_row_paints_from_a_value_without_an_editor() {
    use strop_engine::view::{EchoKind, EchoView};
    let view = EchoView {
        kind: EchoKind::Warning,
        text: "disk is nearly full",
        second: None,
        hints: &[strop_engine::view::KeyHint {
            keys: "space a",
            label: "actions".into(),
            short: None,
            rank: 0,
        }],
        right: None,
    };
    let paint = |caret| {
        let mut terminal = Terminal::new(TestBackend::new(60, 6)).unwrap();
        terminal
            .draw(|frame| {
                super::echo::render(Some(&view), caret, &tokens(), frame, frame.area());
            })
            .unwrap();
        terminal.backend().buffer().clone()
    };
    let at_bottom = paint(None);
    let echo = row(&at_bottom, 4);
    assert!(echo.contains("▲ disk is nearly full"), "{echo:?}");
    assert!(echo.ends_with("space a actions "), "{echo:?}");
    let stepped = paint(Some((2, 4)));
    assert!(!row(&stepped, 4).contains("disk"), "{:?}", row(&stepped, 4));
    assert!(row(&stepped, 3).contains("disk"), "{:?}", row(&stepped, 3));
}

#[test]
fn a_notice_keeps_every_word_and_clears_the_old_row_ink() {
    use ratatui::style::Modifier;
    use strop_engine::view::{EchoKind, EchoView, KeyHint};
    let notice = EchoView {
        kind: EchoKind::Message,
        text: "hit 3 of 30",
        hints: &[KeyHint {
            keys: "]q",
            label: "next".into(),
            short: None,
            rank: 0,
        }],
        right: Some("界"),
        second: None,
    };
    for columns in [14, 24, 48, 100] {
        let mut terminal = Terminal::new(TestBackend::new(columns, 5)).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                for x in 0..columns {
                    let cell = &mut frame.buffer_mut()[(x, 3)];
                    cell.set_symbol("X");
                    cell.modifier = Modifier::ITALIC | Modifier::UNDERLINED;
                }
                super::echo::render(Some(&notice), None, &tokens(), frame, area);
            })
            .unwrap();
        let grid = terminal.backend().buffer();
        let echo = row(grid, 3);
        assert!(echo.starts_with(" › hit 3 of 30"), "{echo}");
        assert_eq!(echo.contains("]q next"), columns >= 24, "{echo}");
        if columns >= 48 {
            assert!(echo.trim_end().ends_with("]q next  界"), "{echo}");
        }
        for x in 0..columns {
            let cell = &grid[(x, 3)];
            assert!(!cell
                .modifier
                .intersects(Modifier::ITALIC | Modifier::UNDERLINED));
            assert_ne!(cell.symbol(), "X");
        }
    }
}

#[test]
fn a_warning_can_own_its_second_line_without_a_feedback_hint() {
    use strop_engine::view::{EchoKind, EchoView};
    let view = EchoView {
        kind: EchoKind::Warning,
        text: "c.txt still has a conflict at line 1, so it is not staged",
        second: Some("s again stages it as it is"),
        hints: &[],
        right: None,
    };
    let mut terminal = Terminal::new(TestBackend::new(100, 6)).unwrap();
    terminal
        .draw(|frame| {
            super::echo::render(Some(&view), None, &tokens(), frame, frame.area());
        })
        .unwrap();
    let grid = terminal.backend().buffer();
    assert_eq!(row(grid, 3).trim(), format!("▲ {}", view.text));
    assert_eq!(row(grid, 4).trim(), "› s again stages it as it is");
    assert_eq!(grid[(1, 3)].fg, tokens().diag.warning);
    assert_eq!(grid[(1, 4)].fg, tokens().muted);
    for y in [3, 4] {
        assert_eq!(grid[(3, y)].fg, tokens().text);
    }
    assert_eq!(super::echo::rows(Some(&view), &tokens(), 34), 3);
}

#[test]
fn a_question_paints_a_muted_glyph_primary_text_and_right_progress() {
    use ratatui::style::Modifier;
    use strop_engine::view::{EchoKind, EchoView};
    let view = EchoView {
        kind: EchoKind::Question,
        text: "replace entries with rows?",
        second: None,
        hints: &[],
        right: Some("3 of 7"),
    };
    let mut terminal = Terminal::new(TestBackend::new(100, 6)).unwrap();
    terminal
        .draw(|frame| {
            super::echo::render(Some(&view), None, &tokens(), frame, frame.area());
        })
        .unwrap();
    let grid = terminal.backend().buffer();
    let line = row(grid, 4);
    assert!(
        line.starts_with(" › replace entries with rows?"),
        "{line:?}"
    );
    assert!(line.ends_with("3 of 7 "), "{line:?}");
    assert_eq!(grid[(1, 4)].fg, tokens().muted);
    assert!(!grid[(1, 4)].modifier.contains(Modifier::BOLD));
    assert_eq!(grid[(3, 4)].fg, tokens().text);
    assert!(!grid[(3, 4)].modifier.contains(Modifier::BOLD));
}
