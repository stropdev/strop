use crate::editor::test_support::remote::{document, snapshot_editor as editor};

#[test]
fn workspace_picker_selects_the_exact_remote_project_root() {
    let mut e = editor("remote\n");
    e.open_remote_picker();
    let root = e
        .picker
        .active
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
    assert!(e.world.workspaces.resolve(&root).is_some());
    assert_eq!(e.world.message, "project root selected");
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
    e.git.blame_gutters.insert(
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
    let other = e.world.docs.try_insert(document("uvwxyz\n")).unwrap();
    assert!(e.blame_gutter_for(full).is_some());
    assert!(e.blame_gutter_for(other).is_none());
}

fn remote_hosts_fixture() -> (tempfile::TempDir, crate::editor::Editor) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let ssh = home.join(".ssh");
    let conf_d = ssh.join("conf.d");
    std::fs::create_dir_all(&conf_d).unwrap();
    std::fs::write(
        conf_d.join("20-systemd-ssh-proxy.conf"),
        concat!(
            "Host .dotproxy machine/.dotproxy\n",
            "  ProxyCommand /usr/lib/systemd/systemd-ssh-proxy unix/run/ssh-unix-local/socket %p\n",
            "Host unix/* unix%* vsock/*\n",
            "  User root\n",
        ),
    )
    .unwrap();
    std::fs::write(
        ssh.join("config"),
        concat!(
            "Include conf.d/*.conf\n",
            "Host *\n",
            "  User ignored-default\n",
            "Host *.example !blocked\n",
            "Match host secret.example\n",
            "  User secret\n",
            "Host -flag\n",
            "Host devbox\n",
            "Host alpha\n",
            "  User bob\n",
            "  Port 2222\n",
        ),
    )
    .unwrap();
    let mut e = crate::editor::Editor::new_in(
        strop_core::Buffer::from_text("x\n"),
        dir.path().to_path_buf(),
    );
    e.set_host_env(crate::effect::HostEnv {
        home: Some(home),
        ..Default::default()
    });
    e.set_remote_port(
        strop_remote::RemoteClient::new(None, &strop_host::cap::mint_host_caps()).into_port(),
    );
    (dir, e)
}

#[test]
fn remote_picker_filters_patterns_hides_rejections_and_reports_them_in_explain() {
    let (_dir, mut e) = remote_hosts_fixture();
    e.open_remote_picker();
    e.wait_io().unwrap();
    e.wait_picker();

    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(
        picker.error, None,
        "rejected SSH config entries must never become the picker title/error"
    );
    let rows: Vec<&str> = picker
        .rows
        .iter()
        .map(|row| picker.items[row.item].text.as_str())
        .collect();
    assert!(
        rows.iter().any(|row| row.starts_with("ssh://devbox/")),
        "configured devbox must appear: {rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.starts_with("ssh://bob@alpha:2222/")),
        "configured alpha with user and port must appear: {rows:?}"
    );
    assert_eq!(rows.last().copied(), Some("Add a host\u{2026}"));
    for forbidden in [
        "Connect to ",
        ".dotproxy",
        "machine/",
        "-flag",
        "*.example",
        "!blocked",
        "secret",
        "root@",
        "ignored-default@",
    ] {
        assert!(
            !rows.iter().any(|row| row.contains(forbidden)),
            "empty query must not list {forbidden:?}: {rows:?}"
        );
    }

    e.close_picker();
    e.open_explain();
    let explain = e.buf().text().to_string();
    assert!(explain.contains("[remote hosts]"), "{explain}");
    assert!(explain.contains("rejected"), "{explain}");
    for expected in [".dotproxy", "machine/.dotproxy", "-flag"] {
        assert!(
            explain.contains(expected),
            ":explain must report rejected entry {expected:?}:\n{explain}"
        );
    }
}

#[test]
fn remote_picker_connects_to_typed_target_without_duplicating_configured_hosts() {
    let (_dir, mut e) = remote_hosts_fixture();
    e.open_remote_picker();
    e.wait_io().unwrap();
    e.wait_picker();

    // Typing a new host puts `Connect to ssh://<host>` first.
    e.feed_text("build.example");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(picker.error, None);
    let rows: Vec<&str> = picker
        .rows
        .iter()
        .map(|row| picker.items[row.item].text.as_str())
        .collect();
    assert_eq!(
        rows,
        ["Connect to ssh://build.example", "Add a host\u{2026}"]
    );
    assert!(matches!(
        &picker.current().unwrap().payload,
        strop_picker::Payload::RemoteConnect(Some(loc)) if loc.to_string() == "ssh://build.example/"
    ));

    // Clear and type a configured host: no duplicate synthetic row.
    e.feed(strop_core::frontend_input::Key::CtrlU);
    e.feed_text("devbox");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    let rows: Vec<&str> = picker
        .rows
        .iter()
        .map(|row| picker.items[row.item].text.as_str())
        .collect();
    assert!(
        !rows.iter().any(|row| row.starts_with("Connect to ")),
        "configured host must not duplicate: {rows:?}"
    );
    assert!(rows[0].starts_with("ssh://devbox/"), "{rows:?}");

    // Typing a configured alias that has User/Port in config also avoids duplicating.
    e.feed(strop_core::frontend_input::Key::CtrlU);
    e.feed_text("alpha");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    let rows: Vec<&str> = picker
        .rows
        .iter()
        .map(|row| picker.items[row.item].text.as_str())
        .collect();
    assert!(
        !rows.iter().any(|row| row.starts_with("Connect to ")),
        "configured alias must not duplicate: {rows:?}"
    );
    assert!(rows[0].starts_with("ssh://bob@alpha:2222/"), "{rows:?}");

    // Typing user and port works cleanly and connects directly on Enter.
    e.feed(strop_core::frontend_input::Key::CtrlU);
    e.feed_text("alice@build.example:2222");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(
        picker.current().map(|item| item.text.as_str()),
        Some("Connect to ssh://alice@build.example:2222")
    );

    // Full ssh:// URL with path also works.
    e.feed(strop_core::frontend_input::Key::CtrlU);
    e.feed_text("ssh://alice@build.example:2222/var/log/app.log");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(
        picker.current().map(|item| item.text.as_str()),
        Some("Connect to ssh://alice@build.example:2222/var/log/app.log")
    );

    // Clearing returns to configured hosts only (no synthetic row).
    e.feed(strop_core::frontend_input::Key::CtrlU);
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert!(
        !picker
            .rows
            .iter()
            .any(|row| picker.items[row.item].text.starts_with("Connect to ")),
        "empty query must drop synthetic row"
    );

    // Type a new host and press Enter: connects directly (intercepted by fixture tape).
    e.feed_text("build.example");
    e.wait_picker();
    e.world.tape = std::rc::Rc::new(strop_core::trace::replay::Tape::fixture(|_, _| {
        Ok(serde_json::Value::Null)
    }));
    e.feed(strop_core::frontend_input::Key::Enter);
    assert!(
        !e.picker_open(),
        "Enter closes the picker and starts connecting"
    );
    let ticket = crate::editor::test_support::remote::ticket(&e);
    assert_eq!(
        ticket.key.path,
        crate::files::FileTarget::Remote(
            strop_core::workspace::RemoteLocation::parse("ssh://build.example/").unwrap()
        )
    );
    assert!(matches!(
        ticket.key.intent,
        crate::editor::io::OpenIntent::RemoteDestination
    ));
}
