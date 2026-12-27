use crate::editor::test_support::remote::{document, snapshot_editor as editor};

#[test]
fn workspace_picker_selects_the_exact_remote_project_root() {
    let mut e = editor("remote\n");
    e.open_remote_picker();
    let root = e
        .picker
        .as_ref()
        .unwrap()
        .picker
        .items
        .iter()
        .find_map(|item| match &item.payload {
            strop_picker::Payload::WorkspaceRoot(root) => Some(root.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(root.path, std::path::Path::new("/repo"));
    e.accept_picker(
        strop_picker::Payload::WorkspaceRoot(root.clone()),
        None,
        crate::editor::io::OpenDestination::Current,
    );
    assert!(e.workspaces.resolve(&root).is_some());
    assert_eq!(e.message, "project root selected");
}

#[test]
fn refresh_clamps_the_column_within_the_original_line() {
    let mut e = editor("abcdefgh\nsecond\nthird\n");
    let id = e.current();
    e.set_head(6);
    e.publish_source_snapshot(id, document("x\nsecond\nthird\n"))
        .unwrap();
    assert_eq!(e.buf().line_of(e.head()), 0);
    assert_eq!(e.head(), 0);
}

#[test]
fn same_path_snapshots_never_share_cached_gutters() {
    let mut e = editor("abcdef\n");
    let full = e.current();
    e.blame_gutters.insert(
        full,
        crate::editor::BlameGutter {
            lines: vec![strop_git::memory::BlameLine {
                sha: "1234".into(),
                author: "first snapshot".into(),
                age: "1d".into(),
                ts: 1,
            }],
            revision: e.buf().revision(),
            request: None,
        },
    );
    // Same path, line count and buffer revision still do not make two
    // captured contents the same document.
    let other = e.docs.try_insert(document("uvwxyz\n")).unwrap();
    assert!(e.blame_gutter_for(full).is_some());
    assert!(e.blame_gutter_for(other).is_none());
}
