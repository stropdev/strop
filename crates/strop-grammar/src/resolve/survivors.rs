//! Pins for behaviour the goldens did not reach: operator classes, the
//! edges of tag and word scans, and the ends of buffers.

use super::walk::{Walk, BLANK};
use super::{find_character, words};
use crate::{parse, resolve, Op, Parse, Target};
use strop_core::{id::ByteOffset, Buffer};

fn range(text: &str, at: usize, keys: &str) -> Option<(usize, usize)> {
    let Parse::Complete(command) = parse(keys) else {
        panic!("{keys}")
    };
    resolve(&Buffer::from_text(text), at, &command)
        .unwrap()
        .map(|r| (r.range.start.get(), r.range.end.get()))
}

#[test]
fn operator_classes_are_told_apart() {
    for op in [
        Op::Indent,
        Op::Dedent,
        Op::Filter,
        Op::Comment,
        Op::Reindent,
        Op::Format,
        Op::FormatKeep,
        Op::Fold,
    ] {
        assert!(op.on_lines(), "{op:?}");
    }
    for op in [
        Op::Delete,
        Op::Yank,
        Op::Change,
        Op::Upper,
        Op::Lower,
        Op::ToggleCase,
        Op::Rot13,
    ] {
        assert!(!op.on_lines(), "{op:?}");
    }
    for op in [Op::Reindent, Op::FormatKeep, Op::Fold] {
        assert!(op.missing(), "{op:?}");
    }
    for op in [
        Op::Delete,
        Op::Yank,
        Op::Change,
        Op::Indent,
        Op::Dedent,
        Op::Upper,
        Op::Filter,
        Op::Comment,
        Op::Format,
    ] {
        assert!(!op.missing(), "{op:?}");
    }
}

#[test]
fn only_the_surround_edits_are_surround_targets() {
    assert!(Target::SurroundDelete('"').surround());
    assert!(Target::SurroundChange {
        from: '"',
        to: '\''
    }
    .surround());
    assert!(Target::SurroundAdd {
        ch: '"',
        inner: Box::new(Target::Linewise)
    }
    .surround());
    assert!(!Target::Linewise.surround());
    assert!(!Target::Object {
        inner: true,
        obj: crate::Object::Tag
    }
    .surround());
}

#[test]
fn a_character_search_stops_at_the_buffers_end() {
    let buffer = Buffer::from_text("abc");
    assert_eq!(
        find_character(&buffer, ByteOffset::new(3), 'c', false, 1),
        None
    );
    assert_eq!(
        find_character(&buffer, ByteOffset::new(0), 'c', false, 1),
        Some(ByteOffset::new(2))
    );
    assert_eq!(
        find_character(&buffer, ByteOffset::new(2), 'a', true, 1),
        Some(ByteOffset::new(0))
    );
    assert_eq!(
        find_character(&buffer, ByteOffset::new(2), 'a', true, 2),
        None
    );
}

#[test]
fn a_refused_word_object_on_a_trailing_empty_line_stays_there() {
    let after = |text: &str| {
        let Parse::Complete(command) = parse("diw") else {
            panic!()
        };
        crate::cursor_after_refusal(&Buffer::from_text(text), &command)
    };
    assert_eq!(after("foo\n\n"), Some(4));
}

#[test]
fn a_case_operator_over_an_empty_exclusive_range_takes_one_character() {
    // `g~0` in column 0 moves nowhere: Vim still toggles what it stands on
    assert_eq!(range("abc\n", 0, "g~0"), Some((0, 1)));
    // in a later line the step back leaves the line: the operator runs to its end
    assert_eq!(range("ab\ncd\n", 3, "g~0"), Some((3, 5)));
    // inside a line nothing changes
    assert_eq!(range("ab\ncd\n", 4, "g~0"), Some((3, 4)));
}

#[test]
fn an_exclusive_motion_ending_in_column_one_stops_at_the_previous_lines_last_character() {
    // `d}` from the `b` of "ab" ends on the empty line: the line break stays
    assert_eq!(range("ab\n\ncd\n", 1, "d}"), Some((1, 2)));
}

#[test]
fn a_tag_scan_treats_odd_angle_brackets_as_text() {
    // `< ` is no tag: the close behind it still closes
    assert_eq!(range("<a>< </a>", 4, "yit"), Some((3, 5)));
    // an empty-named close `</ ` does not hide the open that follows it
    assert_eq!(range("<a></ <a>x</a>", 10, "y2it"), None);
    // a longer name with the same start is another element
    assert_eq!(range("<a>x<ab></a>", 3, "yit"), Some((3, 8)));
    // and so is one of the same length
    assert_eq!(range("<a>x<b></a>", 3, "yit"), Some((3, 7)));
    // an open tag with attributes at the buffer's start
    assert_eq!(range("<a x>y</a>", 5, "yit"), Some((5, 6)));
}

#[test]
fn a_walk_off_the_end_fails_a_word_motion() {
    let buf = Buffer::from_text("foo");
    let mut walk = Walk::new(&buf, 3);
    assert!(!words::forward(&mut walk, 1, false, false));
}

#[test]
fn a_counted_end_backward_over_leading_blanks_runs_out_of_buffer() {
    let buf = Buffer::from_text("   x");
    let mut walk = Walk::new(&buf, 2);
    assert!(words::end_backward(&mut walk, 1, false, false));
    assert_eq!(walk.pos, 0);
    let mut walk = Walk::new(&buf, 2);
    assert!(words::end_backward(&mut walk, 2, false, false));
}

#[test]
fn end_backward_for_an_object_stops_at_the_line_it_crosses() {
    let buf = Buffer::from_text("x\n  y");
    let mut walk = Walk::new(&buf, 3);
    assert_eq!(walk.class(false), BLANK);
    assert!(words::end_backward(&mut walk, 1, false, true));
    assert_eq!(walk.pos, 1);
}

fn word_object(
    text: &str,
    cursor: usize,
    selection: Option<(usize, usize)>,
    count: usize,
    around: bool,
) -> Option<(usize, usize, bool)> {
    words::object(
        &Buffer::from_text(text),
        cursor,
        selection,
        count,
        around,
        false,
    )
    .map(|o| (o.start, o.end, o.inclusive))
}

#[test]
fn a_word_object_extends_a_one_character_selection_forward() {
    assert_eq!(
        word_object("foo bar baz", 4, Some((4, 4)), 1, false),
        Some((4, 6, true))
    );
    assert_eq!(
        word_object("ab", 0, Some((0, 0)), 1, false),
        Some((0, 1, true))
    );
}

#[test]
fn a_counted_around_word_before_empty_lines_keeps_the_blanks_it_stands_on() {
    // nvim: `y2aw` from the second `a` yanks "a\n\n"
    assert_eq!(
        word_object("a a\n\n\n", 2, None, 2, true),
        Some((2, 5, true))
    );
}

#[test]
fn a_word_motion_off_the_last_line_fails_there() {
    let buf = Buffer::from_text("foo");
    let mut walk = Walk::new(&buf, 2);
    assert!(walk.on_last_line());
    assert!(!words::forward(&mut walk, 1, false, false));
    let buf = Buffer::from_text("a\nb");
    assert!(!Walk::new(&buf, 0).on_last_line());
}

#[test]
fn a_counted_end_backward_to_the_start_of_the_buffer_succeeds() {
    let buf = Buffer::from_text("ab");
    let mut walk = Walk::new(&buf, 1);
    assert!(words::end_backward(&mut walk, 2, false, false));
    assert_eq!(walk.pos, 0);
}

#[test]
fn unicode_whitespace_is_blank_to_a_small_word_walk_but_not_a_big_one() {
    let buf = Buffer::from_text("a\u{3000}b");
    assert_eq!(Walk::new(&buf, 1).class(false), BLANK);
}

#[test]
fn stepping_back_stops_on_a_line_that_starts_with_a_combining_mark() {
    let buf = Buffer::from_text("x\n\u{301}y");
    let mut walk = Walk::new(&buf, 4);
    walk.dec();
    assert_eq!(walk.pos, 2);
}

#[test]
fn the_indent_does_not_count_past_the_end_of_the_text() {
    let buf = Buffer::from_text("  ");
    let walk = Walk::new(&buf, 2);
    assert!(walk.in_indent(0));
    assert!(!walk.in_indent(1));
}
