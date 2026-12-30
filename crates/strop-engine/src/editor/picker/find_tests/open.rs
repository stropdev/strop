use super::*;
use strop_picker::Listing;

#[test]
fn ignored_open_files_survive_the_walk_and_join_by_native_path_only_once() {
    let (_root, mut e) = project(&["a.rs", "ignore/me.rs", "x.md"]);
    std::fs::write(e.world.cwd.join(".ignore"), "ignore/\n").unwrap();
    for name in ["ignore/me.rs", "a.rs"] {
        e.open_fixture(&e.world.cwd.join(name)).unwrap();
    }
    e.open_picker(Listing::Files);
    e.wait_picker();
    assert_eq!(selected(&e), "ignore/me.rs");
    assert_eq!(e.picker().unwrap().picker.extra_open(), 1);
    e.handle_frontend_input(alt('i'));
    e.wait_picker();
    assert_eq!(e.picker().unwrap().picker.extra_open(), 0);
    assert_eq!(
        rows(&e)
            .iter()
            .filter(|name| *name == "ignore/me.rs")
            .count(),
        1
    );
    e.paste_bracketed("path:x.md");
    e.wait_picker();
    assert_eq!(rows(&e), ["x.md"]);
}

#[test]
fn ctrl_x_closes_the_current_buffer_but_never_a_disk_row_or_a_different_owner() {
    let (_root, mut e) = project(&["a.rs", "b.rs", "c.rs"]);
    let first = e.open_fixture(&e.world.cwd.join("a.rs")).unwrap();
    let second = e.open_fixture(&e.world.cwd.join("b.rs")).unwrap();
    e.open_picker(Listing::Files);
    e.feed_text("b.rs");
    e.wait_picker();
    e.feed(Key::CtrlX);
    e.wait_picker();
    assert_eq!(e.current(), first);
    assert!(e.world.docs.get(second).is_none());
    assert_eq!(e.picker().unwrap().picker.inputs.search.text(), "b.rs");
    assert_eq!(rows(&e), ["b.rs"]);
    e.feed(Key::CtrlX);
    assert_eq!(e.message(), "that file is not open");
    assert_eq!(e.current(), first);
    assert!(e.world.cwd.join("b.rs").exists());
    e.close_picker();
    e.open_picker(Listing::Buffers);
    e.wait_picker();
    e.feed(Key::CtrlX);
    e.wait_picker();
    assert!(!e.world.should_quit);
    assert!(e.world.docs.get(first).is_none());
    assert_eq!(rows(&e), ["[scratch]"]);
}

#[test]
fn close_keeps_the_middle_index_and_cannot_follow_a_pending_query() {
    for list in [Listing::Files, Listing::Buffers] {
        let (_root, mut e) = project(&["a.rs", "b.rs", "c.rs", "d.rs"]);
        for name in ["a.rs", "b.rs", "c.rs", "d.rs"] {
            e.open_fixture(&e.world.cwd.join(name)).unwrap();
        }
        e.open_picker(list);
        e.wait_picker();
        e.feed(Key::Down);
        assert_eq!(selected(&e), "b.rs");
        e.feed(Key::CtrlX);
        e.wait_picker();
        assert_eq!(e.picker().unwrap().picker.selected, 1);
        assert_eq!(selected(&e), "a.rs");
        let left = e.world.docs.len();
        e.feed_text("c.rs");
        e.feed(Key::CtrlX);
        e.wait_picker();
        assert_eq!(selected(&e), "c.rs");
        assert_eq!(e.world.docs.len(), left);
    }
}

#[test]
fn no_open_match_moves_the_same_query_to_files_without_opening_it() {
    let (_root, mut e) = project(&["a.rs", "b.rs"]);
    let first = e.open_fixture(&e.world.cwd.join("a.rs")).unwrap();
    e.open_picker(Listing::Buffers);
    e.feed_text("b.rs<cr>");
    e.wait_picker();
    assert_eq!(e.current(), first);
    assert_eq!(e.picker().unwrap().picker.kind, Kind::Files);
    assert_eq!(rows(&e), ["b.rs"]);
}
