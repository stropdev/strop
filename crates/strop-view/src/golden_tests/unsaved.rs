use super::{assert_golden, each, editor, frame, settle_analysis, workspace, ThemeId};

#[test]
fn quit_warnings_show_the_real_dirty_owners() {
    let root = workspace();
    let mut e = editor(&root, ThemeId::Copper);
    e.feed_text("x:q<cr>");
    let grid = frame(&mut e, &mut settle_analysis(), (100, 10));
    assert_golden("quit-warning-copper-100x10", &grid);
    for path in ["README.md", "docs/remote.md", "src/render/mod.rs"] {
        e.feed_text(&format!(":e {path}<cr>"));
        e.wait_io().unwrap();
        e.feed_text("x");
    }
    e.feed_text(":qa<cr>");
    let grid = frame(&mut e, &mut settle_analysis(), (48, 10));
    let text = crate::golden::render_text(&grid);
    assert!(text.contains("1 more"), "{text}");
    assert_golden("quit-all-warning-copper-48x10", &grid);
}

/// 0090 §3: opening a file with an earlier session's draft asks first.
#[test]
fn recovery_offer() {
    each("recovery", |editor| {
        let path = editor.buf().path.clone().unwrap();
        editor.fixture_recovery_draft(&path, "//! a draft\n");
        editor.open_fixture(&path).unwrap();
        assert!(editor.recovery_offer().is_some());
        settle_analysis()
    });
}
