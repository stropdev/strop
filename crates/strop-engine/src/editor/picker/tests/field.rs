//! The picker field is a real modal field: Esc/i, jk on results,
//! arrows move the caret, paste edits the field.

use super::super::*;
use strop_core::Buffer;

#[test]
fn single_esc_closes_picker_immediately_and_tab_switches_scope() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alpha.rs"), "fn alpha() {}\n").unwrap();
    let mut e = Editor::new_in(Buffer::from_text("x\n"), dir.path().to_path_buf());
    e.open_picker(strop_picker::Listing::Files);
    e.feed_text("alp");
    assert_eq!(e.picker.active.as_ref().unwrap().picker.kind, Kind::Files);
    e.feed(strop_core::frontend_input::Key::Tab);
    assert_eq!(e.picker.active.as_ref().unwrap().picker.kind, Kind::Buffers);
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "alp"
    );
    e.feed(strop_core::frontend_input::Key::Tab);
    assert_eq!(e.picker.active.as_ref().unwrap().picker.kind, Kind::Files);
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "alp"
    );
    e.feed(strop_core::frontend_input::Key::Esc);
    assert!(!e.picker_open(), "single Esc closes picker immediately");
}

#[test]
fn picker_field_is_modal() {
    // V2-02 (#1190): Alt-N enters normal mode on the field, keys edit the
    // query, i returns to insert, and single Esc closes immediately.
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.open_picker(strop_picker::Listing::Files);
    e.feed_text("main");
    e.feed(strop_core::frontend_input::Key::Alt('n'));
    assert!(e.picker_open(), "Alt-N: picker stays open in normal mode");
    e.feed_text("0x"); // to 0, delete 'm'
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "ain"
    );
    e.feed(strop_core::frontend_input::Key::Esc);
    assert!(!e.picker_open(), "Esc closes");
}

#[test]
fn picker_normal_mode_jk_walk_results() {
    // Alt-N into the field's normal mode; j/k move the selection,
    // not the text caret (user report: only Tab/arrows navigated)
    let dir = tempfile::tempdir().unwrap();
    let mut e = Editor::new(Buffer::from_text("x\n"));
    for f in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        std::fs::write(dir.path().join(f), "x\n").unwrap();
        e.open_fixture(&dir.path().join(f)).unwrap();
    }
    e.open_picker(strop_picker::Listing::Buffers);
    e.wait_picker();
    let sel = |e: &Editor| e.picker.active.as_ref().unwrap().picker.selected;
    assert_eq!(sel(&e), 0, "the alternate buffer leads");
    e.feed(strop_core::frontend_input::Key::Alt('n')); // normal mode on the field
    e.feed_text("jj");
    assert_eq!(sel(&e), 2, "j moved the selection down twice");
    e.feed_text("k");
    assert_eq!(sel(&e), 1);
    e.feed_text("i"); // back to insert
    e.feed_text("j"); // types into the query instead
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "j",
        "insert mode: j filters"
    );
}

/// A query typed, Alt-N'd into normal mode, then edited with the
/// given keys: (final field text, still-normal?).
fn field_after(query: &str, keys: &str) -> (String, bool) {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.open_picker(strop_picker::Listing::Files);
    e.feed_text(query);
    e.feed(strop_core::frontend_input::Key::Alt('n'));
    e.feed_text(keys);
    let picker = &e.picker.active.as_ref().unwrap().picker;
    (
        picker.inputs.search.text().to_string(),
        picker.inputs.normal(),
    )
}

#[test]
fn picker_field_normal_mode_is_the_real_grammar() {
    // user report: dw did nothing in the symbol-search input — the
    // field's normal mode is the real vim grammar now (0003 §2)
    assert_eq!(field_after("main", "0dw").0, "");
    assert_eq!(field_after("main", "db").0, "");
    assert_eq!(field_after("main one", "0de").0, " one");
    assert_eq!(field_after("ma:in", "0df:").0, "in");
    assert_eq!(field_after("one two three", "02dw").0, "three");
    assert_eq!(field_after("one two", "0wdiw").0, "one ");
    assert_eq!(field_after("main", "0dd").0, "", "dd clears the field");
    // change re-enters the field's own insert mode: x lands as text
    let (text, normal) = field_after("main", "0cwx");
    assert_eq!((text.as_str(), normal), ("x", false));
    // i/a/A return to insert too
    assert!(!field_after("main", "i").1);
    assert!(!field_after("main", "A").1);
}

#[test]
fn picker_field_refusals_are_surfaced_never_swallowed() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.open_picker(strop_picker::Listing::Files);
    e.feed_text("main");
    e.feed(strop_core::frontend_input::Key::Alt('n'));
    e.feed_text("qa"); // macros belong to the document surface
    assert!(
        e.world.message.contains("record macro"),
        "{}",
        e.world.message
    );
    e.feed_text("md\"");
    assert!(e.world.message.contains("surround"), "{}", e.world.message);
    e.feed_text(":");
    assert!(e.world.message.contains("prompt"), "{}", e.world.message);
    e.feed_text(">w");
    assert!(e.world.message.contains("indent"), "{}", e.world.message);
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "main",
        "refusals never edit"
    );
}

#[test]
fn picker_arrows_navigate_and_move_caret() {
    // user report: physical arrows did nothing in pickers — the
    // translation layer dropped KeyCode::Up/Down entirely
    let dir = tempfile::tempdir().unwrap();
    let mut e = Editor::new(Buffer::from_text("x\n"));
    for f in ["aa.txt", "ab.txt", "ac.txt"] {
        std::fs::write(dir.path().join(f), "x\n").unwrap();
        e.open_fixture(&dir.path().join(f)).unwrap();
    }
    e.open_picker(strop_picker::Listing::Buffers);
    e.feed_text("a");
    e.wait_picker();
    e.feed(strop_core::frontend_input::Key::Down);
    assert_eq!(
        e.picker.active.as_ref().unwrap().picker.selected,
        1,
        "Down walks results"
    );
    e.feed(strop_core::frontend_input::Key::Up);
    assert_eq!(e.picker.active.as_ref().unwrap().picker.selected, 0);
    e.feed(strop_core::frontend_input::Key::Left);
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .cursor(),
        0,
        "Left moves the caret"
    );
    e.feed(strop_core::frontend_input::Key::Right);
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .cursor(),
        1
    );
}

#[test]
fn paste_into_picker_edits_the_field_not_the_document() {
    // user report: bracketed paste in a picker or the connect-to-
    // remote field was silently dropped (or worse, could land in
    // the buffer behind the card)
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.open_picker(strop_picker::Listing::Files);
    e.paste_bracketed("main");
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "main"
    );
    assert_eq!(e.buf().text(), "x\n", "the document is untouched");
    // caret placement is honored
    e.feed(strop_core::frontend_input::Key::Left);
    e.feed(strop_core::frontend_input::Key::Left);
    e.paste_bracketed("__");
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "ma__in"
    );
    // paste works in the field's normal mode too (the ex line's
    // pending reducer pastes the same way)
    e.feed(strop_core::frontend_input::Key::Alt('n'));
    e.feed_text("0");
    e.paste_bracketed("#");
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "#ma__in"
    );
}

#[test]
fn paste_newline_into_picker_is_rejected_with_a_message() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.open_picker(strop_picker::Listing::Files);
    e.paste_bracketed("a\nb");
    assert_eq!(
        e.world.message, "picker input cannot contain a newline",
        "a refused paste says so — silence reads as a broken terminal"
    );
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        ""
    );
}

#[test]
fn remote_hosts_enter_connects_to_typed_host_and_add_row_carries_draft() {
    // #1060: typing a valid host presents `Connect to ssh://<target>` as the
    // first row; moving down to the pinned `Add a host…` row still opens the
    // address box with the typed text as its draft.
    let mut e = Editor::new(Buffer::from_text("x\n"));
    let mut picker = Picker::new(
        Kind::RemoteHosts,
        vec![Item {
            badge: None,
            text: "Add a host\u{2026}".into(),
            payload: Payload::RemoteConnect(None),
            facts: Default::default(),
        }],
        false,
    );
    picker.pinned_tail = 1;
    e.set_picker(PickerGlue::diagnostics(picker));
    e.feed_text("ewosd-tt-925");
    e.wait_picker();
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .current()
            .map(|i| i.text.as_str()),
        Some("Connect to ssh://ewosd-tt-925"),
        "a typed host leads the list"
    );
    e.feed(strop_core::frontend_input::Key::Down);
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .current()
            .map(|i| i.text.as_str()),
        Some("Add a host\u{2026}"),
        "the pinned row stays reachable below the synthetic target"
    );
    e.feed(strop_core::frontend_input::Key::Enter);
    let glue = e.picker.active.as_ref().expect("the address box opens");
    assert_eq!(glue.picker.kind, Kind::RemoteAddress);
    assert_eq!(
        glue.picker.inputs.search.text(),
        "ewosd-tt-925",
        "the typed destination arrives as the address draft"
    );
}

#[test]
fn remote_hosts_empty_enter_opens_the_address_box() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    let mut picker = Picker::new(
        Kind::RemoteHosts,
        vec![Item {
            badge: None,
            text: "Add a host\u{2026}".into(),
            payload: Payload::RemoteConnect(None),
            facts: Default::default(),
        }],
        false,
    );
    picker.pinned_tail = 1;
    e.set_picker(PickerGlue::diagnostics(picker));
    e.wait_picker();
    e.feed(strop_core::frontend_input::Key::Enter);
    assert_eq!(
        e.picker.active.as_ref().map(|glue| glue.picker.kind),
        Some(Kind::RemoteAddress),
        "empty input on the pinned row still opens the address box"
    );
}

#[test]
fn paste_into_remote_address_field_is_accepted_verbatim() {
    // the connect-to-remote case: an ssh://user@host:port/path URL
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.open_remote_address();
    e.paste_bracketed("ssh://user@example.com:2222/tmp/dir");
    assert_eq!(
        e.picker
            .active
            .as_ref()
            .unwrap()
            .picker
            .inputs
            .search
            .text(),
        "ssh://user@example.com:2222/tmp/dir"
    );
}
