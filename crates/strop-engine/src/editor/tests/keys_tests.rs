//! Plan 0095's keys, where the differential harness cannot see: register
//! contents by name, modes mid-command, messages, prompts, marks that
//! are gone.

use super::*;
use strop_core::frontend_input::Key;

fn editor_with(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

#[test]
fn the_filter_operator_opens_the_command_line_with_its_range() {
    let mut e = editor_with("b\na\nc\n");
    e.feed_text("!j");
    assert_eq!(e.cmdline.text(), ":.,.+1!");
    e.feed(Key::Esc);
    e.feed(Key::Esc);
    e.feed_text("!!");
    assert_eq!(e.cmdline.text(), ":.!");
    e.feed(Key::Esc);
    e.feed(Key::Esc);
    e.feed_text("Vj!");
    assert_eq!(e.cmdline.text(), ":'<,'>!");
    assert_eq!(e.mode, Mode::Normal);
}

#[test]
fn an_operator_strop_lacks_takes_its_motion_and_says_so() {
    for keys in ["=ip", "gqip", "gwip", "zfip", "=="] {
        let mut e = editor_with("  one\n  two\n");
        e.feed_text(keys);
        assert_eq!(text(&e), "  one\n  two\n", "{keys}");
        assert_eq!(
            e.mode,
            Mode::Normal,
            "{keys}: `ip` must not be typed as i then p"
        );
        assert!(
            e.message.contains("is not supported"),
            "{keys}: {}",
            e.message
        );
        assert!(e.walker.is_ground());
    }
}

#[test]
fn the_alternate_file_register() {
    let mut e = editor_with("one\n");
    assert!(matches!(
        e.read_register(Some('#')),
        Ok(crate::editor::registers::RegisterRead::Text(register)) if register.text.is_empty()
    ));
    e.feed_text("\"#yy");
    assert!(
        e.message.contains('#'),
        "the register is read-only: {}",
        e.message
    );
}

#[test]
fn q_records_only_into_a_register() {
    let mut e = editor_with("one\n");
    e.feed_text("q-");
    assert!(e.recording.is_none());
    assert!(e.message.contains("not a register"));
    // `q:` is the command-line window, never a recording
    e.feed_text("q:");
    assert!(e.recording.is_none());
    assert_eq!(e.buf().name.as_deref(), Some("command line"));
}
