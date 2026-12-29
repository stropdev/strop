use strop_core::worker::{Completion, FailureKind, Outcome};

use super::*;

fn editor_with(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

#[test]
fn plus_register_yank_stages_a_clipboard_write() {
    let mut e = Editor::new(Buffer::from_text("hello world\n"));
    e.feed_text("\"+yw");
    assert_eq!(e.register(Some('+')).text, "hello ");
    assert!(
        e.clipboard.write.is_some(),
        "clipboard write staged for the frontend"
    );
    let mut e = Editor::new(Buffer::from_text("hello world\n"));
    e.feed_text("vl\"+y");
    assert_eq!(e.register(Some('+')).text, "he");
    assert!(e.clipboard.write.is_some());
}

#[test]
fn clipboard_paste_inserts_read_result() {
    let mut e = Editor::new(Buffer::from_text("ab\n"));
    let ticket = clipboard_ticket(&mut e);
    e.clipboard.pending = Some((PUT, ticket.clone()));
    e.clipboard.tx.deliver(Completion {
        ticket,
        outcome: Outcome::Success("XY".into()),
    });
    e.drain_clipboard();
    assert_eq!(e.buf().text().to_string(), "aXYb\n");
}

#[test]
fn clipboard_paste_reports_missing_provider() {
    let mut e = Editor::new(Buffer::from_text("ab\n"));
    let ticket = clipboard_ticket(&mut e);
    e.clipboard.pending = Some((PUT, ticket.clone()));
    e.clipboard.tx.deliver(Completion {
        ticket,
        outcome: Outcome::failed(FailureKind::Unavailable, "no clipboard provider succeeded"),
    });
    e.drain_clipboard();
    assert!(e.world.message.contains("clipboard"));
    assert_eq!(e.buf().text().to_string(), "ab\n");
}

#[test]
fn clipboard_stale_ticket_never_pastes_into_newer_request() {
    let mut e = Editor::new(Buffer::from_text("ab\n"));
    let stale = clipboard_ticket(&mut e);
    e.clipboard.pending = Some((PUT, stale.clone()));
    // a newer request superseded it before the stale result landed
    let fresh = clipboard_ticket(&mut e);
    e.clipboard.pending = Some((PUT, fresh));
    e.clipboard.tx.deliver(Completion {
        ticket: stale,
        outcome: Outcome::Success("POISON".into()),
    });
    e.drain_clipboard();
    assert_eq!(
        e.buf().text().to_string(),
        "ab\n",
        "stale clipboard result must not paste over a newer request"
    );
    assert!(e.clipboard.pending.is_some(), "newer request survives");
}

fn clipboard_ticket(e: &mut Editor) -> strop_core::worker::Ticket<crate::editor::ClipboardKey> {
    strop_core::worker::Ticket {
        request: e
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .unwrap()
            .id,
        key: crate::editor::ClipboardKey {
            document: e.current(),
        },
    }
}

#[test]
fn visual_line_deletes_whole_lines() {
    let mut e = editor_with("a\nb\nc\nd\n");
    e.feed_text("Vjd");
    assert_eq!(text(&e), "c\nd\n");
    assert_eq!(
        e.register(None).shape,
        crate::editor::registers::RegisterShape::Linewise
    );
    e.feed_text("P");
    assert_eq!(text(&e), "a\nb\nc\nd\n"); // paste linewise above
}

#[test]
fn noh_clears_search_highlight() {
    let mut e = Editor::new(Buffer::from_text("foo bar\n"));
    e.feed_text("/foo\r");
    assert!(e.editing.repeat.last_search.is_some());
    e.feed_text(":noh\r");
    assert!(e.editing.repeat.last_search.is_none());
}

#[test]
fn wq_never_closes_a_failed_save() {
    // 0014 P0: a disk error or external change must keep the buffer
    // open and dirty — closing would be silent data loss
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("wq.txt");
    std::fs::write(&f, "one\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(f.to_str().unwrap()).unwrap());
    e.feed_text("ix");
    e.feed(strop_core::frontend_input::Key::Esc);
    std::fs::write(&f, "external\n").unwrap(); // someone else writes
    std::fs::File::options()
        .write(true)
        .open(&f)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(123))
        .unwrap();
    e.feed_text(":wq\r");
    e.wait_io().unwrap();
    assert!(!e.world.should_quit, "failed save must not close");
    assert!(e.buf().is_dirty(), "still dirty");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "external\n");
    e.feed_text(":wq!\r");
    e.wait_io().unwrap();
    assert!(e.world.should_quit, "forced write quits");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "xone\n");
}
#[test]
fn ex_open_and_close_buffers() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("second.txt");
    std::fs::write(&path, "second\n").unwrap();
    let mut e = editor_with("first\n");
    e.feed_text(&format!(":e {}<cr>", path.display()));
    e.wait_io().unwrap();

    assert_eq!(e.world.docs.len(), 2);
    assert_eq!(text(&e), "second\n");
    e.feed_text(":q<cr>");
    assert_eq!(e.world.docs.len(), 1);
    assert_eq!(text(&e), "first\n");
    // dirty buffer refuses :q, allows :q!
    e.feed_text("ix");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text(":q<cr>");
    assert_eq!(e.world.docs.len(), 1);
    assert!(e.world.message.contains("unsaved"));
    e.feed_text(":q!<cr>");
    assert!(e.world.should_quit);
}

const PUT: crate::editor::registers::PasteDestination =
    crate::editor::registers::PasteDestination::Put {
        before: false,
        count: 1,
    };

/// #706: emptying an unterminated last line leaves it as an empty line, as
/// Neovim does; the break before it is not taken.
#[test]
fn emptying_an_unterminated_last_line_keeps_it() {
    for keys in ["2G0d$", "2G0d}", "2G0dg_", "2G$dv0"] {
        let mut e = editor_with("short\nno newline");
        e.feed_text(keys);
        assert_eq!(text(&e), "short\n\n", "{keys}");
    }
    // not a last line, and not emptied: unchanged behaviour
    let mut e = editor_with("short\nno newline");
    e.feed_text("2G$dw");
    assert_eq!(text(&e), "short\nno newlin");
    let mut e = editor_with("short");
    e.feed_text("d$");
    assert_eq!(text(&e), "");
}

/// #684: a base character with its combining mark is one cell; the cursor
/// never rests on the mark.
#[test]
fn the_cursor_rests_on_the_base_of_a_combined_character() {
    let mut e = editor_with("e\u{301}x y\n");
    e.feed_text("$d0");
    assert_eq!(text(&e), "y\n");
    let mut e = editor_with("e\u{301}x y\n");
    e.feed_text("2|d$");
    assert_eq!(text(&e), "e\u{301}\n");
    assert_eq!(e.head(), 0);
    let mut e = editor_with("e\u{301}x y\n");
    e.feed_text("dl");
    assert_eq!(text(&e), "x y\n");
}

/// Insert mode may sit between a base and its mark; Normal mode may not.
#[test]
fn only_insert_mode_may_rest_inside_a_cluster() {
    let mut e = editor_with("e\u{301}x\n");
    assert_eq!(e.clamp_pos(1), 0);
    e.feed_text("i");
    assert_eq!(e.clamp_pos(1), 1);
}
