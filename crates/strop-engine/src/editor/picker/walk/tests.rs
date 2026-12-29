use super::*;
use strop_core::{frontend_input::Key, worker::CancelReason, Buffer};

fn project(a: &str, b: &str) -> (tempfile::TempDir, Editor) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("a.txt"), a).unwrap();
    std::fs::write(root.path().join("b.txt"), b).unwrap();
    let editor = Editor::new_in(Buffer::from_text("origin\n"), root.path().to_owned());
    (root, editor)
}

fn search(e: &mut Editor, query: &str) {
    e.open_search(false);
    e.feed(Key::CtrlU);
    e.paste_bracketed(query);
    e.wait_picker();
    assert!(
        e.picker.active.as_ref().unwrap().picker.current().is_some(),
        "{query}: {}",
        e.message()
    );
}

fn land(e: &mut Editor) {
    e.feed(Key::Enter);
    e.wait_io().unwrap();
    assert!(!e.picker_open(), "{}", e.message());
}

#[test]
fn a_filtered_literal_keeps_case_dots_highlight_and_matcher_identity_on_replay() {
    let (_root, mut e) = project("a.b\naxb\nA.B\nmore a.b\n", "a.b\n");
    search(&mut e, "path:a.txt case:sensitive a.b");
    land(&mut e);
    assert_eq!(e.message(), "hit 1 of 2");
    assert_eq!(e.current_notice().unwrap().hints[0].keys, "]q");
    let query = e.current_search_query().unwrap().unwrap();
    assert!(query.is_project());
    assert_eq!(query.source(), "a.b");
    let decoded: strop_grammar::CompiledQuery =
        serde_json::from_slice(&serde_json::to_vec(&query).unwrap()).unwrap();
    assert_eq!(decoded, query);
    assert_eq!(
        strop_grammar::search_all(e.buf(), &decoded).unwrap().len(),
        2
    );
    e.feed_text("n");
    assert_eq!(e.head(), 17);
    e.feed_text("N");
    assert_eq!(e.head(), 0);
}

#[test]
fn a_regex_in_a_split_keeps_rust_syntax_and_per_term_case() {
    let (_root, mut e) = project("request_id\nrequest_ids\nREQUEST_NAME\n", "unrelated\n");
    search(&mut e, r#"case:insensitive regex:"\brequest_(id|name)\b""#);
    e.feed(Key::Alt('v'));
    e.wait_io().unwrap();
    assert_eq!(e.panes().len(), 2, "{}", e.message());
    assert_eq!(e.message(), "hit 1 of 2");
    e.feed_text("n");
    assert_eq!(e.head(), e.buf().line_start(2));
}

#[test]
fn ambiguous_content_retains_the_prior_register_but_owns_the_bracket_keys() {
    let (_root, mut e) = project("alpha\norigin\n", "beta\n");
    e.feed_text("/origin\n");
    search(&mut e, "alpha OR beta");
    land(&mut e);
    assert_eq!(e.message(), "n needs one search term; ]q walks the hits");
    assert_eq!(
        e.current_search_query().unwrap().unwrap().source(),
        "origin"
    );
    e.feed_text("n");
    assert_eq!(e.head(), 6);
    e.feed_text("]q");
    e.wait_io().unwrap();
    assert_eq!(e.message(), "hit 2 of 2");
    assert_eq!(e.buf().text(), "beta\n");
    e.feed_text("]q");
    assert_eq!(e.message(), "last hit");
    e.feed_text("[q");
    assert_eq!(e.message(), "hit 1 of 2");
    e.feed_text("[q");
    assert_eq!(e.message(), "first hit");
}

#[test]
fn changed_walk_target_uses_nearest_match_then_line_start_in_the_live_buffer() {
    let (root, mut e) = project("hit\n", "first\n        hit\n");
    search(&mut e, "hit");
    land(&mut e);
    std::fs::write(root.path().join("b.txt"), "first\nhit    hit\n").unwrap();
    e.feed_text("]q");
    e.wait_io().unwrap();
    assert_eq!(e.head(), 13, "{}", e.message());
    e.feed_text("0D");
    assert_eq!(e.buf().text(), "first\n\n");
    e.feed_text("[q]q");
    assert_eq!(e.head(), 6);
    assert_eq!(e.message(), "hit 2 of 2");
}

#[test]
fn a_failed_or_superseded_open_does_not_advance_or_replace_the_walk() {
    let (root, mut e) = project("hit\n", "hit other\n");
    search(&mut e, "hit");
    land(&mut e);
    let original = e.current();
    search(&mut e, "other");
    e.feed(Key::Enter);
    assert!(e.cancel_open(CancelReason::Superseded));
    e.wait_io().unwrap();
    std::fs::remove_file(root.path().join("b.txt")).unwrap();
    e.feed_text("]q");
    e.wait_io().unwrap();
    assert_eq!(e.current(), original);
    assert_eq!(e.current_search_query().unwrap().unwrap().source(), "hit");
    std::fs::write(root.path().join("b.txt"), "hit other\n").unwrap();
    e.feed_text("]q");
    e.wait_io().unwrap();
    assert_ne!(e.current(), original);
    assert_eq!(e.message(), "hit 2 of 2");
}

#[test]
fn a_cancelled_picker_and_a_later_slash_search_do_not_own_the_walk() {
    let (_root, mut e) = project("hit other\n", "hit other\n");
    search(&mut e, "hit");
    land(&mut e);
    search(&mut e, "path:a.txt other");
    e.feed(Key::CtrlC);
    e.feed_text("/other\n]q");
    e.wait_io().unwrap();
    assert_eq!(e.message(), "hit 2 of 2");
    assert_eq!(e.current_search_query().unwrap().unwrap().source(), "other");
    search(&mut e, "path:a.txt other");
    e.feed(Key::CtrlO);
    e.wait_io().unwrap();
    assert!(e.collect.changes.quickfix.is_some());
    assert!(e.collect.changes.walk.is_none());
}
