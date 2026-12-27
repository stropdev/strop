use super::{assert_golden, editor, frame, settle_picker, workspace, ThemeId};
use strop_picker::Listing;
use strop_terminal::model::Phase;

#[test]
fn both_lists_show_live_places_at_every_design_width() {
    for (w, h) in [(140, 40), (100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let mut e = editor(&root, ThemeId::Copper);
        e.feed_text("14G");
        e.terminal_fixture_at(
            strop_workspace::ResourceLocation::local("/work/strop".into()),
            &[
                ("$ cargo test", Default::default()),
                ("running 3 tests", Default::default()),
            ],
            Phase::Running,
        );
        e.open_fixture(&root.path().join("docs/remote.md")).unwrap();
        e.feed_text("3GA!<esc>");
        e.open_fixture(&root.path().join("README.md")).unwrap();
        for (name, list) in [("buffers", Listing::Buffers), ("files", Listing::Files)] {
            e.open_picker(list);
            e.wait_picker();
            let grid = frame(&mut e, &mut settle_picker(), (w, h));
            assert_golden(&format!("open-{name}-copper-{w}x{h}"), &grid);
            if w == 100 {
                let (action, script) = if list == Listing::Files {
                    ("terminal", "sh")
                } else {
                    ("refused", "<c-x>")
                };
                e.feed_text(script);
                e.wait_picker();
                let grid = frame(&mut e, &mut settle_picker(), (w, h));
                assert_golden(&format!("open-{action}-copper-{w}x{h}"), &grid);
                if list == Listing::Buffers {
                    e.feed_text("edito");
                    e.wait_picker();
                    let grid = frame(&mut e, &mut settle_picker(), (w, h));
                    assert_golden("open-empty-copper-100x30", &grid);
                }
            }
            e.close_picker();
        }
    }
}
