//! What a buffer answers about its text and flags: lines, columns, char
//! boundaries and clusters, the readonly policy, the diagnostic excerpt and
//! the saved-state marks. The edit path is tested with `mutation.rs`.
use super::*;

#[test]
fn a_readonly_reason_stays_with_the_first_owner_until_cleared() {
    let mut b = Buffer::from_text("abc");
    assert!(!b.readonly && b.readonly_reason.is_none());
    b.set_readonly(ReadonlyReason::Command);
    assert!(b.readonly);
    assert_eq!(b.readonly_reason, Some(ReadonlyReason::Command));
    b.set_readonly(ReadonlyReason::GitSurface);
    assert_eq!(b.readonly_reason, Some(ReadonlyReason::Command));
    b.clear_readonly();
    assert!(!b.readonly && b.readonly_reason.is_none());
    b.set_readonly(ReadonlyReason::GitSurface);
    assert_eq!(b.readonly_reason, Some(ReadonlyReason::GitSurface));
}

#[test]
fn a_read_buffer_carries_the_evidence_of_its_read() {
    let stamp = DiskStamp {
        modified: std::time::UNIX_EPOCH + std::time::Duration::from_secs(5),
        object: Some((1, 2)),
        content: None,
    };
    let b = Buffer::from_read(
        "/x/a.txt".into(),
        Rope::from_str("hi"),
        Some(stamp),
        "/real/a.txt".into(),
        true,
    );
    assert_eq!(b.path.as_deref(), Some(std::path::Path::new("/x/a.txt")));
    assert_eq!(b.file_identity(), Some(std::path::Path::new("/real/a.txt")));
    assert_eq!(b.disk_stamp(), Some(stamp));
    assert!(!b.readonly && !b.is_dirty());
    let b = Buffer::from_read("/x/b".into(), Rope::new(), None, "/x/b".into(), false);
    assert!(b.readonly);
    assert_eq!(b.readonly_reason, Some(ReadonlyReason::Filesystem));
    assert_eq!(b.disk_stamp(), None);
    let fresh = Buffer::from_text("t");
    assert_eq!(fresh.file_identity(), None);
    assert_eq!(fresh.disk_stamp(), None);
}

#[test]
fn the_excerpt_is_the_whole_text_or_a_cut_head() {
    let max = crate::trace::MAX_EXCERPT_BYTES;
    assert_eq!(Buffer::from_text("").text_excerpt(), (String::new(), false));
    assert_eq!(
        Buffer::from_text("abc").text_excerpt(),
        ("abc".into(), false)
    );
    let exact = "x".repeat(max);
    assert_eq!(
        Buffer::from_text(&exact).text_excerpt(),
        (exact.clone(), false)
    );
    let (head, cut) = Buffer::from_text(&format!("{exact}y")).text_excerpt();
    assert!(cut);
    assert_eq!(head, exact);
    // a character straddling the cap is left out whole, not dropped with its head
    let straddle = format!("{}é{}", "x".repeat(max - 1), "tail");
    let (head, cut) = Buffer::from_text(&straddle).text_excerpt();
    assert!(cut);
    assert_eq!(head, "x".repeat(max - 1));
    // a character ending exactly at the cap stays
    let fits = format!("{}éz", "x".repeat(max - 2));
    let (head, cut) = Buffer::from_text(&fits).text_excerpt();
    assert!(cut);
    assert_eq!(head.len(), max);
    assert!(head.ends_with('é'));
    // three- and four-byte characters straddle the same way
    for wide in ["界", "🦀"] {
        let text = format!("{}{wide}{wide}", "x".repeat(max - 1));
        let (head, cut) = Buffer::from_text(&text).text_excerpt();
        assert!(cut);
        assert_eq!(head, "x".repeat(max - 1));
    }
}

#[test]
fn the_saved_state_follows_the_marks_and_the_revision_counts_edits() {
    let mut b = Buffer::from_text("abc");
    assert!(!b.is_dirty());
    let before = b.revision();
    b.mark_modified();
    assert!(b.is_dirty());
    b.mark_clean();
    assert!(!b.is_dirty());
    b.mark_dirty();
    assert!(b.is_dirty());
    b.mark_clean();
    assert!(!b.is_dirty());
    assert_eq!(b.revision(), before);
    let step = b.open_step();
    b.edit().insert(0, "x").unwrap();
    b.close_step(step, None);
    assert!(b.is_dirty());
    assert_ne!(b.revision(), before);
    b.mark_clean();
    assert!(!b.is_dirty());
    b.undo().unwrap();
    assert!(b.is_dirty(), "leaving the saved node dirties");
    b.redo().unwrap();
    assert!(!b.is_dirty(), "returning to it cleans");
    // a text that matches no saved state has no node to return to
    b.mark_dirty();
    b.undo().unwrap();
    b.redo().unwrap();
    assert!(b.is_dirty());
    assert_eq!(b.history().depth(), 2);
}

#[test]
fn lines_start_and_end_around_their_terminators() {
    let b = Buffer::from_text("ab\r\ncde\n\nf");
    assert_eq!(b.len_lines(), 4);
    assert_eq!(b.line_start(0), 0);
    assert_eq!(b.line_start(1), 4);
    assert_eq!(b.line_start(2), 8);
    assert_eq!(b.line_start(3), 9);
    assert_eq!(b.line_start(99), 9);
    assert_eq!(b.line_end(0), 2);
    assert_eq!(b.line_end(1), 7);
    assert_eq!(b.line_end(2), 8);
    assert_eq!(b.line_end(3), 10);
    assert_eq!(b.line_end(99), 10);
    assert_eq!(b.line_text(0), "ab");
    assert_eq!(b.line_text(1), "cde");
    assert_eq!(b.line_text(2), "");
    assert_eq!(b.line_text(3), "f");
    // a bare CR is content; the last line without a terminator ends at the text
    let b = Buffer::from_text("a\rb\n");
    assert_eq!(b.line_end(0), 3);
    let b = Buffer::from_text("\n");
    assert_eq!(b.line_end(0), 0);
    assert_eq!(b.line_end(1), 1);
    let b = Buffer::from_text("\r\n\r\n");
    assert_eq!((b.line_end(0), b.line_end(1)), (0, 2));
}

#[test]
fn offsets_map_to_lines_columns_and_points() {
    let b = Buffer::from_text("ab\ncde\n\nf");
    assert_eq!(b.line_of(0), 0);
    assert_eq!(b.line_of(2), 0);
    assert_eq!(b.line_of(3), 1);
    assert_eq!(b.line_of(7), 2);
    assert_eq!(b.line_of(8), 3);
    assert_eq!(b.line_of(999), 3);
    assert_eq!(b.col_of(0), 0);
    assert_eq!(b.col_of(2), 2);
    assert_eq!(b.col_of(5), 2);
    assert_eq!(b.col_of(8), 0);
    assert_eq!(b.point_of(5), (1, 2));
    assert_eq!(b.point_of(999), (3, 1));
    assert_eq!(Buffer::point_extent("abc"), (0, 3));
    assert_eq!(Buffer::point_extent("ab\ncde"), (1, 3));
    assert_eq!(Buffer::point_extent("ab\n"), (1, 0));
    assert_eq!(Buffer::point_extent("a\nb\nc"), (2, 1));
    assert_eq!(Buffer::point_extent(""), (0, 0));
}

#[test]
fn the_last_content_line_ignores_the_phantom_line_after_a_final_newline() {
    assert_eq!(Buffer::from_text("").last_content_line(), 0);
    assert_eq!(Buffer::from_text("a").last_content_line(), 0);
    assert_eq!(Buffer::from_text("a\n").last_content_line(), 0);
    assert_eq!(Buffer::from_text("a\nb").last_content_line(), 1);
    assert_eq!(Buffer::from_text("a\nb\n").last_content_line(), 1);
    assert_eq!(Buffer::from_text("a\n\n").last_content_line(), 1);
    assert_eq!(Buffer::from_text("\n").last_content_line(), 0);
    assert_eq!(Buffer::from_text("a\r\nb\r\n").last_content_line(), 1);
}

#[test]
fn bytes_read_as_nul_when_there_are_none() {
    let b = Buffer::from_text("aé");
    assert_eq!(b.byte(0), b'a');
    assert_eq!(b.byte(1), 0xC3);
    assert_eq!(b.byte(99), 0xA9);
    assert_eq!(Buffer::from_text("").byte(0), 0);
    assert_eq!(b.byte_at(0), Some(b'a'));
    assert_eq!(b.byte_at(2), Some(0xA9));
    assert_eq!(b.byte_at(3), None);
    assert_eq!(b.byte_at(99), None);
    assert_eq!(Buffer::from_text("").byte_at(0), None);
}

#[test]
fn char_boundaries_clamp_down_and_ceil_up() {
    let b = Buffer::from_text("a🦀é");
    // a(0) 🦀(1..5) é(5..7), len 7
    for (offset, boundary) in [
        (0, true),
        (1, true),
        (2, false),
        (3, false),
        (4, false),
        (5, true),
        (6, false),
        (7, true),
        (8, false),
        (99, false),
    ] {
        assert_eq!(b.is_boundary(offset), boundary, "{offset}");
    }
    for (offset, floor, ceil) in [
        (0, 0, 0),
        (1, 1, 1),
        (2, 1, 5),
        (4, 1, 5),
        (5, 5, 5),
        (6, 5, 7),
        (7, 7, 7),
        (99, 7, 7),
    ] {
        assert_eq!(b.clamp_boundary(offset), floor, "clamp {offset}");
        assert_eq!(b.ceil_boundary(offset), ceil, "ceil {offset}");
    }
    assert_eq!(Buffer::from_text("").clamp_boundary(3), 0);
    assert_eq!(Buffer::from_text("").ceil_boundary(3), 0);
}

#[test]
fn a_slice_is_clamped_to_char_boundaries_and_never_inverted() {
    let b = Buffer::from_text("a🦀é!");
    assert_eq!(b.slice_string(Range::charwise(0, 1)), "a");
    assert_eq!(b.slice_string(Range::charwise(1, 5)), "🦀");
    assert_eq!(b.slice_string(Range::charwise(0, 99)), "a🦀é!");
    // a start inside a character clamps down to it, an end inside clamps down too
    assert_eq!(b.slice_string(Range::charwise(2, 5)), "🦀");
    assert_eq!(b.slice_string(Range::charwise(3, 7)), "🦀é");
    assert_eq!(b.slice_string(Range::charwise(2, 3)), "");
    assert_eq!(b.slice_string(Range::charwise(5, 5)), "");
}

#[test]
fn a_cluster_is_a_base_character_with_its_combining_marks() {
    // e + combining acute, a flag (two regional indicators), then plain text
    let b = Buffer::from_text("e\u{301}x\u{1F1E9}\u{1F1EA}y\nz");
    assert_eq!(b.cluster_end(0), 3);
    assert_eq!(b.cluster_end(3), 4);
    assert_eq!(b.cluster_end(4), 12);
    assert_eq!(b.cluster_end(12), 13);
    // inside a character: the cluster that starts at the next boundary
    assert_eq!(b.cluster_end(1), 3);
    // at the end of a line it steps over the terminator, never past the text
    assert_eq!(b.cluster_end(13), 14);
    assert_eq!(b.cluster_end(14), 15);
    assert_eq!(b.cluster_end(15), 15);
    assert_eq!(Buffer::from_text("").cluster_end(0), 0);
    // only a bounded window of a very long cluster is read
    let long = format!("e{}", "\u{301}".repeat(100));
    let b = Buffer::from_text(&long);
    assert_eq!(b.cluster_end(0), 1 + 2 * 32);
}

#[test]
fn a_cluster_starts_at_its_base_character() {
    let buf = Buffer::from_text("e\u{301}x\nab\n");
    // e, mark (two bytes), x
    assert_eq!(buf.cluster_start(0), 0);
    assert_eq!(buf.cluster_start(1), 0);
    assert_eq!(buf.cluster_start(3), 3);
    // the line's start bounds the walk back
    assert_eq!(buf.cluster_start(5), 5);
    assert_eq!(buf.cluster_start(6), 6);
    // past the end: stays
    assert_eq!(buf.cluster_start(buf.len_bytes()), buf.len_bytes());
}

#[test]
fn a_cluster_with_several_marks_starts_at_its_base() {
    // a, e + two marks (bytes 1..5), x; and a base alone after a line break
    let buf = Buffer::from_text("ae\u{301}\u{302}x\n\u{301}y\n");
    assert_eq!(buf.cluster_start(1), 1);
    assert_eq!(buf.cluster_start(2), 1);
    assert_eq!(buf.cluster_start(4), 1);
    assert_eq!(buf.cluster_start(6), 6);
    // a mark that begins a line has no base to go back to
    assert_eq!(buf.cluster_start(8), 8);
}

#[test]
fn a_disk_stamp_is_its_time_and_object_and_carries_its_content_without_being_it() {
    let stamp = |seconds: u64, object: Option<(u64, u64)>, content: Option<[u8; 32]>| DiskStamp {
        modified: std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds),
        object,
        content,
    };
    let base = stamp(5, Some((1, 2)), Some([7; 32]));
    assert_eq!(base, stamp(5, Some((1, 2)), Some([7; 32])));
    assert_eq!(
        base,
        stamp(5, Some((1, 2)), None),
        "the content is evidence, not identity"
    );
    assert_eq!(base, stamp(5, Some((1, 2)), Some([8; 32])));
    assert_ne!(base, stamp(6, Some((1, 2)), Some([7; 32])), "another time");
    assert_ne!(
        base,
        stamp(5, Some((1, 3)), Some([7; 32])),
        "another object"
    );
    assert_ne!(base, stamp(5, None, Some([7; 32])), "no object");
}
