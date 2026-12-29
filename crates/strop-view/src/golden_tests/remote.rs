use super::{assert_golden, editor, frame, settle_picker, workspace, ThemeId};

#[test]
fn remote_hosts_connects_to_typed_target_without_rejected_title() {
    let root = workspace();
    let home = root.path().join("home");
    let ssh = home.join(".ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    std::fs::write(
        ssh.join("config"),
        concat!(
            "Host *\n",
            "Host *.example !blocked\n",
            "Host .dotproxy machine/.dotproxy\n",
            "Match host secret.example\n",
            "  User secret\n",
            "Host devbox\n",
            "Host staging\n",
        ),
    )
    .unwrap();
    let mut e = editor(&root, ThemeId::Copper);
    e.set_host_env(strop_engine::effect::HostEnv {
        home: Some(home),
        ..Default::default()
    });
    e.feed_text(" o");
    e.wait_io().unwrap();
    e.wait_picker();
    e.feed_text("build.example");
    e.wait_picker();
    let grid = frame(&mut e, &mut settle_picker(), (100, 30));
    let row = |y| crate::row_symbols(&grid, y).collect::<String>();
    let title = row(0);
    assert!(
        title.contains("remote host") && title.trim_end().ends_with('2'),
        "{title}"
    );
    assert!(!title.contains("endpoint"), "{title}");
    assert!(row(1).contains("❯ build.example"), "{}", row(1));
    assert!(
        row(3).contains("▌ Connect to ssh://build.example"),
        "{}",
        row(3)
    );
    assert!(row(4).contains("Add a host\u{2026}"), "{}", row(4));
    assert!(
        row(7)
            .contains("Uses your SSH config and keys. A new host asks before its key is trusted."),
        "{}",
        row(7)
    );
    let bottom = row(29);
    assert!(
        bottom.contains("REMOTE")
            && bottom.contains("enter connect")
            && bottom.contains("esc close"),
        "{bottom}"
    );
    assert_golden("remote-1-copper-100x30", &grid);
}
