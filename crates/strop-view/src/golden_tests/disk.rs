//! Changed-on-disk notice (#1063): both ways out at 100×30, 80×24 and 48×18.
use super::{assert_golden, editor, frame, settle_analysis, workspace, ThemeId};

#[test]
fn changed_on_disk_shows_both_ways_out() {
    let root = workspace();
    let path = root.path().join("src/ledger.rs");
    std::fs::write(
        &path,
        std::fs::read_to_string(root.path().join("src/render/statusline.rs")).unwrap(),
    )
    .unwrap();
    let mut e = editor(&root, ThemeId::Copper);
    e.open_fixture(&path).unwrap();
    e.feed_text("Omine<esc>");
    std::fs::write(&path, "// changed on disk\n").unwrap();
    e.feed_text(":w<cr>");
    e.wait_io().unwrap();
    for (w, h) in [(100, 30), (80, 24), (48, 18)] {
        let grid = frame(&mut e, &mut settle_analysis(), (w, h));
        let text = crate::golden::render_text(&grid);
        assert!(
            text.contains("src/ledger.rs changed on disk;"),
            "{w}x{h}:\n{text}"
        );
        if w == 80 {
            assert!(
                text.contains(":e! disk") && text.contains(":w! yours"),
                "{w}x{h}:\n{text}"
            );
        } else {
            assert!(
                text.contains(":e! take the disk") && text.contains(":w! keep yours"),
                "{w}x{h}:\n{text}"
            );
        }
        assert_golden(&format!("disk-1-copper-{w}x{h}"), &grid);
    }
}
