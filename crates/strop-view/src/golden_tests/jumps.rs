use super::{editor, plate, settle_picker, workspace};

#[test]
fn a_trail_and_its_notice_at_each_width() {
    for (w, h) in [(100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let mut e = editor(&root);
        e.feed_text("8G14G:e docs/remote.md<cr>");
        e.wait_io().unwrap();
        e.feed_text("3G5G2<c-o>");
        e.wait_analysis();
        plate("jump-notice", &mut e, &mut settle_picker(), (w, h));
        e.feed_text(":jumps<cr>");
        e.wait_picker();
        plate("jump-trail", &mut e, &mut settle_picker(), (w, h));
    }
}
