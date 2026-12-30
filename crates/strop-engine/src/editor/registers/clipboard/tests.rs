use super::ClipboardSource;
use crate::editor::Editor;
use std::thread;
use strop_core::worker::{FailureKind, Outcome};
use strop_core::Buffer;

struct Source {
    input_thread: thread::ThreadId,
    outcome: Outcome<String>,
}

impl ClipboardSource for Source {
    fn read(&self) -> Outcome<String> {
        assert_ne!(thread::current().id(), self.input_thread);
        self.outcome.clone()
    }
}

fn editor_with(outcome: Outcome<String>) -> Editor {
    let mut editor = Editor::new(Buffer::from_text("doc\n"));
    editor.set_clipboard_source(Box::new(Source {
        input_thread: thread::current().id(),
        outcome,
    }));
    editor
}

/// Wait only for this worker's reply (no sleeps or polling). Dispatch it
/// just as the connected event channel does.
fn paste(editor: &mut Editor, keys: &str) {
    editor.feed_text(keys);
    let delivery = editor
        .scheduler
        .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
            matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_clipboard())
        })
        .expect("clipboard worker replies");
    editor.handle_delivery(delivery);
}

#[test]
fn provider_text_lands_at_the_requested_document_position() {
    for (keys, expected) in [
        ("\"+p", "dclipoc\n"),
        ("\"*P", "clipdoc\n"),
        ("i<c-r>+", "clipdoc\n"),
    ] {
        let mut e = editor_with(Outcome::Success("clip".into()));
        paste(&mut e, keys);
        assert_eq!(e.buf().text(), expected, "{keys}");
    }
}

#[test]
fn command_and_picker_fields_paste_from_the_installed_source() {
    let mut e = editor_with(Outcome::Success("clip".into()));
    paste(&mut e, ":<c-r>+");
    assert_eq!(e.cmdline.text(), ":clip");
    assert_eq!(e.buf().text(), "doc\n");

    let mut e = editor_with(Outcome::Success("clip".into()));
    e.open_picker(strop_picker::Listing::Buffers);
    paste(&mut e, "<c-r>+");
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "clip"
    );
    assert_eq!(e.buf().text(), "doc\n");
}

#[test]
fn a_failed_read_reports_the_provider_error_without_pasting() {
    let mut e = editor_with(Outcome::failed(
        FailureKind::Unavailable,
        "no clipboard provider succeeded",
    ));
    paste(&mut e, "\"+p");
    assert_eq!(e.message(), "clipboard: no clipboard provider succeeded");
    assert_eq!(e.buf().text(), "doc\n");
}
