use super::{assert_golden, editor, frame, settle_picker, workspace, ThemeId};

#[test]
fn a_trail_and_its_notice_at_each_width() {
    for (w, h) in [(100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let mut e = editor(&root, ThemeId::Copper);
        e.feed_text("8G14G:e docs/remote.md<cr>");
        e.wait_io().unwrap();
        e.feed_text("3G5G2<c-o>");
        e.wait_analysis();
        let grid = frame(&mut e, &mut settle_picker(), (w, h));
        assert_golden(&format!("jump-notice-copper-{w}x{h}"), &grid);
        e.feed_text(":jumps<cr>");
        e.wait_picker();
        let grid = frame(&mut e, &mut settle_picker(), (w, h));
        assert_golden(&format!("jump-trail-copper-{w}x{h}"), &grid);
    }
}
