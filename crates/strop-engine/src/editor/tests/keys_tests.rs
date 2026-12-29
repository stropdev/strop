//! Plan 0095's keys, where the differential harness cannot see: register
//! contents by name, modes mid-command, messages, prompts, marks that
//! are gone.

use super::*;

fn editor_with(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

#[test]
fn an_operator_strop_lacks_takes_its_motion_and_says_so() {
    for keys in ["=ip", "gqip", "gwip", "zfip", "=="] {
        let mut e = editor_with("  one\n  two\n");
        e.feed_text(keys);
        assert_eq!(text(&e), "  one\n  two\n", "{keys}");
        assert_eq!(
            e.world.mode,
            Mode::Normal,
            "{keys}: `ip` must not be typed as i then p"
        );
        assert!(
            e.world.message.contains("is not supported"),
            "{keys}: {}",
            e.world.message
        );
        assert!(e.editing.walker.is_ground());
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
        e.world.message.contains('#'),
        "the register is read-only: {}",
        e.world.message
    );
}

#[test]
fn q_records_only_into_a_register() {
    let mut e = editor_with("one\n");
    e.feed_text("q-");
    assert!(e.editing.repeat.recording.is_none());
    assert!(e.world.message.contains("not a register"));
    // `q:` is the command-line window, never a recording
    e.feed_text("q:");
    assert!(e.editing.repeat.recording.is_none());
    assert_eq!(e.buf().name.as_deref(), Some("command line"));
}
