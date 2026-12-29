//! Soft line-wrap rendering and coordinate projection tests (`#1183`, `WRAP-1`).

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::layout::{byte_to_visual, visual_to_byte, wrap_line, WrapOptions};
use strop_core::Buffer;
use strop_engine::editor::Editor;
use strop_engine::view::ViewGeometry;

fn render_lines(editor: &mut Editor, cols: u16, rows: u16) -> Vec<String> {
    editor.prepare_view(ViewGeometry {
        columns: cols,
        rows,
    });
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    terminal
        .draw(|frame| {
            let view = strop_engine::editor::paint_view::view(editor);
            let mut scratch = crate::buffer::paint::Scratch::default();
            crate::render(&view, &mut scratch, frame);
        })
        .unwrap();
    let buf = terminal.backend().buffer();
    (0..rows)
        .map(|y| (0..cols).map(|x| buf[(x, y)].symbol()).collect::<String>())
        .collect()
}

#[test]
fn wrap_1_property_over_ascii_tabs_cjk_and_zwj() {
    let lines = [
        "plain ascii sentence that wraps across narrow pane widths",
        "\tindented\twith\ttabs\tand\twords",
        "日本語ワイド文字とEnglishの混在行",
        "emoji 👨‍👩‍👧‍👦 and combining e\u{0301} sequence!",
    ];
    for text in lines {
        let rope = ropey::Rope::from_str(text);
        let slice = rope.slice(..);
        for width in [3, 8, 12, 20] {
            for opts in [
                WrapOptions {
                    wrap: true,
                    linebreak: false,
                    breakindent: false,
                },
                WrapOptions {
                    wrap: true,
                    linebreak: true,
                    breakindent: true,
                },
            ] {
                let segs = wrap_line(slice, width, 4, opts);
                assert_eq!(segs.last().unwrap().end_byte, slice.len_bytes());
                for b in 0..slice.len_bytes() {
                    if !text.is_char_boundary(b) {
                        continue;
                    }
                    let (seg, col) = byte_to_visual(slice, b, width, 4, opts);
                    assert!(col < width);
                    let back = visual_to_byte(slice, seg, col, width, 4, opts, false);
                    assert!(back <= b);
                }
            }
        }
    }
}

#[test]
fn wrapped_pane_paints_line_numbers_on_segment_zero_only_and_breakindent() {
    let mut ed = Editor::new(Buffer::from_text("    alpha beta gamma delta\nsecond\n"));
    ed.feed_text(":set wrap linebreak breakindent<cr>");
    let rows = render_lines(&mut ed, 24, 8);
    // Line 1 wraps across multiple visual rows; row 0 has line number "1",
    // continuation rows have blank gutter, and line 2 gets number "2".
    assert!(rows[0].contains("1"), "row 0 should carry line 1: {rows:?}");
    assert!(
        rows[0].contains("alpha"),
        "row 0 should show alpha: {rows:?}"
    );
    assert!(
        !rows[1].trim_start().starts_with('1') && !rows[1].trim_start().starts_with('2'),
        "continuation row must not repeat line number: {rows:?}"
    );
    let second_row = rows
        .iter()
        .position(|r| r.contains("second"))
        .expect("line 2 visible");
    assert!(
        second_row >= 2,
        "line 1 should occupy at least 2 visual rows: {rows:?}"
    );
    assert!(
        rows[second_row].contains("2"),
        "line 2 row should carry line number 2: {rows:?}"
    );
}
