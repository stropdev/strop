use super::*;

#[test]
fn files_walk_and_accept_in_the_focused_documents_selected_root() {
    let fixture = tempfile::tempdir().unwrap();
    let one = fixture.path().join("one");
    let two = fixture.path().join("two");
    std::fs::create_dir_all(one.join("nested")).unwrap();
    std::fs::create_dir_all(two.join("nested")).unwrap();
    std::fs::write(one.join("nested/one.txt"), "one\n").unwrap();
    let two_file = two.join("nested/two.txt");
    std::fs::write(&two_file, "two\n").unwrap();
    let process_cwd = std::env::current_dir().unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), one.clone());
    editor
        .select_root(strop_core::workspace::ResourceLocation::local(two.clone()))
        .unwrap();
    editor.open_fixture(&two_file).unwrap();

    editor.open_picker(strop_picker::Listing::Files);
    assert_eq!(
        editor.picker.active.as_ref().unwrap().file_root,
        Some(strop_core::workspace::ResourceLocation::local(two.clone()))
    );
    editor.paste_bracketed("two.txt");
    editor.wait_picker();
    assert_eq!(editor.picker.active.as_ref().unwrap().picker.rows.len(), 1);
    assert_eq!(editor.picker.active.as_ref().unwrap().active, None);
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    assert!(editor
        .doc(editor.current())
        .matches_target(&crate::files::FileTarget::Local(two_file)));
    assert_eq!(
        editor.world.cwd, one,
        "the editor's process-root binding is intact"
    );
    assert_eq!(std::env::current_dir().unwrap(), process_cwd);
}

#[test]
fn file_marks_belong_to_the_walk_root_not_a_namesake_in_the_cwd() {
    let fixture = tempfile::tempdir().unwrap();
    let cwd = fixture.path().join("one");
    let selected = fixture.path().join("two");
    for root in [&cwd, &selected] {
        std::fs::create_dir(root).unwrap();
        std::fs::write(root.join("shared.rs"), "shared\n").unwrap();
    }
    for file in ["last.rs", "here.rs"] {
        std::fs::write(selected.join(file), "selected\n").unwrap();
    }
    let mut editor = Editor::new_in(Buffer::from_text(""), cwd.clone());
    editor.open_fixture(&cwd.join("shared.rs")).unwrap();
    editor
        .select_root(strop_core::workspace::ResourceLocation::local(
            selected.clone(),
        ))
        .unwrap();
    editor.open_fixture(&selected.join("last.rs")).unwrap();
    editor.feed_text("A!<esc>");
    editor.open_fixture(&selected.join("here.rs")).unwrap();
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    let marks: Vec<_> = picker
        .rows
        .iter()
        .map(|row| {
            let item = &picker.items[row.item];
            (
                item.text.as_str(),
                picker.open_row(item).map(|file| (file.last, file.dirty)),
            )
        })
        .collect();
    let outside = cwd.join("shared.rs");
    assert_eq!(
        marks,
        [
            ("last.rs", Some((true, true))),
            (outside.to_str().unwrap(), Some((false, false))),
            ("shared.rs", None),
            ("here.rs", Some((false, false)))
        ]
    );
    editor.feed(Key::Down);
    editor.feed(Key::Down);
    editor.feed(Key::Alt('v'));
    editor.wait_io().unwrap();
    assert_eq!(editor.panes().len(), 2);
    assert_eq!(editor.buf().path, Some(selected.join("shared.rs")));
}

#[test]
fn selecting_another_root_cannot_retarget_an_open_files_surface() {
    let fixture = tempfile::tempdir().unwrap();
    let first = fixture.path().join("first");
    let second = fixture.path().join("second");
    let third = fixture.path().join("third");
    for root in [&first, &second, &third] {
        std::fs::create_dir_all(root).unwrap();
    }
    std::fs::write(second.join("second.txt"), "second\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), first.clone());
    editor
        .select_root(strop_core::workspace::ResourceLocation::local(
            second.clone(),
        ))
        .unwrap();
    let source = second.join("second.txt");
    editor.open_fixture(&source).unwrap();
    editor.open_picker(strop_picker::Listing::Files);
    let owner = editor
        .picker
        .active
        .as_ref()
        .unwrap()
        .active
        .clone()
        .unwrap();
    assert_eq!(owner.key.cwd, second);

    editor
        .select_root(strop_core::workspace::ResourceLocation::local(third))
        .unwrap();
    assert_eq!(
        editor.picker.active.as_ref().unwrap().file_root,
        Some(strop_core::workspace::ResourceLocation::local(
            second.clone()
        ))
    );
    assert_eq!(
        editor.picker.active.as_ref().unwrap().active.as_ref(),
        Some(&owner)
    );
    editor.wait_picker();
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert_eq!(picker.items.len(), 1);
    let item = picker.current().unwrap();
    assert_eq!(item.text, "second.txt");
    assert!(matches!(item.payload, Payload::Buffer(id) if id == editor.current()));
    assert_eq!(
        picker.extra_open(),
        0,
        "the original inventory joined the live document"
    );
}

#[test]
fn directory_browsing_uses_its_selected_parent_root_without_chdir() {
    let fixture = tempfile::tempdir().unwrap();
    let project = fixture.path().join("project");
    let nested = project.join("nested");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(nested.join("file.txt"), "contents\n").unwrap();
    let process_cwd = std::env::current_dir().unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), project.clone());
    editor.open_fixture(&nested).unwrap();
    assert!(editor.directory().is_some());
    assert_eq!(
        editor.current_workspace_root(),
        strop_core::workspace::ResourceLocation::local(project.clone())
    );

    editor.open_picker(strop_picker::Listing::Files);
    assert_eq!(
        editor.picker.active.as_ref().unwrap().file_root,
        Some(strop_core::workspace::ResourceLocation::local(
            project.clone()
        ))
    );
    assert_eq!(editor.world.cwd, project);
    assert_eq!(std::env::current_dir().unwrap(), process_cwd);
}
