use super::{editor, plate, settle_picker, workspace};
use strop_picker::Listing;

#[test]
fn both_lists_show_live_places_at_every_design_width() {
    for (w, h) in [(140, 40), (100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let mut e = editor(&root);
        e.feed_text("14G");
        e.open_fixture(&root.path().join("docs/remote.md")).unwrap();
        e.feed_text("3GA!<esc>");
        e.open_fixture(&root.path().join("README.md")).unwrap();
        for (name, list) in [("buffers", Listing::Buffers), ("files", Listing::Files)] {
            e.open_picker(list);
            e.wait_picker();
            plate(
                &format!("open-{name}"),
                &mut e,
                &mut settle_picker(),
                (w, h),
            );
            if w == 100 && list == Listing::Buffers {
                e.feed_text("<c-x>");
                e.wait_picker();
                plate("open-refused", &mut e, &mut settle_picker(), (w, h));
                e.feed_text("edito");
                e.wait_picker();
                plate("open-empty", &mut e, &mut settle_picker(), (w, h));
            }
            e.close_picker();
        }
    }
}
