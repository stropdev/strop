//! Ctrl-C comment toggling over visual selections.
//! Lifted from editor/tests/visual_object_tests.rs.

use strop_core::Buffer;
use strop_engine::editor::Editor;

#[test]
fn ctrl_c_toggles_whole_selected_lines_and_undo_restores_once() {
    for (extension, token) in [("rs", "//"), ("py", "#"), ("lua", "--")] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(format!("example.{extension}"));
        std::fs::write(&path, "  one\n\n  two\n").unwrap();
        let mut e = Editor::new(Buffer::from_text(""));
        e.set_worker_runtime(strop_host::worker::runtime());
        e.set_local_fs(strop_host::fs::local_fs_port(
            &strop_host::cap::mint_host_caps(),
        ));
        e.open_fixture(&path).unwrap();
        e.feed_text("V2j");
        e.feed(strop_core::frontend_input::Key::CtrlC);
        assert_eq!(
            e.observation().text,
            format!("  {token} one\n\n  {token} two\n")
        );
        assert_eq!(e.observation().mode, "NORMAL");
        assert!(!e.should_quit());
        e.feed_text("u");
        assert_eq!(e.observation().text, "  one\n\n  two\n");
        e.feed_text("V2j");
        e.feed(strop_core::frontend_input::Key::CtrlC);
        e.feed_text("V2j");
        e.feed(strop_core::frontend_input::Key::CtrlC);
        assert_eq!(e.observation().text, "  one\n\n  two\n");
    }
}

#[test]
fn visual_ctrl_c_expands_partial_lines_and_refuses_unknown_languages() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("example.rs");
    std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
    let mut e = Editor::new(Buffer::from_text(""));
    e.set_worker_runtime(strop_host::worker::runtime());
    e.set_local_fs(strop_host::fs::local_fs_port(
        &strop_host::cap::mint_host_caps(),
    ));
    e.open_fixture(&path).unwrap();
    e.feed_text("vjl");
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert_eq!(e.observation().text, "// one\n// two\nthree\n");
    let mut plain = Editor::new(Buffer::from_text("one\ntwo\n"));
    plain.feed_text("Vj");
    plain.feed(strop_core::frontend_input::Key::CtrlC);
    assert_eq!(plain.buf().text(), "one\ntwo\n");
    assert!(plain
        .observation()
        .message
        .contains("recognized file language"));
    assert!(!plain.should_quit());
}

#[test]
fn visual_comments_preserve_crlf_and_only_uncomment_complete_runs() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("example.rs");
    std::fs::write(&path, "// one\r\n//two\r\nthree\r\n").unwrap();
    let mut e = Editor::new(Buffer::from_text(""));
    e.set_worker_runtime(strop_host::worker::runtime());
    e.set_local_fs(strop_host::fs::local_fs_port(
        &strop_host::cap::mint_host_caps(),
    ));
    e.open_fixture(&path).unwrap();
    e.feed_text("V2j");
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert_eq!(
        e.observation().text,
        "// // one\r\n// //two\r\n// three\r\n"
    );
    e.feed_text("V2j");
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert_eq!(e.observation().text, "// one\r\n//two\r\nthree\r\n");
    e.feed_text("ggVj");
    e.feed(strop_core::frontend_input::Key::CtrlC);
    assert_eq!(e.observation().text, "one\r\ntwo\r\nthree\r\n");
}
