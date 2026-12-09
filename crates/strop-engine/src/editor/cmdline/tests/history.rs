//! History: what goes in, how `Up`/`Down` and `Ctrl-P`/`Ctrl-N` walk it.

use super::super::history::{History, CAP};
use super::editor;

fn lines(history: &History) -> Vec<&str> {
    history.iter().collect()
}

#[test]
fn an_equal_line_moves_to_the_newest_place_and_the_list_is_capped() {
    let mut history = History::default();
    for line in ["a", "b", "a", ""] {
        history.push(line);
    }
    assert_eq!(lines(&history), ["b", "a"]);
    for n in 0..CAP + 5 {
        history.push(&n.to_string());
    }
    assert_eq!(history.len(), CAP);
    assert_eq!(history.get(0), Some("5"));
}

#[test]
fn failed_lines_are_kept_and_search_has_its_own_list() {
    let mut e = editor("one\ntwo\n");
    e.feed_text(":frob<cr>/two<cr>");
    assert_eq!(lines(&e.cmdline.history.ex), ["frob"]);
    assert_eq!(lines(&e.cmdline.history.search), ["two"]);
    e.feed_text("/<up>");
    assert_eq!(e.cmdline.text(), "/two");
    e.feed_text("<esc>:<up>");
    assert_eq!(e.cmdline.text(), ":frob");
}

#[test]
fn lines_run_by_a_macro_or_by_global_and_normal_are_not_kept() {
    let mut e = editor("one\ntwo\nthree\n");
    e.feed_text("qa:1y<cr>q");
    assert_eq!(lines(&e.cmdline.history.ex), ["1y"]);
    e.feed_text(":2y<cr>@a");
    assert_eq!(lines(&e.cmdline.history.ex), ["1y", "2y"], "replayed lines");
    e.feed_text(":g/o/y<cr>");
    assert_eq!(lines(&e.cmdline.history.ex), ["1y", "2y", "g/o/y"]);
}
