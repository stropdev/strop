use super::{assert_golden, editor, frame, settle_analysis, workspace, ThemeId};

fn set_time(editor: &crate::editor::Editor, unix_seconds: i64) {
    let mut tick = editor.tape().now();
    tick.unix_seconds = unix_seconds;
    editor.tape().set_tick(tick).unwrap();
}

#[test]
fn undo_tree_with_side_branch_and_preview_at_each_width() {
    for (w, h) in [(100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let mut e = editor(&root, ThemeId::Copper);
        let base = 1_700_000_000;
        set_time(&e, base);
        e.feed_text("14GO<c-u>// one<esc>");
        e.wait_resolution();
        set_time(&e, base + 300);
        e.feed_text("o// two<esc>");
        e.wait_resolution();
        e.feed_text("u");
        e.wait_resolution();
        set_time(&e, base + 480);
        e.feed_text("o/// The total.<esc>");
        e.wait_resolution();
        set_time(&e, base + 600);
        e.feed_text("21Gdd");
        e.wait_resolution();
        e.feed_text(" uj");
        e.wait_resolution();
        let grid = frame(&mut e, &mut settle_analysis(), (w, h));
        let last_row: String = (0..w).map(|x| grid[(x, h - 1)].symbol()).collect();
        assert!(
            last_row.contains("UNDO"),
            "expected UNDO key row: {last_row}"
        );
        assert_golden(&format!("undo-1-copper-{w}x{h}"), &grid);
    }
}
