//! The open document and its preview are one place in both lists (#1054).
use super::{Buffer, Editor, Key};
use crate::frame_string;
use strop_picker::Listing;

fn two_files(dirty: bool) -> (tempfile::TempDir, Editor) {
    let root = tempfile::tempdir().unwrap();
    let previous = root.path().join("docs/search.md");
    let current = root.path().join("main.rs");
    std::fs::create_dir(root.path().join("docs")).unwrap();
    std::fs::write(&previous, "first\nsecond\nthird\n").unwrap();
    std::fs::write(&current, "fn main() {}\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_owned());
    editor.open_fixture(&previous).unwrap();
    editor.feed_text("3G");
    if dirty {
        editor.feed_text("Iedited <esc>");
    }
    editor.open_fixture(&current).unwrap();
    (root, editor)
}

#[test]
fn both_lists_preview_the_live_text_at_the_remembered_line() {
    for listing in [Listing::Files, Listing::Buffers] {
        let (_root, mut editor) = two_files(true);
        editor.open_picker(listing);
        editor.wait_picker();
        for width in [140, 100, 80, 48] {
            let grid = frame_string(&mut editor, width, 24).unwrap();
            let rows: Vec<_> = grid.lines().collect();
            let layout = editor.prepared_view().picker.unwrap().layout;
            assert_eq!(layout.list.y, 3);
            assert_eq!(rows[2], "─".repeat(usize::from(width)));
            let selected: String = rows[3]
                .chars()
                .take(usize::from(layout.list.width))
                .collect();
            assert!(selected.starts_with("▌ search.md"), "{grid}");
            assert!(
                selected.contains("docs/") && selected.contains(":3"),
                "{grid}"
            );
            if listing == Listing::Buffers {
                assert!(rows[0].ends_with("2 open  "), "{grid}");
                assert!(selected.ends_with("last ●  "), "{grid}");
                assert!(rows[4].contains("here"), "{grid}");
            } else {
                assert!(rows[0].ends_with(" 2  "), "{grid}");
                assert!(selected.ends_with("open · last ●  "), "{grid}");
            }
            assert!(grid.contains(" docs/search.md:3 "), "{grid}");
            assert!(grid.contains("  3  edited third"), "{grid}");
        }
    }
}

#[test]
fn terminal_counts_as_extra_and_previews_its_phase_without_line_numbers() {
    let root = tempfile::tempdir().unwrap();
    let workspace = root.path().join("strop");
    std::fs::create_dir(&workspace).unwrap();
    let file = workspace.join("shell.rs");
    std::fs::write(&file, "project source\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), workspace);
    editor.open_fixture(&file).unwrap();
    editor.terminal_fixture(
        &[("$ cargo test", Default::default())],
        strop_terminal::model::Phase::Running,
    );
    editor.open_picker(Listing::Files);
    editor.wait_picker();
    let grid = frame_string(&mut editor, 100, 30).unwrap();
    assert!(
        grid.lines().next().unwrap().ends_with("1 + 1 open  "),
        "{grid}"
    );
    editor.paste_bracketed("sh");
    editor.wait_picker();
    let grid = frame_string(&mut editor, 100, 30).unwrap();
    let rows: Vec<_> = grid.lines().collect();
    assert!(rows[0].ends_with("2 of 2  "), "{grid}");
    assert!(
        rows[3].starts_with("▌ sh ") && rows[3].contains("terminal in strop"),
        "{grid}"
    );
    assert!(
        rows[3].ends_with("open  ") && !rows[3].contains(':'),
        "{grid}"
    );
    let rule = usize::from(
        editor
            .prepared_view()
            .picker
            .unwrap()
            .layout
            .preview_rule
            .unwrap()
            .y,
    );
    assert!(rows[rule].starts_with("─ sh · running ─"), "{grid}");
    assert_eq!(rows[rule + 1].trim_end(), "  $ cargo test");
}

#[test]
fn close_notices_overlay_the_preview_and_leave_the_query_and_keys_visible() {
    for dirty in [false, true] {
        let (_root, mut editor) = two_files(dirty);
        editor.open_picker(Listing::Buffers);
        editor.wait_picker();
        editor.feed(Key::CtrlX);
        editor.wait_picker();
        let grid = frame_string(&mut editor, 100, 30).unwrap();
        let rows: Vec<_> = grid.lines().collect();
        assert!(rows[1].starts_with(" ❯ ▏"), "{grid}");
        assert!(rows[29].contains("BUFFERS"), "{grid}");
        if dirty {
            assert!(rows[0].ends_with("2 open  "), "{grid}");
            assert!(
                rows[28].starts_with(" ▲ docs/search.md has unsaved changes, so it stays open"),
                "{grid}"
            );
            assert!(rows[28].ends_with("enter open it, then :w  "), "{grid}");
        } else {
            assert!(rows[0].ends_with("1 open  "), "{grid}");
            assert_eq!(rows[28].trim_end(), " › closed docs/search.md");
        }
    }
}

#[test]
fn a_miss_in_buffers_offers_the_same_query_in_files() {
    let (_root, mut editor) = two_files(false);
    editor.feed_text(" bedito");
    editor.wait_picker();
    for width in [140, 48] {
        let grid = frame_string(&mut editor, width, 24).unwrap();
        let rows: Vec<_> = grid.lines().collect();
        assert!(rows[0].ends_with("0 of 2  "), "{grid}");
        assert_eq!(rows[3].trim_end(), "  no open buffer matches");
        assert_eq!(rows[5].trim_end(), "  enter  look for edito in all files");
        assert!(editor
            .prepared_view()
            .picker
            .unwrap()
            .layout
            .preview
            .is_none());
    }
    editor.feed(Key::CtrlU);
    editor.paste_bracketed("kind:fn");
    editor.wait_picker();
    let invalid = frame_string(&mut editor, 100, 24).unwrap();
    assert!(!invalid.contains("in all files"), "{invalid}");
}
