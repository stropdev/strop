//! Change-plan engine: application, refusals, grouped undo — driven
//! through injected LspEvents like the live wire delivers them.

use super::*;
use crate::editor::events::Completion;
use crate::editor::Editor;
use std::path::PathBuf;
use strop_core::id::LineIndex;
use strop_core::workspace::ResourceLocation;
use strop_core::Buffer;
use strop_lsp::{
    LspEvent, PositionEncoding, ReplyContext, RequestId, RequestKind, RequestStamp, ServerColumn,
    ServerEdit, ServerId, ServerPosition,
};

fn at(line: usize, col: usize) -> ServerPosition {
    ServerPosition {
        line: LineIndex::new(line),
        column: ServerColumn::new(col),
    }
}

fn edit(sl: usize, sc: usize, el: usize, ec: usize, text: &str) -> ServerEdit {
    ServerEdit {
        start: at(sl, sc),
        end: at(el, ec),
        new_text: text.into(),
    }
}

fn arm(e: &mut Editor, document: DocumentId, id: u64, kind: RequestKind) -> ReplyContext {
    let server = ServerId::new(7);
    let (revision, path) = {
        let doc = e.world.docs.get(document).unwrap();
        (doc.buf().revision(), doc.buf().path.clone().unwrap())
    };
    e.lsp_state.bindings.insert(
        document,
        crate::editor::lsp::state::Binding {
            server,
            revision,
            path,
            root: PathBuf::from("/workspace"),
            language: "rust".into(),
            target: strop_core::workspace::Filesystem::Local,
        },
    );
    let stamp = RequestStamp {
        request: RequestId::new(id),
        server,
        document,
        revision,
    };
    e.lsp_state.navigation = Some(stamp);
    ReplyContext {
        stamp,
        encoding: PositionEncoding::Utf8,
        kind,
    }
}

fn file_editor(dir: &tempfile::TempDir, name: &str, text: &str) -> (Editor, DocumentId) {
    std::fs::write(dir.path().join(name), text).unwrap();
    let mut e = Editor::new_in(Buffer::from_text("scratch\n"), dir.path().to_path_buf());
    e.open_fixture(&dir.path().join(name)).unwrap();
    let document = e.current();
    (e, document)
}

#[test]
fn invalid_mutation_coordinates_do_not_clamp_into_valid_text() {
    let cases = [
        (PositionEncoding::Utf8, edit(99, 0, 99, 1, "wrong line")),
        (PositionEncoding::Utf16, edit(0, 999, 0, 1000, "past line")),
        (PositionEncoding::Utf16, edit(0, 2, 0, 3, "half surrogate")),
    ];
    for (encoding, replacement) in cases {
        let directory = tempfile::tempdir().unwrap();
        let (mut editor, document) = file_editor(&directory, "coordinates.txt", "a😀z");
        let mut context = arm(&mut editor, document, 1, RequestKind::Format);
        context.encoding = encoding;
        editor.handle_app_event(Completion::Lsp(LspEvent::Edits {
            context,
            edits: vec![replacement],
        }));
        assert_eq!(editor.doc(document).buf().text().to_string(), "a😀z");
        assert!(!editor.doc(document).buf().is_dirty());
    }
}

#[test]
fn auto_format_chains_the_save_after_formatting() {
    // config auto_format: the format reply runs the waiting save —
    // formatting happens, then the write (helix's auto-format).
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "chain.txt", "hello   world\n");
    let context = arm(&mut e, document, 1, RequestKind::Format);
    e.lsp_state.after_format = Some(crate::editor::lsp::state::AfterFormat::Save {
        document,
        close: false,
        force: false,
        request: context.stamp,
    });
    e.handle_app_event(Completion::Lsp(LspEvent::Edits {
        context,
        edits: vec![edit(0, 0, 0, 13, "hello world")],
    }));
    e.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("chain.txt")).unwrap(),
        "hello world\n",
        "the chained save wrote the formatted text"
    );
}

#[test]
fn auto_format_chains_the_save_when_already_formatted() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "chain2.txt", "hello world\n");
    let context = arm(&mut e, document, 1, RequestKind::Format);
    e.lsp_state.after_format = Some(crate::editor::lsp::state::AfterFormat::Save {
        document,
        close: false,
        force: false,
        request: context.stamp,
    });
    e.handle_app_event(Completion::Lsp(LspEvent::Edits {
        context,
        edits: Vec::new(),
    }));
    e.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("chain2.txt")).unwrap(),
        "hello world\n",
        "an empty format reply still saves"
    );
}

#[test]
fn auto_format_chains_the_save_on_formatter_refusal() {
    // A refused/failed format never holds the save hostage.
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "chain3.txt", "hello world\n");
    let context = arm(&mut e, document, 1, RequestKind::Format);
    e.lsp_state.after_format = Some(crate::editor::lsp::state::AfterFormat::Save {
        document,
        close: false,
        force: false,
        request: context.stamp,
    });
    e.handle_app_event(Completion::Lsp(LspEvent::Note {
        context,
        text: "format is not supported by this language server".into(),
    }));
    e.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("chain3.txt")).unwrap(),
        "hello world\n"
    );
    assert!(
        e.world.message.contains("format warning") && e.world.message.contains("not supported")
    );
}

#[test]
fn plain_save_without_a_binding_writes_directly() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, _document) = file_editor(&dir, "plain.txt", "x\n");
    e.feed_text("A y");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.request_save(None, false, false);
    e.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("plain.txt")).unwrap(),
        "x y\n",
        "no binding: the save never waits for a formatter"
    );
}

#[test]
fn format_applies_edits_and_records_a_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "a.txt", "hello   world\n");
    let context = arm(&mut e, document, 1, RequestKind::Format);
    e.handle_app_event(Completion::Lsp(LspEvent::Edits {
        context,
        edits: vec![edit(0, 0, 0, 5, "hi")],
    }));
    assert_eq!(e.buf().text().to_string(), "hi   world\n");
    assert_eq!(e.world.message, "format: applied to 1 buffer(s)");
}

#[test]
fn rename_applies_across_open_documents() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, first) = file_editor(&dir, "a.txt", "alpha here\n");
    let b_path = dir.path().join("b.txt");
    std::fs::write(&b_path, "alpha there\n").unwrap();
    e.open_fixture(&b_path).unwrap();
    let second = e.current();
    let _ = arm(&mut e, first, 1, RequestKind::Rename);
    let context = arm(&mut e, second, 2, RequestKind::Rename);
    let path_a = dir.path().join("a.txt");
    e.handle_app_event(Completion::Lsp(LspEvent::WorkspaceEdits {
        context,
        edits: vec![
            (
                ResourceLocation::local(path_a.clone()),
                vec![edit(0, 0, 0, 5, "omega")],
            ),
            (
                ResourceLocation::local(b_path.clone()),
                vec![edit(0, 0, 0, 5, "omega")],
            ),
        ],
    }));
    // Multi-target rename opens the review buffer (0049 §8); nothing
    // mutates before Apply.
    let review = e.current();
    assert_ne!(review, second, "the review buffer is focused");
    assert_eq!(
        e.world.docs.get(second).unwrap().buf().text().to_string(),
        "alpha there\n",
        "unapplied"
    );
    e.review_apply_pub();
    assert_eq!(
        e.world.docs.get(second).unwrap().buf().text().to_string(),
        "omega there\n"
    );
    // `u` in the review restores both buffers and both files.
    e.wait_io().unwrap();
    e.feed_text("u");
    assert_eq!(
        e.world.docs.get(second).unwrap().buf().text().to_string(),
        "alpha there\n"
    );
    assert_eq!(
        e.world.docs.get(first).unwrap().buf().text().to_string(),
        "alpha here\n"
    );
}

#[test]
fn unbound_targets_are_named_refusals_never_silent() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "a.txt", "alpha here\n");
    let context = arm(&mut e, document, 1, RequestKind::Rename);
    e.handle_app_event(Completion::Lsp(LspEvent::WorkspaceEdits {
        context,
        edits: vec![
            (
                ResourceLocation::local(dir.path().join("a.txt")),
                vec![edit(0, 0, 0, 5, "omega")],
            ),
            (
                ResourceLocation::local(dir.path().join("ghost.txt")),
                vec![edit(0, 0, 0, 3, "x")],
            ),
        ],
    }));
    // a plan carrying refusals opens the review (0049 §8)
    assert_eq!(
        e.world.docs.get(document).unwrap().buf().text().to_string(),
        "alpha here\n",
        "unapplied"
    );
    e.review_apply_pub();
    assert_eq!(
        e.world.docs.get(document).unwrap().buf().text().to_string(),
        "omega here\n"
    );
    assert!(e.world.message.contains("refused"), "{}", e.world.message);
}

#[test]
fn a_document_edited_since_the_plan_is_refused_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "a.txt", "alpha here\n");
    let _ = arm(&mut e, document, 1, RequestKind::Rename); // bind the document
    let location = ResourceLocation::local(dir.path().join("a.txt"));
    let plan = e.build_change_plan(
        ChangeProducer::Rename,
        vec![(location, vec![edit(0, 0, 0, 5, "omega")])],
        PositionEncoding::Utf8,
    );
    e.feed_text("0rx"); // revision moves past the plan's base
    e.apply_change_plan(plan);
    assert_eq!(e.buf().text().to_string(), "xlpha here\n");
    assert!(e.world.message.contains("refused"), "{}", e.world.message);
    assert!(
        e.world.message.contains("0 buffer(s) applied"),
        "{}",
        e.world.message
    );
}

#[test]
fn stale_edit_replies_never_touch_the_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "a.txt", "alpha here\n");
    let mut context = arm(&mut e, document, 1, RequestKind::Format);
    context.stamp.revision = BufferRevision::new(99); // not the live revision
    e.handle_app_event(Completion::Lsp(LspEvent::Edits {
        context,
        edits: vec![edit(0, 0, 0, 5, "SNEAKY")],
    }));
    assert_eq!(e.buf().text().to_string(), "alpha here\n");
    assert_ne!(e.world.message, "format: applied to 1 buffer(s)");
}

#[test]
fn review_undo_skips_buffers_edited_since_the_apply() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, first) = file_editor(&dir, "a.txt", "alpha here\n");
    let b_path = dir.path().join("b.txt");
    std::fs::write(&b_path, "alpha there\n").unwrap();
    e.open_fixture(&b_path).unwrap();
    let second = e.current();
    let _ = arm(&mut e, first, 1, RequestKind::Rename);
    let context = arm(&mut e, second, 2, RequestKind::Rename);
    e.handle_app_event(Completion::Lsp(LspEvent::WorkspaceEdits {
        context,
        edits: vec![
            (
                ResourceLocation::local(dir.path().join("a.txt")),
                vec![edit(0, 0, 0, 5, "omega")],
            ),
            (
                ResourceLocation::local(b_path),
                vec![edit(0, 0, 0, 5, "omega")],
            ),
        ],
    }));
    let review = e.current();
    e.review_apply_pub();
    e.wait_io().unwrap();
    e.switch_to(second);
    e.feed_text("0rZ"); // edit b.txt after the rename
    e.switch_to(review);
    e.feed_text("u");
    assert!(
        e.world.message.contains("could not revert"),
        "{}",
        e.world.message
    );
    assert!(
        e.world.message.contains("b.txt (edited since)"),
        "{}",
        e.world.message
    );
    assert_eq!(
        e.world.docs.get(second).unwrap().buf().text().to_string(),
        "Zmega there\n"
    );
    assert_eq!(
        e.world.docs.get(first).unwrap().buf().text().to_string(),
        "alpha here\n"
    );
}

#[test]
fn a_stale_formatter_does_not_save_newer_user_input() {
    let dir = tempfile::tempdir().unwrap();
    let (mut editor, document) = file_editor(&dir, "typing.txt", "original\n");
    let context = arm(&mut editor, document, 1, RequestKind::Format);
    editor.lsp_state.after_format = Some(crate::editor::lsp::state::AfterFormat::Save {
        document,
        close: false,
        force: false,
        request: context.stamp,
    });
    editor.feed_text("iNEW <esc>");
    editor.handle_app_event(Completion::Lsp(LspEvent::Edits {
        context,
        edits: vec![edit(0, 0, 0, 8, "formatted")],
    }));
    editor.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("typing.txt")).unwrap(),
        "original\n"
    );
    assert_eq!(
        editor.doc(document).buf().text().to_string(),
        "NEW original\n"
    );
    assert!(editor.doc(document).buf().is_dirty());
    assert!(editor.world.message.contains("write not started"));
}

#[test]
fn readonly_code_action_is_refused_at_apply() {
    let dir = tempfile::tempdir().unwrap();
    let (mut e, document) = file_editor(&dir, "action.txt", "one\n");
    e.fixture_readonly(true);
    let _context = arm(&mut e, document, 1, RequestKind::CodeAction);
    let location = ResourceLocation::local(e.buf().path.clone().unwrap());
    let revision = e.buf().revision();
    e.fixture_code_actions(&["Change the word"]);
    assert_eq!(
        e.picker().map(|glue| glue.picker.kind),
        Some(strop_picker::Kind::Actions)
    );
    e.collect.changes.pending_actions[0].edits =
        Some(vec![(location, vec![edit(0, 0, 0, 3, "two")])]);
    e.accept_action(0);
    assert!(!e.picker_open());
    assert_eq!(e.buf().text(), "one\n");
    assert_eq!(e.buf().revision(), revision);
    assert!(!e.buf().is_dirty());
    assert!(
        e.world.message.contains("1 target(s) refused"),
        "{}",
        e.world.message
    );
}
