//! The public read model: what `Editor::observation` reports, and the JSON
//! scripts read. This is an integration test, so it sees only `pub` items.

use strop_core::Buffer;
use strop_engine::editor::{state_json, Editor};

fn editor(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

#[test]
fn a_multibyte_buffer_is_reported_whole_with_byte_offsets() {
    let mut e = editor("héllo wörld\nnaïve 日本\n");
    e.feed_text("wl");
    let seen = e.observation();
    assert_eq!(seen.text, "héllo wörld\nnaïve 日本\n");
    assert_eq!(seen.mode, "NORMAL");
    // `w` lands on `w` of `wörld` (byte 7), `l` on `ö` (byte 8); the column
    // counts bytes, as Neovim's does.
    assert_eq!((seen.line, seen.col), (1, 9));
    assert_eq!(seen.cursor, 8);
    assert_eq!(seen.selections.len(), 1);
    assert_eq!(seen.selections[0].head, seen.cursor);
    assert!(!seen.dirty);
}

#[test]
fn a_crlf_buffer_keeps_its_carriage_returns() {
    let mut e = editor("one\r\ntwo\r\n");
    e.feed_text("jx");
    let seen = e.observation();
    assert_eq!(seen.text, "one\r\nwo\r\n");
    assert_eq!(seen.line, 2);
    assert!(seen.dirty);
    assert_eq!(seen.register, "t");
}

#[test]
fn an_empty_buffer_has_a_cursor_at_the_start() {
    let e = editor("");
    let seen = e.observation();
    assert_eq!(seen.text, "");
    assert_eq!((seen.cursor, seen.line, seen.col), (0, 1, 1));
    assert_eq!(seen.mode, "NORMAL");
    assert_eq!(seen.panes, 1);
    assert_eq!(seen.layout, serde_json::json!(1));
    assert!(!seen.dirty && seen.cmdline.is_empty() && !seen.picker);
}

#[test]
fn the_command_line_and_extra_cursors_are_observable() {
    let mut e = editor("a\nb\nc\n");
    e.feed_text(":2");
    let seen = e.observation();
    assert_eq!(seen.mode, "COMMAND");
    assert_eq!(seen.cmdline, ":2");
    e.feed_text("<esc>");
    e.fixture_add_cursor_below();
    let seen = e.observation();
    assert_eq!(seen.selections.len(), 2);
    assert_eq!(seen.extra_cursors.len(), 1);
}

#[test]
fn the_json_has_the_state_names_and_leaves_the_text_out() {
    let mut e = editor("héllo\r\n日本");
    e.feed_text("x");
    let json: serde_json::Value = serde_json::from_str(&state_json(&e)).unwrap();
    assert_eq!(json["mode"], "NORMAL");
    assert_eq!(json["line"], 1);
    assert_eq!(json["col"], 1);
    assert_eq!(json["dirty"], true);
    assert_eq!(json["register"], "h");
    assert_eq!(json["registers"]["-"], "h");
    assert_eq!(json["layout"], 1);
    assert_eq!(json["selections"][0]["head"], 0);
    // File text stays out of the JSON: session logs embed it without the
    // user having opted into content.
    assert!(json.get("text").is_none());
    assert!(!state_json(&e).contains("llo"));
    // The struct serialises to the same JSON.
    let direct = serde_json::to_value(e.observation()).unwrap();
    assert_eq!(direct, json);
}
