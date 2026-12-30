//! A split is the last step of a successful picker open, never a
//! speculative pane left behind while ranking or I/O runs.
use super::super::{Editor, Kind, Payload, Picker, PickerGlue, ProjectStatus};
use crate::editor::{paint_view::bottom_row, Axis, Layout};
use crate::view::BottomRow;
use strop_core::{frontend_input::Key, Buffer};
use strop_picker::Listing;

fn fixture() -> (tempfile::TempDir, Editor) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("target.txt"), "one\nsecond needle\n").unwrap();
    let e = Editor::new_in(Buffer::from_text(""), root.path().to_owned());
    (root, e)
}

fn assert_split(e: &Editor, axis: Axis) {
    assert!(!e.picker_open(), "{}", e.message());
    assert_eq!(
        (e.panes().len(), e.active_pane()),
        (2, 1),
        "{}",
        e.message()
    );
    assert_eq!(
        e.layout(),
        &Layout::Split {
            axis,
            children: vec![Layout::Leaf, Layout::Leaf]
        }
    );
}

#[test]
fn files_wait_for_ranking_then_read_before_splitting_the_pristine_scratch() {
    for (chord, axis) in [("<a-v>", Axis::Row), ("<a-s>", Axis::Column)] {
        let (root, mut e) = fixture();
        let scratch = e.current();
        let history = e.view().jumps.clone();
        e.open_picker(Listing::Files);
        e.paste_bracketed("target");
        e.feed_text(chord);
        assert!(e.picker_open());
        e.wait_picker();
        assert_eq!(e.panes().len(), 1, "no split until the file loads");
        assert!(!e.picker_open());
        e.wait_io().unwrap();
        assert_split(&e, axis);
        assert_eq!(e.panes()[0].doc, scratch);
        assert_eq!(e.panes()[0].jumps, history);
        assert_eq!(
            e.buf().path.as_deref(),
            Some(root.path().join("target.txt").as_path())
        );
        e.feed(Key::CtrlO);
        assert_eq!(e.current(), scratch);
    }
}

#[test]
fn active_buffer_splits_copy_the_live_caret_and_nest_at_the_active_pane() {
    let mut e = Editor::new(Buffer::from_text("first\nsecond\nthird\n"));
    e.feed_text("j");
    let source = e.current();
    e.open_picker(Listing::Buffers);
    e.wait_picker();
    e.feed_text("<c-v>");
    assert!(e.picker_open());
    e.feed_text("<a-n><a-v>");
    assert_split(&e, Axis::Row);
    assert_eq!((e.current(), e.head()), (source, 6));
    e.feed_text("j");
    assert_eq!(e.panes()[0].sels.primary().head, 6);
    e.open_picker(Listing::Buffers);
    e.feed(Key::Alt('s'));
    e.wait_picker();
    assert_eq!(e.active_pane(), 2);
    assert_eq!(
        e.layout(),
        &Layout::Split {
            axis: Axis::Row,
            children: vec![
                Layout::Leaf,
                Layout::Split {
                    axis: Axis::Column,
                    children: vec![Layout::Leaf, Layout::Leaf]
                }
            ]
        }
    );
    e.feed_text("k");
    assert_eq!(e.panes()[1].sels.primary().head, 13);
}

#[test]
fn a_buffer_split_reuses_the_live_document_and_returns_to_the_origin() {
    let (root, mut e) = fixture();
    let target = e.open_fixture(&root.path().join("target.txt")).unwrap();
    e.feed_text("jIedited <esc>");
    let offset = e.head();
    let path = root.path().join("origin.txt");
    std::fs::write(&path, "source\n").unwrap();
    let origin = e.open_fixture(&path).unwrap();
    e.feed_text("l");
    e.open_picker(Listing::Buffers);
    e.wait_picker();
    e.feed(Key::Alt('v'));
    assert_split(&e, Axis::Row);
    assert_eq!((e.current(), e.head()), (target, offset));
    assert!(e.buf().is_dirty());
    assert_eq!(e.panes()[0].doc, origin);
    e.feed(Key::CtrlO);
    assert_eq!((e.current(), e.head()), (origin, 1));
}

#[test]
fn jump_to_another_line_leaves_the_source_pane_and_its_history_alone() {
    let mut e = Editor::new(Buffer::from_text("first\nsecond\nthird\n"));
    e.feed_text("Ggg");
    let history = e.view().jumps.clone();
    e.open_jumps_picker();
    e.wait_picker();
    e.feed(Key::Alt('s'));
    assert_split(&e, Axis::Column);
    assert_eq!(e.head(), 13);
    assert_eq!(e.panes()[0].sels.primary().head, 0);
    assert_eq!(e.panes()[0].jumps, history);
    e.feed(Key::CtrlO);
    assert_eq!(e.head(), 0);
}

#[test]
fn find_split_keeps_the_match_witness_and_retained_search() {
    let (root, mut e) = fixture();
    e.open_search(true);
    e.paste_bracketed("needle");
    e.feed(Key::Alt('s'));
    e.wait_picker();
    e.wait_io().unwrap();
    assert_split(&e, Axis::Column);
    assert_eq!(e.head(), "one\nsecond ".len());
    e.open_search(false);
    e.wait_picker();
    assert_eq!(e.search_scope().unwrap().root.path, root.path());
    assert_eq!(e.picker().unwrap().picker.inputs.search.text(), "needle");
    e.feed(Key::CtrlC);
    assert_eq!(e.head(), "one\nsecond ".len());
}

#[test]
fn stale_search_witness_cannot_split_an_existing_or_newly_read_target() {
    for open in [false, true] {
        let (root, mut e) = fixture();
        let path = root.path().join("target.txt");
        let source = e.current();
        if open {
            e.open_fixture(&path).unwrap();
        }
        e.open_search(false);
        e.paste_bracketed("needle");
        e.wait_picker();
        if open {
            e.replace_system(e.current(), "changed\n").unwrap();
        } else {
            std::fs::write(&path, "changed\n").unwrap();
        }
        let before = e.current();
        let history = e.view().jumps.clone();
        e.feed(Key::Alt('v'));
        e.wait_io().unwrap();
        assert!(e.message().contains("changed"), "{}", e.message());
        assert_eq!(e.panes().len(), 1);
        assert_eq!(e.current(), before);
        assert_eq!(e.view().jumps, history);
        if !open {
            assert_eq!(e.current(), source);
            assert_eq!(e.world.docs.len(), 1);
        }
    }
}

#[test]
fn missing_directory_and_unreadable_results_do_not_create_a_split() {
    for replacement in ["missing", "directory", "invalid utf8"] {
        let (root, mut e) = fixture();
        let source = e.current();
        e.open_picker(Listing::Files);
        e.wait_picker();
        let path = root.path().join("target.txt");
        std::fs::remove_file(&path).unwrap();
        match replacement {
            "missing" => {}
            "directory" => std::fs::create_dir(&path).unwrap(),
            _ => std::fs::write(&path, [0xff]).unwrap(),
        }
        e.feed(Key::Alt('v'));
        e.wait_io().unwrap();
        assert!(!e.message().is_empty(), "{replacement}");
        assert_eq!(
            (e.panes().len(), e.world.docs.len(), e.current()),
            (1, 1, source)
        );
        if replacement == "missing" {
            e.feed_text(":split target.txt<cr>");
            e.wait_io().unwrap();
            assert_eq!(e.panes().len(), 2, "explicit :split can create files");
            assert!(e.message().contains("new file"));
        }
    }
}

#[test]
fn late_success_after_cancellation_or_a_focus_change_cannot_split() {
    for cancel in [true, false] {
        let (_root, mut e) = fixture();
        e.open_picker(Listing::Files);
        e.wait_picker();
        e.feed(Key::Alt('s'));
        let success = e.recv_io(std::time::Duration::from_secs(60)).unwrap();
        if cancel {
            e.feed(Key::Esc);
        } else {
            e.split_document(true, e.current());
        }
        let panes = e.panes().to_vec();
        e.handle_io(success);
        assert_eq!(e.panes(), panes);
        assert_eq!(e.world.docs.len(), 1);
    }
}

#[test]
fn moving_editing_or_closing_takes_back_a_queued_split() {
    for key in [Key::Down, Key::Char('t'), Key::Esc, Key::CtrlC] {
        let (_root, mut e) = fixture();
        e.open_picker(Listing::Files);
        e.feed(Key::Alt('v'));
        e.feed(key);
        e.wait_picker();
        e.wait_io().unwrap();
        assert_eq!(e.picker_open(), !matches!(key, Key::Esc | Key::CtrlC));
        assert_eq!(e.panes().len(), 1);
    }
}

#[test]
fn ctrl_c_restores_search_origin_and_clears_the_queued_split_on_reopen() {
    let (root, mut e) = fixture();
    e.open_fixture(&root.path().join("target.txt")).unwrap();
    e.feed_text("j");
    let origin = e.head();
    e.open_search(false);
    e.paste_bracketed("needle");
    e.feed(Key::Alt('v'));
    e.set_head(0);
    e.feed(Key::CtrlC);
    assert_eq!(e.head(), origin);
    assert!(!e.picker_open());
    e.open_search(false);
    e.wait_picker();
    assert_eq!(e.picker().unwrap().picker.inputs.search.text(), "needle");
    assert_eq!(e.panes().len(), 1);
}

fn no_split_keys(e: &mut Editor) {
    let Some(BottomRow::Keys(row)) = bottom_row(e) else {
        panic!("picker expected")
    };
    assert!(!row
        .hints
        .iter()
        .any(|hint| matches!(hint.keys, "alt-v" | "alt-s")));
    e.feed_text("<a-v><a-s>");
    assert_eq!(bottom_row(e), Some(BottomRow::Keys(row)));
    assert_eq!(e.panes().len(), 1);
    assert!(!e.input_normal());
}

#[test]
fn invalid_queries_and_empty_results_do_not_split() {
    for query in ["language:", "no-matching-file"] {
        let (_root, mut e) = fixture();
        e.open_picker(Listing::Files);
        e.wait_picker();
        e.paste_bracketed(query);
        e.wait_picker();
        no_split_keys(&mut e);
        assert_eq!(e.picker().unwrap().picker.inputs.search.text(), query);
    }
}

#[test]
fn ignored_split_chords_are_not_escape_then_a_letter() {
    for kind in [
        Kind::Theme,
        Kind::Actions,
        Kind::TabSize,
        Kind::Branches,
        Kind::RemoteHosts,
        Kind::RemoteAddress,
    ] {
        let (_root, mut e) = fixture();
        e.set_picker(PickerGlue::diagnostics(Picker::new(kind, vec![], false)));
        no_split_keys(&mut e);
        assert!(e.picker().unwrap().picker.inputs.search.text().is_empty());
    }
    let (root, mut e) = fixture();
    e.open_picker(Listing::Files);
    e.wait_picker();
    e.feed(Key::CtrlSpace);
    no_split_keys(&mut e);
    assert!(e.picker().unwrap().suggestions.is_some());
    e.feed(Key::CtrlC);
    assert!(!e.picker_open());
    e.open_picker(Listing::WorkspaceSymbols);
    e.wait_picker();
    e.record_project_status(
        root.path().to_owned(),
        ProjectStatus::ambiguous("package.json"),
    );
    e.wait_picker();
    assert!(matches!(
        e.picker().unwrap().picker.current().unwrap().payload,
        Payload::ProjectStatus(_)
    ));
    no_split_keys(&mut e);
}

#[test]
fn workspace_symbols_check_disk_evidence_before_splitting() {
    for changed in [false, true] {
        let (root, mut e) = fixture();
        let path = root.path().join("lib.rs");
        std::fs::write(&path, "\nfn alpha() {}\n").unwrap();
        let source = e.current();
        e.open_picker(Listing::WorkspaceSymbols);
        e.wait_picker();
        if changed {
            std::fs::write(&path, "\nfn omega() {}\n").unwrap();
        }
        e.feed(Key::Alt('v'));
        e.wait_io().unwrap();
        if changed {
            assert_eq!(e.panes().len(), 1);
            assert_eq!(e.current(), source);
            assert!(e.message().contains("changed"), "{}", e.message());
        } else {
            assert_split(&e, Axis::Row);
            assert_eq!(e.panes()[0].doc, source);
            assert_eq!(e.head(), 4);
        }
    }
}
