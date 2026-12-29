use super::*;
use strop_core::Buffer;

fn local_fs() -> crate::editor::namespace::LocalFs {
    crate::editor::namespace::LocalFs::default()
}

fn save(editor: &Editor) {
    capture_save(editor)
        .unwrap()
        .persist(editor.files.filesystem.local().as_port())
        .unwrap();
}

#[test]
fn roundtrip_restores_buffers_and_position() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "fn a() {}\nfn b() {}\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.rs")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    e.feed_text("jl");
    e.feed_text("ix");
    e.feed(strop_core::frontend_input::Key::Esc);
    save(&e);
    let mut e2 = Editor::new(Buffer::from_text(""));
    e2.world.cwd = root.to_path_buf();
    e2.world.state_dir = Some(root.join("state"));
    assert!(restore(&mut e2).unwrap());
    assert_eq!(e2.buf().path.as_deref(), Some(root.join("a.rs").as_path()));
    assert_eq!(e2.buf().line_of(e2.head()), 1);
    assert_eq!(e2.buf().col_of(e2.head()), 1);
    assert_eq!(
        e2.buf().history().depth(),
        1,
        "dirty history must not replay against the disk version"
    );
}

#[test]
fn command_line_history_roundtrips_per_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.txt")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    e.feed_text(":2<cr>/thr<cr>:1<cr>");
    save(&e);
    let mut e2 = Editor::new(Buffer::from_text(""));
    e2.world.cwd = root.to_path_buf();
    e2.world.state_dir = Some(root.join("state"));
    assert!(restore(&mut e2).unwrap());
    let ex: Vec<_> = e2.cmdline.history.ex.iter().collect();
    let search: Vec<_> = e2.cmdline.history.search.iter().collect();
    assert_eq!(ex, ["2", "1"]);
    assert_eq!(search, ["thr"]);
    e2.feed_text(":<up><up>");
    assert_eq!(e2.cmdline.text(), ":2");
}

#[test]
fn jump_history_roundtrips_across_documents_with_index_and_view() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a_path = root.join("a.txt");
    let b_path = root.join("b.txt");
    let text = "zero\none\ntwo\nthree\nfour\n";
    std::fs::write(&a_path, text).unwrap();
    std::fs::write(&b_path, text).unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&a_path).unwrap());
    e.world.cwd = root.to_owned();
    e.world.state_dir = Some(root.join("state"));
    e.set_head(e.buf().line_start(2) + 1);
    let anchor = e.buf().line_start(2);
    let head = e.head();
    e.sels_mut().stretch_primary(anchor, head);
    let extra = e.buf().line_start(3);
    e.sels_mut()
        .set_extra_selections(vec![strop_core::selection::Selection::cursor(extra)]);
    e.view_mut().view_top = 1;
    e.view_mut().hscroll = strop_core::id::DisplayColumn::new(4);
    e.push_jump();
    let b = e
        .world
        .docs
        .try_insert(Document::new(
            crate::editor::test_support::open_buffer(&b_path).unwrap(),
        ))
        .unwrap();
    e.switch_to(b);
    e.set_head(e.buf().line_start(1));
    e.push_jump();
    e.set_head(e.buf().line_start(3));
    e.jump_back();
    let selected = e.view().jumps.position;
    save(&e);

    let mut restored = Editor::new(Buffer::from_text(""));
    restored.world.cwd = root.to_owned();
    restored.world.state_dir = Some(root.join("state"));
    assert!(restore(&mut restored).unwrap());
    assert_eq!(
        restored.current(),
        restored.view().jumps.entries[2].document
    );
    let path_of = |index: usize| {
        restored
            .doc(restored.view().jumps.entries[index].document)
            .buf()
            .path
            .clone()
    };
    assert_eq!(path_of(1).as_deref(), Some(a_path.as_path()));
    assert_eq!(path_of(2).as_deref(), Some(b_path.as_path()));
    assert_eq!(restored.view().jumps.entries.len(), 4);
    assert_eq!(restored.view().jumps.position, selected);
    restored.scroll_to_cursor(3);
    restored.jump_back();
    assert_eq!(restored.buf().path.as_deref(), Some(a_path.as_path()));
    assert_eq!(restored.head(), restored.buf().line_start(2) + 1);
    assert_eq!(
        restored.sels().primary().anchor,
        restored.buf().line_start(2)
    );
    assert_eq!(
        restored.sels().extra_heads()[0].head,
        restored.buf().line_start(3)
    );
    assert_eq!(restored.view_top(), 1);
    assert_eq!(
        restored.view().hscroll,
        strop_core::id::DisplayColumn::new(4)
    );
}

#[test]
fn changed_files_clamp_restored_jump_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "zero\none\ntwo\nthree\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&path).unwrap());
    e.world.cwd = dir.path().to_owned();
    e.set_head(e.buf().line_start(3));
    e.view_mut().view_top = 3;
    e.push_jump();
    let session = capture(&e).unwrap();
    drop(e);
    std::fs::write(&path, "x\n").unwrap();

    let mut restored = Editor::new(Buffer::from_text(""));
    restored.world.cwd = dir.path().to_owned();
    session.restore(&mut restored).unwrap();
    let record = &restored.view().jumps.entries[1];
    assert_eq!(record.offset, restored.buf().len_bytes());
    assert_eq!(record.anchor, restored.buf().len_bytes());
    assert_eq!(record.view_top, restored.buf().len_bytes());
}

#[test]
fn quit_all_persists_every_buffer_and_the_complete_jump_history() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    std::fs::write(&a, "a0\na1\n").unwrap();
    std::fs::write(&b, "b0\nb1\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&a).unwrap());
    e.world.cwd = root.to_owned();
    e.world.state_dir = Some(root.join("state"));
    e.open_fixture(&b).unwrap();
    e.feed_text("G");
    e.quit_all(false);
    e.wait_io().unwrap();

    let session = load(
        e.files.filesystem.local().as_port(),
        e.world.state_dir.as_deref(),
        &e.world.cwd,
    )
    .unwrap()
    .expect("quit-all captured a session");
    assert_eq!(session.buffers.len(), 2);
    assert!(session.buffers.iter().any(|buffer| buffer.path == a));
    assert!(session.buffers.iter().any(|buffer| buffer.path == b));
    assert!(session.jumps.entries.iter().any(|jump| jump.path == a));
    assert!(session.jumps.entries.iter().any(|jump| jump.path == b));
}

#[test]
fn empty_or_readonly_never_persist() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Editor::new(Buffer::from_text(""));
    e.world.cwd = dir.path().to_path_buf();
    e.world.state_dir = Some(dir.path().join("state"));
    save(&e);
    assert!(!dir.path().join("state").exists());
    let path = dir.path().join("a");
    std::fs::write(&path, "a").unwrap();
    let mut buf = crate::editor::test_support::open_buffer(path).unwrap();
    buf.readonly = true;
    let mut e = Editor::new(buf);
    e.world.state_dir = Some(dir.path().join("state"));
    save(&e);
    assert!(!dir.path().join("state").exists());
}

#[test]
fn undo_history_crosses_when_disk_matches() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.rs")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    e.feed_text("o// note");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text(":w\r");
    e.wait_io().unwrap();
    save(&e);
    let mut e2 = Editor::new(Buffer::from_text(""));
    e2.world.cwd = root.to_path_buf();
    e2.world.state_dir = Some(root.join("state"));
    assert!(restore(&mut e2).unwrap());
    assert!(
        e2.buf().text().to_string().contains("// note"),
        "restore starts from the saved revision"
    );
    e2.feed_text("u");
    assert_eq!(e2.buf().text().to_string(), "fn a() {}\n");
}

#[test]
fn trust_store_remembers_projects() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let root = Path::new("/tmp/proj-a");
    let fs = local_fs();
    assert!(!is_trusted(fs.as_port(), Some(&state), root).unwrap());
    trust(fs.as_port(), Some(&state), root).unwrap();
    assert!(is_trusted(fs.as_port(), Some(&state), root).unwrap());
    assert!(!is_trusted(fs.as_port(), Some(&state), Path::new("/tmp/proj-b")).unwrap());
    assert!(!is_trusted(fs.as_port(), None, root).unwrap());
}

#[test]
fn failed_restore_leaves_live_state_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a");
    std::fs::write(&path, "a").unwrap();
    let e = Editor::new(crate::editor::test_support::open_buffer(&path).unwrap());
    let mut session = capture(&e).unwrap();
    session.buffers.push(BufferState {
        path: dir.path().to_owned(),
        line: 0,
        col: 0,
        view_top: 0,
        undo: None,
        undo_hash: 0,
    });
    let mut live = Editor::new(Buffer::from_text("keep me"));
    let id = live.current();
    let generation = live.world.generation;
    assert!(session.restore(&mut live).is_err());
    assert_eq!(live.current(), id);
    assert_eq!(live.world.generation, generation);
    assert_eq!(live.buf().text().to_string(), "keep me");
}

#[test]
fn bare_string_paths_are_refused() {
    let session = serde_json::json!({"buffers": [{
        "path": "safe.rs", "line": 0, "col": 0, "view_top": 0, "undo": null
    }], "current": 0});
    assert!(serde_json::from_value::<Session>(session).is_err());
}

#[test]
fn native_paths_roundtrip_without_loss() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"\xff.rs"));
    std::fs::write(&path, "native\n").unwrap();
    std::fs::write(dir.path().join("\u{fffd}.rs"), "wrong alias\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&path).unwrap());
    e.world.cwd = dir.path().to_owned();
    e.world.state_dir = Some(dir.path().join("state"));
    let request = capture_save(&e).unwrap();
    let fs = e.files.filesystem.local().clone();
    drop(e);
    std::thread::spawn(move || request.persist(fs.as_port()))
        .join()
        .unwrap()
        .unwrap();
    let mut live = Editor::new(Buffer::from_text(""));
    live.world.cwd = dir.path().to_owned();
    live.world.state_dir = Some(dir.path().join("state"));
    assert!(restore(&mut live).unwrap());
    assert_eq!(live.buf().path.as_deref(), Some(path.as_path()));
    assert_eq!(live.buf().text().to_string(), "native\n");
    use std::os::unix::fs::PermissionsExt;
    let target = session_path(live.world.state_dir.as_deref(), &live.world.cwd).unwrap();
    assert_eq!(
        std::fs::metadata(target).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn failed_publication_preserves_previous_session_and_cleans_staging() {
    use std::io::Write;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("session.json");
    std::fs::write(&path, b"previous session").unwrap();
    let result = persistence::publish(&path, |file| {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o600);
        file.write_all(b"partial private content")?;
        Err(std::io::Error::other("injected sync failure"))
    });
    assert!(matches!(result, Err(SessionError::Io { .. })));
    assert_eq!(std::fs::read(&path).unwrap(), b"previous session");
    assert_eq!(
        std::fs::read_dir(directory.path()).unwrap().count(),
        1,
        "no abandoned private staging file"
    );
    persistence::publish(&path, |file| {
        file.write_all(b"next session")
            .and_then(|()| file.sync_all())
    })
    .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"next session");
}

#[test]
fn atomic_publication_replaces_destination_symlink_without_touching_target() {
    use std::io::Write;
    use std::os::unix::fs::{symlink, PermissionsExt};
    let directory = tempfile::tempdir().unwrap();
    let outside = directory.path().join("outside");
    let path = directory.path().join("session");
    std::fs::write(&outside, b"untouched").unwrap();
    symlink(&outside, &path).unwrap();
    persistence::publish(&path, |file| {
        assert_eq!(file.metadata()?.permissions().mode() & 0o777, 0o600);
        file.write_all(b"private session")?;
        file.sync_all()
    })
    .unwrap();
    assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    assert!(!std::fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read(&path).unwrap(), b"private session");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn a_malformed_trust_store_fails_closed() {
    // 0057 VF15: a corrupt trust store is an honest error — never a
    // silent grant, never a silent wipe-and-grant on top of it.
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let store = state.join("strop").join("trusted-projects");
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    std::fs::write(&store, b"[{\"not\": \"closed\"").unwrap();
    let root = Path::new("/tmp/proj-a");
    let fs = local_fs();
    assert!(is_trusted(fs.as_port(), Some(&state), root).is_err());
    assert!(
        trust(fs.as_port(), Some(&state), root).is_err(),
        "a grant does not silently overwrite a store it cannot read"
    );
    assert!(is_trusted(fs.as_port(), Some(&state), root).is_err());
}

#[test]
fn trust_rejects_unusable_native_paths() {
    // 0057 VF15: invalid native paths cannot manufacture a capability.
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let bad = {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(b"/tmp/nul\0byte"))
    };
    let fs = local_fs();
    assert!(trust(fs.as_port(), Some(&state), &bad).is_err());
    assert!(
        !trust(fs.as_port(), Some(&state), Path::new("/tmp/valid")).is_ok()
            || !is_trusted(fs.as_port(), Some(&state), &bad).unwrap()
    );
}

#[test]
fn cd_saves_the_session_under_the_new_root() {
    let dir = tempfile::tempdir().unwrap();
    let (one, two) = (dir.path().join("one"), dir.path().join("two"));
    std::fs::create_dir(&one).unwrap();
    std::fs::create_dir(&two).unwrap();
    std::fs::write(one.join("a.rs"), "fn a() {}\n").unwrap();
    let state = dir.path().join("state");
    let mut e = Editor::new_in(
        crate::editor::test_support::open_buffer(one.join("a.rs")).unwrap(),
        one.clone(),
    );
    e.world.state_dir = Some(state.clone());
    let old = session_path(Some(&state), &one).unwrap();
    let new = session_path(Some(&state), &two).unwrap();
    assert_eq!(capture_save(&e).unwrap().path, old);

    crate::editor::ex::change_directory(&mut e, two.clone());
    e.wait_io().unwrap();
    assert_eq!(capture_save(&e).unwrap().path, new);
    // both projects have a session on disk: the old one as it was left,
    // the new one from the moment the root moved
    assert!(old.exists());
    assert!(new.exists());
    // and a session started in the new root finds the buffer
    let mut restarted = Editor::new_in(Buffer::from_text(""), two);
    restarted.world.state_dir = Some(state);
    assert!(restore(&mut restarted).unwrap());
    assert_eq!(
        restarted.buf().path.as_deref(),
        Some(one.join("a.rs").as_path())
    );
}

/// 0108 H6: a restored buffer goes through `:e`'s guarded read — a path
/// that has since become a device is refused, never read without end.
#[test]
fn restore_refuses_a_buffer_path_that_became_a_device() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.rs")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    e.feed_text("x");
    save(&e);
    std::fs::remove_file(root.join("a.rs")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", root.join("a.rs")).unwrap();
    let mut e2 = Editor::new(Buffer::from_text(""));
    e2.world.cwd = root.to_path_buf();
    e2.world.state_dir = Some(root.join("state"));
    let error = restore(&mut e2).expect_err("a device is not restored");
    assert!(
        error
            .to_string()
            .ends_with("only regular files and directories can be opened"),
        "{error}"
    );
}

/// What a file begins with: every persisted format leads with its version.
fn front(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    text.chars().take(13).collect()
}

fn newer(path: &Path, rest: &str) -> Vec<u8> {
    let bytes = format!("{{\"version\":2,{rest}").into_bytes();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, &bytes).unwrap();
    bytes
}

fn is_newer(error: &SessionError) -> bool {
    matches!(
        error,
        SessionError::Newer {
            found: 2,
            supported: 1,
            ..
        }
    )
}

#[test]
fn a_session_file_leads_with_its_version_and_an_unversioned_one_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.txt")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    save(&e);
    let path = session_path(Some(&root.join("state")), root).unwrap();
    assert_eq!(front(&path), "{\"version\":1,");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replacen("\"version\":1,", "", 1)).unwrap();
    let fs = local_fs();
    let loaded = load(fs.as_port(), Some(&root.join("state")), root)
        .unwrap()
        .unwrap();
    assert_eq!(
        loaded.version, FORMAT,
        "version 0 migrates to the current one"
    );
}

#[test]
fn a_session_from_a_newer_strop_is_read_by_nothing_and_replaced_by_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    let state = root.join("state");
    let path = session_path(Some(&state), root).unwrap();
    let bytes = newer(
        &path,
        "\"buffers\":[],\"fields\":\"unknown to this strop\"}",
    );
    let fs = local_fs();
    assert!(is_newer(
        &load(fs.as_port(), Some(&state), root).unwrap_err()
    ));
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.txt")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(state.clone());
    assert!(is_newer(
        &capture_save(&e).unwrap().persist(fs.as_port()).unwrap_err()
    ));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "left untouched");
    let message = load(fs.as_port(), Some(&state), root)
        .unwrap_err()
        .to_string();
    assert!(message.contains("newer strop"), "{message}");
}

#[test]
fn a_session_whose_file_changed_drops_its_undo_history_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(root.join("a.rs")).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    e.feed_text("o// note");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text(":w\r");
    e.wait_io().unwrap();
    save(&e);
    std::fs::write(root.join("a.rs"), "fn a() {}\n// changed elsewhere\n").unwrap();
    let mut e2 = Editor::new(Buffer::from_text(""));
    e2.world.cwd = root.to_path_buf();
    e2.world.state_dir = Some(root.join("state"));
    assert!(restore(&mut e2).unwrap());
    assert!(
        e2.world.message.contains("undo history dropped"),
        "{}",
        e2.world.message
    );
    e2.feed_text("u");
    assert!(
        e2.buf().text().to_string().contains("changed elsewhere"),
        "nothing replays against text it was not recorded on"
    );
}

#[test]
fn the_trust_list_is_versioned_migrates_from_the_bare_list_and_refuses_a_newer_one() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let store = state.join("strop").join("trusted-projects");
    let root = Path::new("/tmp/proj-a");
    let fs = local_fs();
    trust(fs.as_port(), Some(&state), root).unwrap();
    assert_eq!(front(&store), "{\"version\":1,");
    // the list as version 0 wrote it
    let legacy = [crate::files::FileTarget::Local("/tmp/proj-b".into())];
    std::fs::write(&store, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert!(is_trusted(fs.as_port(), Some(&state), Path::new("/tmp/proj-b")).unwrap());
    trust(fs.as_port(), Some(&state), root).unwrap();
    assert_eq!(front(&store), "{\"version\":1,");
    assert!(is_trusted(fs.as_port(), Some(&state), Path::new("/tmp/proj-b")).unwrap());
    assert!(is_trusted(fs.as_port(), Some(&state), root).unwrap());
    let bytes = newer(&store, "\"projects\":[]}");
    assert!(is_newer(
        &is_trusted(fs.as_port(), Some(&state), root).unwrap_err()
    ));
    assert!(is_newer(
        &trust(fs.as_port(), Some(&state), root).unwrap_err()
    ));
    assert_eq!(std::fs::read(&store).unwrap(), bytes, "left untouched");
}

#[test]
fn recent_files_are_versioned_and_a_newer_file_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let cwd = dir.path().join("project");
    let path = recent::path(Some(&state), &cwd).unwrap();
    let mut files = crate::editor::RecentFiles::default();
    files.visit("src/main.rs");
    let fs = local_fs();
    recent::store(fs.as_port(), &path, &files).unwrap();
    assert_eq!(front(&path), "{\"version\":1,");
    assert_eq!(
        recent::load(fs.as_port(), Some(&state), &cwd).unwrap(),
        files
    );
    // the record as version 0 wrote it
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replacen("\"version\":1,", "", 1)).unwrap();
    assert_eq!(
        recent::load(fs.as_port(), Some(&state), &cwd).unwrap(),
        files
    );
    let bytes = newer(&path, "\"clock\":0,\"entries\":[]}");
    assert!(is_newer(
        &recent::load(fs.as_port(), Some(&state), &cwd).unwrap_err()
    ));
    assert!(is_newer(
        &recent::store(fs.as_port(), &path, &files).unwrap_err()
    ));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "left untouched");
}

#[test]
fn remembered_remotes_are_versioned_and_a_newer_file_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let path = base.join("strop/remote-destinations.json");
    let home = strop_core::workspace::RemoteFile::parse("ssh://me@example.org/home/me").unwrap();
    let fs = local_fs();
    remotes::remember(fs.as_port(), base, home.clone()).unwrap();
    assert_eq!(front(&path), "{\"version\":1,");
    assert_eq!(
        remotes::load(fs.as_port(), base).unwrap(),
        std::slice::from_ref(&home)
    );
    // the list as version 0 wrote it
    std::fs::write(
        &path,
        serde_json::to_vec(&std::slice::from_ref(&home)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        remotes::load(fs.as_port(), base).unwrap(),
        std::slice::from_ref(&home)
    );
    let bytes = newer(&path, "\"destinations\":[]}");
    assert!(is_newer(&remotes::load(fs.as_port(), base).unwrap_err()));
    assert!(is_newer(
        &remotes::remember(fs.as_port(), base, home).unwrap_err()
    ));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "left untouched");
}

#[test]
fn hidden_buffer_place_survives_a_session_and_clamps_to_changed_disk_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let a = root.join("alpha");
    let b = root.join("beta");
    std::fs::write(&a, "first\nsecond\nthird\nfourth\n").unwrap();
    std::fs::write(&b, "other\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&a).unwrap());
    e.world.cwd = root.to_owned();
    e.world.state_dir = Some(root.join("state"));
    e.feed_text("4Glll");
    e.view_mut().view_top = 2;
    let other = e
        .world
        .docs
        .try_insert(Document::new(
            crate::editor::test_support::open_buffer(&b).unwrap(),
        ))
        .unwrap();
    e.switch_to(other);
    save(&e);
    for (text, line, col, top) in [(None, 3, 3, 2), (Some("界\n"), 0, 0, 0)] {
        if let Some(text) = text {
            std::fs::write(&a, text).unwrap();
        }
        let mut restored = Editor::new(Buffer::from_text(""));
        restored.world.cwd = root.to_owned();
        restored.world.state_dir = e.world.state_dir.clone();
        assert!(restore(&mut restored).unwrap());
        assert_eq!(restored.buf().path.as_ref(), Some(&b));
        restored.feed_text("<c-^>");
        assert_eq!(restored.buf().path.as_ref(), Some(&a));
        assert_eq!(restored.buf().line_of(restored.head()), line);
        assert_eq!(restored.buf().col_of(restored.head()), col);
        assert_eq!(restored.view_top(), top);
    }
}

#[test]
fn old_session_without_revision_timestamps_loads_cleanly_with_none() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("a.rs");
    std::fs::write(&file, "fn a() {}\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&file).unwrap());
    e.world.cwd = root.to_path_buf();
    e.world.state_dir = Some(root.join("state"));
    let mut tick = e.tape().now();
    tick.unix_seconds = 1_700_000_500;
    e.tape().set_tick(tick).unwrap();
    e.feed_text("o// note");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text(":w\r");
    e.wait_io().unwrap();
    save(&e);

    // Strip `at` from persisted revisions to match a pre-#1067 session file.
    let path = session_path(e.world.state_dir.as_deref(), root).unwrap();
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for rev in json["buffers"][0]["undo"]["revisions"]
        .as_array_mut()
        .unwrap()
    {
        rev.as_object_mut().unwrap().remove("at");
    }
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();

    let mut restored = Editor::new(Buffer::from_text(""));
    restored.world.cwd = root.to_path_buf();
    restored.world.state_dir = Some(root.join("state"));
    assert!(restore(&mut restored).unwrap());
    let rows = restored.buf().history().tree_rows(restored.buf().text());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].at, None);
    // Browser shows distance only, with no timestamp separator
    restored.feed_text(" u");
    assert!(!restored.buf().line_text(0).contains('·'));
    restored.feed_text("qu");
    assert_eq!(restored.buf().text().to_string(), "fn a() {}\n");
}

#[test]
fn undo_hash_does_not_depend_on_revision_timestamps() {
    let capture_at = |unix_seconds: i64| -> (u64, Option<u64>) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.rs");
        std::fs::write(&file, "fn a() {}\n").unwrap();
        let mut e = Editor::new(crate::editor::test_support::open_buffer(&file).unwrap());
        e.world.cwd = dir.path().to_path_buf();
        let mut tick = e.tape().now();
        tick.unix_seconds = unix_seconds;
        e.tape().set_tick(tick).unwrap();
        e.feed_text("o// note");
        e.feed(strop_core::frontend_input::Key::Esc);
        let mut session = capture(&e).unwrap();
        session.finish_capture();
        let at = session.buffers[0]
            .undo
            .as_ref()
            .unwrap()
            .tree_rows(e.buf().text())[0]
            .at;
        (session.buffers[0].undo_hash, at)
    };
    let (hash_a, at_a) = capture_at(1_700_000_100);
    let (hash_b, at_b) = capture_at(1_700_999_999);
    assert_eq!(at_a, Some(1_700_000_100));
    assert_eq!(at_b, Some(1_700_999_999));
    assert_eq!(hash_a, hash_b, "undo_hash must cover buffer text only");
}
