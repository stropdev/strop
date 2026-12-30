//! The jumplist as a menu (0047 §2, #1055).

use super::super::*;
use strop_core::{frontend_input::Key, Buffer};

fn rows(picker: &Picker) -> Vec<(&str, usize)> {
    picker
        .rows
        .iter()
        .map(|rank| {
            let row = picker.jump_row(rank.item).unwrap();
            (row.lead.as_str(), row.line)
        })
        .collect()
}

#[test]
fn jumps_picker_walks_history_and_ctrl_o_returns() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\nfour\n"));
    e.feed_text("Ggg");
    let history = e.view().jumps.clone();
    e.open_jumps_picker();
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(rows(picker), [("here", 1), ("1 back", 4)]);
    assert_eq!(picker.selected, 1);
    assert_eq!(e.view().jumps, history, "opening does not snapshot");
    e.feed(Key::Enter);
    assert!(!e.picker_open());
    assert_eq!(e.buf().line_of(e.head()), 3);
    e.feed(Key::CtrlO);
    assert_eq!(e.head(), 0, "Ctrl-O returns to the picker origin");
}

fn witness() -> Editor {
    let mut e = Editor::new(Buffer::from_text("one\nword two\nword three\nword four\n"));
    e.feed_text("/word<cr>nn");
    for _ in 0..3 {
        e.feed(Key::CtrlO);
    }
    e.feed(Key::Tab);
    e
}

#[test]
fn search_repeat_three_back_one_ahead_lists_here_once() {
    let mut e = witness();
    e.feed_text(" j");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(
        rows(picker),
        [("2 ahead", 4), ("1 ahead", 3), ("here", 2), ("1 back", 1)]
    );
    assert_eq!(picker.selected, 3);
    e.feed(Key::CtrlC);
    e.feed_text("l");
    e.open_jumps_picker();
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(rows(picker).len(), 4, "moving inside a step adds no jump");
    assert!(matches!(
        picker.items[2].payload,
        Payload::Jump { offset: 5, .. }
    ));
}

#[test]
fn place_1_generated_walks_have_one_live_place_and_no_duplicates() {
    let mut e = Editor::new(Buffer::from_text(&"a word here\n".repeat(40)));
    let mut seed = 1701u64;
    for _ in 0..512 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        match seed % 8 {
            0 | 1 => e.feed(Key::CtrlO),
            2 => e.feed(Key::Tab),
            3 => e.feed_text("j"),
            4 => e.feed_text("l"),
            _ => e.feed_text(&format!("{}G", 1 + (seed >> 8) % 40)),
        }
        let picker = e.jump_picker();
        let mut places = std::collections::HashSet::new();
        let mut here = Vec::new();
        for (i, item) in picker.items.iter().enumerate() {
            let Payload::Jump { document, offset } = item.payload else {
                panic!("not a jump")
            };
            assert!(
                places.insert((document, offset)),
                "duplicate place at seed {seed}"
            );
            if picker.jump_row(i).unwrap().lead == "here" {
                here.push((document, offset));
            }
        }
        assert_eq!(here, [(e.current(), e.head())], "seed {seed}");
    }
}

#[test]
fn place_2_enter_matches_each_displayed_distance_in_both_directions() {
    for (index, key, count) in [(0, Key::Tab, 2), (1, Key::Tab, 1), (3, Key::CtrlO, 1)] {
        let mut walk = witness();
        for _ in 0..count {
            walk.feed(key);
        }
        let mut e = witness();
        e.open_jumps_picker();
        e.wait_picker();
        e.picker.active.as_mut().unwrap().picker.select(index);
        e.feed(Key::Enter);
        assert_eq!((e.current(), e.head()), (walk.current(), walk.head()));
    }
}

#[test]
fn moving_onto_an_older_origin_hides_the_duplicate_without_renumbering_steps() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\nfour\n"));
    e.feed_text("2G3G4G");
    e.feed(Key::CtrlO);
    e.feed_text("k");
    e.open_jumps_picker();
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(rows(picker), [("1 ahead", 4), ("here", 2), ("2 back", 1)]);
    assert_eq!(picker.selected, 1);
    e.feed(Key::CtrlC);
    e.feed(Key::CtrlO);
    assert_eq!(e.buf().line_of(e.head()), 1);
    e.feed(Key::CtrlO);
    assert_eq!(e.head(), 0);
}

#[test]
fn two_stored_offsets_on_a_joined_line_still_take_separate_steps() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    e.feed_text("G2Ggg");
    e.feed(Key::CtrlO);
    e.feed_text("J0");
    e.open_jumps_picker();
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(rows(picker), [("1 ahead", 1), ("here", 2), ("1 back", 2)]);
    let here = e.head();
    e.feed(Key::Enter);
    assert!(e.head() > here);
}

#[test]
fn preview_of_first_back_obeys_the_same_cap_as_the_snapshot() {
    let mut e = Editor::new(Buffer::from_text(&"word\n".repeat(101)));
    for line in 2..=101 {
        e.feed_text(&format!("{line}G"));
    }
    e.open_jumps_picker();
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert_eq!(rows(picker).len(), 100);
    assert_eq!(rows(picker).last(), Some(&("99 back", 2)));
    e.feed(Key::CtrlC);
    e.feed_text("99");
    e.feed(Key::CtrlO);
    assert_eq!(e.buf().line_of(e.head()), 1);
}

#[test]
fn jumps_picker_speaks_the_query_language() {
    // Consistency (0051 §3 / 0109): the jumplist menu takes the path
    // filters its rows carry — flat (`language:`, `path:`) and Boolean
    // — and the ranking pass applies them to the kept rows.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "fn one() {}\nfn two() {}\n").unwrap();
    std::fs::create_dir(dir.path().join("tests")).unwrap();
    std::fs::write(dir.path().join("tests/widget.rs"), "fn helper() {}\n").unwrap();
    let mut e = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    e.open_fixture(&dir.path().join("lib.rs")).unwrap();
    e.feed_text("G");
    std::fs::write(dir.path().join("app.py"), "print('one')\nprint('two')\n").unwrap();
    e.open_fixture(&dir.path().join("app.py")).unwrap();
    e.feed_text("G");
    e.open_fixture(&dir.path().join("tests/widget.rs")).unwrap();
    e.feed_text("G");
    e.open_jumps_picker();
    e.wait_picker();
    fn texts(e: &Editor) -> Vec<&str> {
        let picker = &e.picker.active.as_ref().unwrap().picker;
        picker
            .rows
            .iter()
            .map(|row| picker.items[row.item].text.as_str())
            .collect()
    }
    let picker = &e.picker.active.as_ref().unwrap().picker;
    let current = &picker.rows[0];
    let row = picker.jump_row(current.item).unwrap();
    assert_eq!(
        (&*row.name, &*row.folder, row.line),
        ("widget.rs", "tests/", 1)
    );
    assert_eq!(row.excerpt, "fn helper() {}");
    assert_eq!(picker.items[current.item].facts().text, row.excerpt);
    let whole = texts(&e);
    assert!(
        whole.iter().any(|row| row.contains("lib.rs"))
            && whole.iter().any(|row| row.contains("app.py"))
            && whole.iter().any(|row| row.contains("tests/widget.rs")),
        "the full history lists every document: {whole:?}"
    );

    // A flat qualifier narrows exactly like file find: rust rows
    // stay, the python row drops, undecidable evidence admits.
    e.paste_bracketed("language:rust");
    e.wait_picker();
    let narrowed = texts(&e);
    assert!(
        narrowed.iter().any(|row| row.contains("lib.rs"))
            && narrowed.iter().any(|row| row.contains("tests/widget.rs")),
        "rust jumps stay: {narrowed:?}"
    );
    assert!(
        narrowed.iter().all(|row| !row.contains("app.py")),
        "the python jump is filtered out: {narrowed:?}"
    );

    // Qualifiers compose; path: narrows further.
    e.paste_bracketed(" path:tests");
    e.wait_picker();
    let narrowed = texts(&e);
    assert!(
        narrowed
            .iter()
            .all(|row| !row.contains("lib.rs") && !row.contains("app.py")),
        "only the tests/ jump remains: {narrowed:?}"
    );

    // The Boolean grammar narrows through line evidence too.
    e.picker
        .active
        .as_mut()
        .unwrap()
        .picker
        .inputs
        .search
        .set_text("");
    e.paste_bracketed("language:rust AND helper");
    e.wait_picker();
    let narrowed = texts(&e);
    assert!(
        narrowed.iter().all(|row| row.contains("tests/widget.rs")),
        "content atoms match the jumped line's text: {narrowed:?}"
    );

    // The kept list is never rebuilt: plain text ranks it.
    e.picker
        .active
        .as_mut()
        .unwrap()
        .picker
        .inputs
        .search
        .set_text("");
    e.paste_bracketed("helper");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert!(
        picker.items.iter().any(|item| item.text.contains("app.py")),
        "the kept list stays whole"
    );
    assert!(texts(&e).iter().all(|row| row.contains("tests/widget.rs")));

    // kind: is not a filter the jumps carry (0109 decision 4).
    e.picker
        .active
        .as_mut()
        .unwrap()
        .picker
        .inputs
        .search
        .set_text("");
    e.paste_bracketed("kind:fn");
    e.wait_picker();
    let error = e.picker.active.as_ref().unwrap().picker.error.clone();
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.starts_with("kind: does not filter jumps")),
        "{error:?}"
    );

    // An incomplete query keeps the rows and explains itself.
    e.picker
        .active
        .as_mut()
        .unwrap()
        .picker
        .inputs
        .search
        .set_text("");
    e.paste_bracketed("language:");
    e.wait_picker();
    let glue = e.picker.active.as_ref().unwrap();
    assert!(
        glue.picker
            .error
            .as_deref()
            .is_some_and(|error| error.contains("expects a value")),
        "the diagnostic is on the card: {:?}",
        glue.picker.error
    );
    assert!(
        texts(&e).iter().any(|row| row.contains("tests/widget.rs")),
        "rows stay while the query is incomplete"
    );
}

#[test]
fn jumps_preview_tracks_selection_and_rejects_a_closed_document() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    let document = e.current();
    let label = e.doc(document).label(&e.world.cwd).into_owned();
    let last_line = e
        .doc(document)
        .buf()
        .line_of(e.doc(document).buf().len_bytes())
        + 1;
    let beyond_eof = e.doc(document).buf().len_bytes() + 100;
    e.open_jumps_picker();
    e.picker_items_fixture(vec![
        Item {
            badge: None,
            text: "first".into(),
            payload: Payload::Jump {
                document,
                offset: 0,
            },
            facts: Default::default(),
        },
        Item {
            badge: None,
            text: "clamped".into(),
            payload: Payload::Jump {
                document,
                offset: beyond_eof,
            },
            facts: Default::default(),
        },
    ]);
    e.wait_picker();
    // The initial origin and the live cursor are one place.
    e.feed(Key::Down);

    for focus in [1, last_line] {
        let preview = e.picker_preview().unwrap();
        assert_eq!(preview.0, PreviewTitle::local(label.clone()));
        assert_eq!(preview.1, Some(focus));
        assert!(matches!(
            preview.2,
            PreviewSource::Buffer(source) if source == document
        ));
        let cached = e.picker_preview_cached().unwrap();
        assert_eq!(cached.0, preview.0);
        assert_eq!(cached.1, preview.1);
        assert!(matches!(
            cached.2,
            PreviewSource::Buffer(source) if source == document
        ));
        e.feed(strop_core::frontend_input::Key::Down);
    }

    e.world.docs.remove(document);
    assert!(e.picker_preview().is_none());
    assert!(e.picker_preview_cached().is_none());
}
