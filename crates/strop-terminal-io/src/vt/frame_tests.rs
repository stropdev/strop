use super::frame::color;
use super::*;

fn terminal(columns: u16, rows: u16) -> Vt {
    Vt::new(
        SessionId::new(1),
        Geometry {
            columns,
            rows,
            revision: 1,
        },
        None,
    )
    .unwrap()
}

fn style_of(sequence: &str) -> Style {
    let mut vt = terminal(8, 2);
    vt.feed(format!("{sequence}x").as_bytes()).unwrap();
    let (frame, _) = vt.snapshot().unwrap();
    frame.rows[0].row.cells[0].style
}

#[test]
fn each_attribute_sets_exactly_its_own_flag() {
    let flags = |style: Style| {
        [
            style.bold,
            style.italic,
            style.underline,
            style.inverse,
            style.faint,
            style.invisible,
            style.strikethrough,
        ]
    };
    for (sgr, index) in [(1, 0), (3, 1), (4, 2), (7, 3), (2, 4), (8, 5), (9, 6)] {
        let mut expected = [false; 7];
        expected[index] = true;
        assert_eq!(
            flags(style_of(&format!("\x1b[{sgr}m"))),
            expected,
            "SGR {sgr}"
        );
    }
    assert_eq!(flags(style_of("")), [false; 7]);
}

#[test]
fn indexed_and_rgb_colors_reach_the_cells() {
    let style = style_of("\x1b[38;5;200m\x1b[48;5;17m");
    assert_eq!(style.foreground, Color::Indexed(200));
    assert_eq!(style.background, Color::Indexed(17));
    let style = style_of("\x1b[38;2;1;2;3m\x1b[48;2;250;251;252m");
    assert_eq!(
        style.foreground,
        Color::Rgb(Rgb {
            red: 1,
            green: 2,
            blue: 3
        })
    );
    assert_eq!(
        style.background,
        Color::Rgb(Rgb {
            red: 250,
            green: 251,
            blue: 252
        })
    );
    let style = style_of("");
    assert_eq!(style.foreground, Color::Default);
    assert_eq!(style.background, Color::Default);
}

#[test]
fn native_colors_are_range_checked() {
    assert_eq!(color(0, 99).unwrap(), Color::Default);
    assert_eq!(color(1, 255).unwrap(), Color::Indexed(255));
    assert!(color(1, 256).is_err());
    assert_eq!(
        color(2, 0xffffff).unwrap(),
        Color::Rgb(Rgb {
            red: 255,
            green: 255,
            blue: 255
        })
    );
    assert_eq!(
        color(2, 0x010203).unwrap(),
        Color::Rgb(Rgb {
            red: 1,
            green: 2,
            blue: 3
        })
    );
    assert!(color(2, 0x1000000).is_err());
    assert!(color(3, 0).is_err());
}

#[test]
fn rows_hold_their_text_width_and_wrap_state() {
    let mut vt = terminal(4, 3);
    vt.feed("ab\u{3042}".as_bytes()).unwrap();
    let (frame, _) = vt.snapshot().unwrap();
    let row = &frame.rows[0].row;
    assert_eq!(row.cells.len(), 4);
    assert_eq!(row.text, "ab\u{3042}");
    assert_eq!(row.cells[2].width, 2);
    assert_eq!(row.cells[3].width, 0);
    assert_eq!(row.cells[0].end, 1);
    assert_eq!(row.cells[2].end, 5);
    assert_eq!(row.cells[3].end, 5);
    assert!(!row.wrapped);
    // Empty cells read as spaces.
    assert_eq!(frame.rows[1].row.text, "    ");
    // A line that overflows soft-wraps its first row.
    vt.feed(b"ZZZZZ").unwrap();
    let (frame, _) = vt.snapshot().unwrap();
    assert!(frame.rows[0].row.wrapped);
}

#[test]
fn the_cursor_state_is_reported() {
    let mut vt = terminal(10, 4);
    vt.feed(b"\x1b[3;5H").unwrap();
    let (frame, _) = vt.snapshot().unwrap();
    assert_eq!((frame.cursor.column, frame.cursor.row), (4, 2));
    assert!(frame.cursor.visible);
    vt.feed(b"\x1b[?25l").unwrap();
    assert!(!vt.snapshot().unwrap().0.cursor.visible);
    for (style, shape, blinking) in [
        (2, CursorShape::Block, false),
        (4, CursorShape::Underline, false),
        (6, CursorShape::Bar, false),
        (1, CursorShape::Block, true),
        (3, CursorShape::Underline, true),
        (5, CursorShape::Bar, true),
    ] {
        vt.feed(format!("\x1b[{style} q").as_bytes()).unwrap();
        let cursor = vt.snapshot().unwrap().0.cursor;
        assert_eq!(
            (cursor.shape, cursor.blinking),
            (shape, blinking),
            "DECSCUSR {style}"
        );
    }
}

#[test]
fn frames_carry_a_rising_revision_the_geometry_and_the_alternate_screen() {
    let mut vt = terminal(6, 3);
    let (first, _) = vt.snapshot().unwrap();
    let (second, _) = vt.snapshot().unwrap();
    assert_eq!(second.revision, first.revision + 1);
    assert_eq!(second.session, SessionId::new(1));
    assert_eq!(second.geometry.columns, 6);
    assert_eq!(second.geometry.rows, 3);
    assert!(!second.alternate);
    vt.feed(b"\x1b[?1049h").unwrap();
    assert!(vt.snapshot().unwrap().0.alternate);
    vt.feed(b"\x1b[?1049l").unwrap();
    assert!(!vt.snapshot().unwrap().0.alternate);
}

#[test]
fn scrolled_off_lines_become_history_rows_above_the_screen() {
    let mut vt = terminal(6, 2);
    vt.feed(b"one\r\ntwo\r\nthree\r\nfour").unwrap();
    let (frame, _) = vt.snapshot().unwrap();
    assert_eq!(frame.history_rows, 2);
    assert_eq!(frame.available_history_rows, 2);
    assert_eq!(frame.rows.len(), 4);
    assert_eq!(frame.rows[0].row.text.trim_end(), "one");
    assert_eq!(frame.rows[3].row.text.trim_end(), "four");
    frame.validate().unwrap();
}
