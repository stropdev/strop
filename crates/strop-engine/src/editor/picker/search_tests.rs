use super::*;
use strop_core::{frontend_input::Key, Buffer};
use strop_picker::PickerMsg;

fn fixture() -> (tempfile::TempDir, Editor) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("a.txt"), "needle needle\nsecond needle\n").unwrap();
    std::fs::write(root.path().join("b.txt"), "needle other\n").unwrap();
    let editor = Editor::new_in(Buffer::from_text("origin\n"), root.path().to_path_buf());
    (root, editor)
}

#[test]
fn toggling_a_live_query_keeps_its_producer_and_parked_editors() {
    let (_root, mut editor) = fixture();
    editor.open_search(false);
    editor.paste_bracketed("needle");
    let owner = editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .active
        .clone()
        .unwrap();
    editor.feed(Key::CtrlT);
    editor.paste_bracketed("literal $1");
    editor.feed(Key::Left);
    editor.feed(Key::Alt('n'));
    editor.feed(Key::CtrlT);
    editor.feed(Key::CtrlT);
    let glue = editor.picker.active.as_ref().unwrap();
    assert_eq!(
        glue.active.as_ref(),
        Some(&owner),
        "presentation never restarts a producer"
    );
    assert_eq!(glue.picker.inputs.search.text(), "needle");
    assert_eq!(glue.picker.inputs.replace.text(), "literal $1");
    assert_eq!(glue.picker.inputs.replace.cursor(), 9);
    assert!(glue.picker.inputs.replace.normal);
    editor.wait_picker();
    assert_eq!(
        editor
            .picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .accepted()
            .count(),
        4
    );
}

#[test]
fn find_enter_opens_sources_in_both_presentations_and_resume_keeps_scope() {
    for replacement in [false, true] {
        let (root, mut editor) = fixture();
        editor.open_search(replacement);
        editor.paste_bracketed("needle");
        editor.wait_picker();
        editor.feed(Key::Down);
        editor.feed(Key::CtrlX);
        let chosen = editor
            .picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .current()
            .unwrap()
            .payload
            .clone();
        let Payload::Grep {
            location: path,
            line,
            col,
            ..
        } = chosen
        else {
            panic!("source hit")
        };
        editor.feed(Key::Enter);
        editor.wait_io().unwrap();
        assert!(!editor.picker_open());
        assert!(editor
            .doc(editor.current())
            .matches_target(&crate::files::FileTarget::from_location(&path).unwrap()));
        assert_eq!(editor.head(), editor.buf().line_start(line - 1) + col - 1);
        assert!(!editor.buf().is_dirty());
        let unrelated = tempfile::tempdir().unwrap();
        editor.world.cwd = unrelated.path().to_path_buf();
        editor.open_search(false);
        editor.wait_picker();
        assert_eq!(editor.search_scope().unwrap().root.path, root.path());
        let picker = &editor.picker.active.as_ref().unwrap().picker;
        assert_eq!(picker.inputs.search.text(), "needle");
        let Payload::Grep {
            location: current_path,
            line: current_line,
            col: current_col,
            ..
        } = &picker.current().unwrap().payload
        else {
            panic!("retained source hit")
        };
        assert_eq!(
            (current_path, *current_line, *current_col),
            (&path, line, col)
        );
        assert_eq!(picker.excluded_count(), 1);
        assert_eq!(picker.inputs.replacement_visible, replacement);
    }
}

#[test]
fn reopening_search_restores_both_row_witnesses_in_tree_order() {
    let (root, mut editor) = fixture();
    // The dirty b.txt overlay is delivered before disk hits but ranked last.
    editor.open_fixture(&root.path().join("b.txt")).unwrap();
    editor.feed_text("Iunsaved <esc>");
    editor.open_search(false);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    editor.feed(Key::Down);
    editor.feed(Key::Down);
    let picker = &mut editor.picker.active.as_mut().unwrap().picker;
    picker.scroll_top = 1;
    let witnesses = |picker: &Picker| {
        [picker.selected, picker.scroll_top].map(|row| {
            let item = picker.items.get(picker.rows[row].item).unwrap();
            let Payload::Grep {
                location,
                line,
                col,
                ..
            } = &item.payload
            else {
                panic!("expected search hit")
            };
            (location.clone(), *line, *col)
        })
    };
    let saved = witnesses(picker);
    assert_ne!(saved[0], saved[1]);
    editor.close_picker();
    // Neither saved row number is valid on reopen, either.
    std::fs::write(root.path().join("0.txt"), "needle\n").unwrap();
    editor.open_search(false);
    editor.wait_picker();
    assert_eq!(
        witnesses(&editor.picker.active.as_ref().unwrap().picker),
        saved
    );
}

#[test]
fn included_same_line_matches_drive_both_collect_and_review() {
    let (root, mut editor) = fixture();
    editor.open_search(false);
    editor.paste_bracketed("path:a.txt needle");
    editor.wait_picker();
    editor.feed(Key::CtrlX); // first match only, not its same-line sibling
    editor.feed(Key::CtrlD); // whole file masks the row decision
    editor.feed(Key::CtrlO);
    assert!(editor.picker_open());
    assert!(editor.collect.collections.is_empty());
    editor.feed(Key::CtrlT);
    editor.paste_bracketed("new");
    editor.feed(Key::Enter);
    assert!(editor.picker_open());
    assert!(!editor.io_pending());
    editor.feed(Key::CtrlD); // restoring file retains the first-match exclusion
    assert_eq!(
        editor
            .picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .accepted()
            .count(),
        2
    );
    editor.feed(Key::CtrlT); // collecting with replacement hidden sees the same workset
    editor.feed(Key::CtrlO);
    editor.wait_io().unwrap();
    assert_eq!(editor.collection_hits(editor.current()).len(), 2);
    editor.open_search(true);
    editor.wait_picker();
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    editor.review_apply_pub();
    let source = editor
        .world
        .docs
        .iter()
        .find(|(_, doc)| doc.buf().path.as_deref() == Some(root.path().join("a.txt").as_path()))
        .unwrap()
        .1;
    assert_eq!(source.buf().text(), "needle new\nsecond new\n");
    // Applying a review writes its files on a worker; the file is the
    // buffer's text once that write has landed, and not before.
    editor.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(root.path().join("a.txt")).unwrap(),
        "needle new\nsecond new\n"
    );
}

#[test]
fn replacement_review_counts_only_the_spans_in_its_diff() {
    let (root, mut editor) = fixture();
    let path = root.path().join("case.txt");
    std::fs::write(&path, "Needle needle here\n").unwrap();
    editor.open_search(true);
    editor.paste_bracketed("Needle NOT nomatch");
    editor.wait_picker();
    // Review must count the accepted edit even if a provider delivers a
    // foreign span. Do not let exact Search producers mask a review bug.
    editor.picker_items_fixture(vec![Item {
        badge: None,
        text: "case.txt:1 · Needle needle here".into(),
        payload: Payload::Grep {
            location: strop_core::workspace::ResourceLocation::local(path),
            line: 1,
            col: 8,
            match_len: 6,
            line_text: "Needle needle here".into(),
        },
        facts: Default::default(),
    }]);
    editor.feed(Key::Tab);
    editor.paste_bracketed("X");
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    let review = editor.buf().text().to_string();
    assert!(matches!(
        editor.review_row(editor.current(), 0),
        Some(crate::editor::ReviewRow::SearchHeading {
            title: crate::view::rows::review::SearchTitle::Plan {
                included: 1,
                files: 1,
                ..
            },
            ..
        })
    ));
    assert!(review.lines().any(|line| line == "+X needle here"));
}

#[test]
fn refreshed_source_witness_does_not_transfer_an_exclusion_to_new_text() {
    let (root, mut editor) = fixture();
    editor.open_search(false);
    editor.paste_bracketed("path:a.txt needle");
    editor.wait_picker();
    editor.feed(Key::CtrlX);
    editor.close_picker();
    std::fs::write(root.path().join("a.txt"), "needle CHANGED\nsecond needle\n").unwrap();
    editor.open_search(false);
    editor.wait_picker();
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert_eq!(picker.accepted().count(), 2);
    assert_eq!(picker.excluded_count(), 0);
    assert!(picker.warning.is_some());
}

#[test]
fn obsolete_review_completion_cannot_publish_after_search_reentry() {
    let (_root, mut editor) = fixture();
    editor.open_search(true);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed("new");
    editor.feed(Key::Enter);
    let completed = editor
        .scheduler
        .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
            matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_review())
        })
        .unwrap();
    editor.open_search(false);
    editor.handle_delivery(completed);
    editor.wait_picker();
    assert!(editor.picker_open());
    assert!(editor
        .world
        .docs
        .iter()
        .all(|(_, doc)| doc.buf().name.as_deref() != Some("review: replace")));
    editor.review_apply_pub();
    assert!(editor
        .world
        .docs
        .iter()
        .all(|(_, doc)| !doc.buf().is_dirty()));
}

#[test]
fn late_review_does_not_steal_typing_and_stale_collect_refuses() {
    let (root, mut editor) = fixture();
    let origin = editor.current();
    editor.open_search(true);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed("new");
    editor.feed(Key::Enter);
    editor.feed_text("Ityping <esc>");
    editor.wait_io().unwrap();
    assert_eq!(editor.current(), origin);
    assert_eq!(editor.buf().text(), "typing origin\n");
    assert!(editor
        .world
        .docs
        .iter()
        .any(|(_, doc)| doc.buf().name.as_deref() == Some("review: replace")));
    editor.review_cancel_pub();
    editor.wait_picker();
    editor.close_picker();
    // A fresh unopened-only query followed by a changed source must not collect old coordinates.
    let mut editor = Editor::new_in(Buffer::from_text("origin\n"), root.path().to_path_buf());
    editor.open_search(false);
    editor.paste_bracketed("path:b.txt needle");
    editor.wait_picker();
    std::fs::write(root.path().join("b.txt"), "not the old match\n").unwrap();
    editor.feed(Key::CtrlO);
    editor.wait_io().unwrap();
    assert!(editor.collect.collections.is_empty());
    assert_eq!(editor.buf().text(), "origin\n");
}

#[test]
fn stale_open_cannot_retire_the_original_pristine_scratch() {
    let (root, _) = fixture();
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    let origin = editor.current();
    editor.open_search(false);
    editor.paste_bracketed("path:b.txt needle");
    editor.wait_picker();
    std::fs::write(root.path().join("b.txt"), "changed\n").unwrap();
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    assert_eq!(editor.current(), origin);
    assert_eq!(editor.world.docs.len(), 1);
    assert_eq!(editor.buf().text(), "");
    assert!(!editor.world.message.is_empty());
}

#[test]
fn live_preview_witness_cache_rechecks_each_source_revision() {
    let (root, mut editor) = fixture();
    let source = editor.open_fixture(&root.path().join("b.txt")).unwrap();
    editor.open_search(false);
    editor.paste_bracketed("path:b.txt needle");
    editor.wait_picker();
    let preview = PreviewSource::Buffer(source);
    assert!(editor.picker_preview_range(&preview).unwrap().is_some());
    editor.replace_system(source, "changed\n").unwrap();
    assert!(editor.picker_preview_range(&preview).is_err());
    editor.replace_system(source, "needle other\n").unwrap();
    assert!(editor.picker_preview_range(&preview).unwrap().is_some());
}

#[test]
fn canonical_aliases_prepare_only_one_edit_plan_for_the_source() {
    let (root, mut editor) = fixture();
    editor.open_search(true);
    editor.paste_bracketed("path:a.txt needle");
    editor.wait_picker();
    std::os::unix::fs::symlink(root.path().join("a.txt"), root.path().join("alias.txt")).unwrap();
    editor.picker_items_fixture(vec![Item {
        badge: None,
        text: "alias".into(),
        payload: Payload::Grep {
            location: strop_core::workspace::ResourceLocation::local(root.path().join("alias.txt")),
            line: 1,
            col: 1,
            match_len: 6,
            line_text: "needle needle".into(),
        },
        facts: Default::default(),
    }]);
    editor.feed(Key::Tab);
    editor.paste_bracketed("new");
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    editor.review_apply_pub();
    let source = editor
        .world
        .docs
        .iter()
        .find(|(_, doc)| doc.buf().path.as_deref() == Some(root.path().join("a.txt").as_path()))
        .unwrap()
        .1;
    assert_eq!(source.buf().text(), "new new\nsecond new\n");
}

#[test]
fn save_as_cannot_retarget_a_prepared_search_plan() {
    let (root, mut editor) = fixture();
    let source = editor.open_fixture(&root.path().join("b.txt")).unwrap();
    editor.open_search(true);
    editor.paste_bracketed("path:b.txt needle");
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed("new");
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    editor.switch_to(source);
    let renamed = root.path().join("renamed.txt");
    editor.request_save(Some(renamed.clone()), false, false);
    editor.wait_io().unwrap();
    editor.review_apply_pub();
    assert_eq!(editor.doc(source).buf().text(), "needle other\n");
    assert_eq!(std::fs::read_to_string(renamed).unwrap(), "needle other\n");
    assert_eq!(
        std::fs::read_to_string(root.path().join("b.txt")).unwrap(),
        "needle other\n"
    );
}

#[test]
fn dirty_source_identity_survives_cwd_and_relative_display_spelling() {
    let (root, mut editor) = fixture();
    let source = editor.open_fixture(&root.path().join("a.txt")).unwrap();
    editor.feed_text("Iunsaved <esc>");
    editor.doc_mut(source).test_buf_mut().path = Some("a.txt".into());
    editor.open_search(false);
    editor.paste_bracketed("unsaved");
    editor.wait_picker();
    assert_eq!(
        editor
            .picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .accepted()
            .count(),
        1
    );
    editor.close_picker();
    let other = tempfile::tempdir().unwrap();
    editor.world.cwd = other.path().to_path_buf();
    editor.open_search(false);
    editor.wait_picker();
    let hit = &editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .picker
        .current()
        .unwrap()
        .payload;
    assert!(matches!(hit, Payload::Grep { line_text, .. } if line_text.starts_with("unsaved ")));
}

#[test]
fn search_defaults_to_the_focused_documents_selected_root_not_cwd() {
    let fixture = tempfile::tempdir().unwrap();
    let one = fixture.path().join("one");
    let two = fixture.path().join("two");
    std::fs::create_dir_all(&one).unwrap();
    std::fs::create_dir_all(two.join("nested")).unwrap();
    std::fs::write(one.join("one.txt"), "needle one\n").unwrap();
    let source = two.join("nested/two.txt");
    std::fs::write(&source, "needle two\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), one.clone());
    editor
        .select_root(strop_core::workspace::ResourceLocation::local(two.clone()))
        .unwrap();
    editor.open_fixture(&source).unwrap();

    editor.open_search(false);
    assert_eq!(editor.search_scope().unwrap().root.path, two);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    let items = &editor.picker.active.as_ref().unwrap().picker.items;
    assert_eq!(items.len(), 1);
    assert!(matches!(
        &items[0].payload,
        Payload::Grep { location, .. } if location.path == source
    ));
    assert_eq!(editor.world.cwd, one);
}

#[test]
fn remote_search_reentry_keeps_root_and_explicit_scope_stays_authoritative() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://dev@example.com").unwrap();
    let first =
        strop_core::workspace::ResourceLocation::remote(endpoint.clone(), "/srv/app".into());
    let second = strop_core::workspace::ResourceLocation::remote(endpoint, "/other/app".into());
    let mut editor = Editor::new(Buffer::from_text(""));
    editor.select_root(first.clone()).unwrap();
    editor.select_root(second.clone()).unwrap();

    // Empty queries never launch a remote job; this exercises captured scope
    // and labels without requiring worker admission.
    editor.open_search_in(
        SearchScope {
            root: first.clone(),
        },
        false,
    );
    assert_eq!(editor.search_scope().unwrap().root, first);
    assert!(editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .field_query
        .status_row()
        .contains("ssh://dev@example.com/srv/app"));
    editor.close_picker();
    editor.open_search(false);
    assert_eq!(
        editor.search_scope().unwrap().root,
        first,
        "ordinary re-entry resumes the retained investigation"
    );

    editor.open_search_in(
        SearchScope {
            root: second.clone(),
        },
        false,
    );
    assert_eq!(editor.search_scope().unwrap().root, second);
    assert!(editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .field_query
        .status_row()
        .contains("ssh://dev@example.com/other/app"));
}

#[test]
fn stale_search_results_cannot_publish_after_disconnect_and_new_query() {
    let (root, mut editor) = fixture();
    editor.open_search(false);
    editor.paste_bracketed("needle");
    let stale = editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .active
        .clone()
        .unwrap();
    let workspace = editor
        .world
        .workspaces
        .resolve(&strop_core::workspace::ResourceLocation::local(
            root.path().to_path_buf(),
        ))
        .unwrap()
        .0;
    editor
        .world
        .workspaces
        .note_disconnect(&strop_core::workspace::Filesystem::Local);
    assert_eq!(
        editor.world.workspaces.get(workspace).unwrap().incarnation,
        1
    );
    assert_eq!(
        editor
            .select_root(strop_core::workspace::ResourceLocation::local(
                root.path().to_path_buf(),
            ))
            .unwrap(),
        workspace
    );

    editor.paste_bracketed("second");
    let live = editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .active
        .clone()
        .unwrap();
    assert_ne!(live, stale);
    editor.wait_picker();
    let item_count = editor.picker.active.as_ref().unwrap().picker.items.len();
    editor.handle_picker_event(PickerEvent {
        ticket: stale,
        msg: PickerMsg::Items(
            vec![Item {
                badge: None,
                text: "a.txt:1 · STALE".into(),
                payload: Payload::Grep {
                    location: strop_core::workspace::ResourceLocation::local(
                        root.path().join("a.txt"),
                    ),
                    line: 1,
                    col: 1,
                    match_len: 5,
                    line_text: "STALE".into(),
                },
                facts: Default::default(),
            }]
            .into(),
        ),
    });
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert_eq!(picker.items.len(), item_count);
    assert!(!picker.items.iter().any(|item| item.text.contains("STALE")));
}

/// 0097 §3.1: Ctrl-O ahead of the search waits for it, as Enter does, and
/// then collects everything it found.
#[test]
fn ctrl_o_before_the_search_finishes_collects_when_it_does() {
    let (_root, mut editor) = fixture();
    editor.open_search(false);
    editor.paste_bracketed("needle");
    editor.feed(Key::CtrlO);
    assert!(editor.picker_open(), "the list is not complete yet");
    assert!(editor.collect.collections.is_empty());
    assert_eq!(
        editor.world.message,
        "collecting when the list is complete…"
    );
    editor.wait_picker();
    editor.wait_io().unwrap();
    assert!(!editor.picker_open());
    assert_eq!(editor.collection_hits(editor.current()).len(), 4);
    assert_eq!(
        editor.buf().name.as_deref(),
        Some("collection: search needle")
    );
}

/// Any other key takes the request back: the list stays a list.
#[test]
fn a_key_after_an_early_ctrl_o_takes_it_back() {
    let (_root, mut editor) = fixture();
    editor.open_search(false);
    editor.paste_bracketed("needle");
    editor.feed(Key::CtrlO);
    editor.feed(Key::Down);
    editor.wait_picker();
    assert!(editor.picker_open());
    assert!(editor.collect.collections.is_empty());
}

#[test]
fn a_finished_review_preparation_leaves_nothing_in_the_ticket_table() {
    let (_root, mut editor) = fixture();
    editor.open_search(true);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed("new");
    editor.feed(Key::Enter);
    let request = editor
        .collect
        .review
        .preparing
        .as_ref()
        .expect("a preparation was admitted")
        .ticket
        .request;
    assert!(editor.scheduler.table.is_open(request));
    editor.wait_io().unwrap();
    assert!(!editor.scheduler.table.is_open(request));
    assert!(!editor.scheduler.handles.contains_key(&request));
}
