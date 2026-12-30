use super::*;
use strop_core::{frontend_input::Key, Buffer};
use strop_picker::Listing;
use strop_picker::PickerMsg;

mod case_defaults;
mod selected_roots;
pub(super) mod workspace_symbols;

#[test]
fn filter_only_files_and_literal_content_share_scope() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "request.id() request.id()\n").unwrap();
    std::fs::write(dir.path().join("b.py"), "request.id()\n").unwrap();
    std::fs::write(dir.path().join(".hidden.rs"), "request.id()\n").unwrap();
    for kind in [Listing::Files, Listing::Search] {
        let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
        // Include a live file that the language filter must reject.
        editor.open_fixture(&dir.path().join("b.py")).unwrap();
        editor.open_picker(kind);
        editor.paste_bracketed(if kind == Listing::Files {
            "language:rust hidden:exclude"
        } else {
            "language:rust hidden:exclude text:\"request.id()\""
        });
        editor.wait_picker();
        let picker = &editor.picker.active.as_ref().unwrap().picker;
        assert_eq!(
            picker.rows.len(),
            if kind == Listing::Files { 1 } else { 2 },
            "{kind:?}: {:?}",
            picker.error
        );
        for row in picker.rows.iter() {
            match &picker.items.get(row.item).unwrap().payload {
                Payload::File(path) => {
                    assert_eq!(path, &PathBuf::from("a.rs"))
                }
                Payload::Grep { location, .. } => {
                    assert_eq!(
                        location,
                        &strop_core::workspace::ResourceLocation::local(dir.path().join("a.rs"))
                    );
                }
                _ => panic!("unexpected source kind"),
            }
        }
    }
}

#[test]
fn invalid_file_query_cannot_accept_the_previous_ranked_result() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "needle\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    let origin = editor.current();
    editor.paste_bracketed("language:");
    editor.feed(Key::Enter);
    assert!(editor.picker_open());
    assert_eq!(editor.current(), origin);
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_some());
    assert!(!picker.streaming);
}

#[test]
fn dirty_source_search_and_cancelled_replace_preserve_working_context() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "disk old\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.feed_text("iunsaved <esc>");
    let source = editor.current();
    editor.open_search(true);
    editor.paste_bracketed("text:unsaved");
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed("changed");
    editor.wait_picker();
    editor.feed(Key::Enter);
    assert!(!editor.picker_open());
    assert_eq!(
        editor
            .world
            .docs
            .get(source)
            .unwrap()
            .buf()
            .text()
            .to_string(),
        "unsaved disk old\n"
    );
    editor.feed(Key::Esc);
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert_eq!(picker.inputs.search.text(), "text:unsaved");
    assert_eq!(picker.inputs.replace.text(), "changed");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "disk old\n");
}

#[test]
fn relative_spelling_keeps_the_dirty_live_preview() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "disk\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    let source = editor.open_fixture(&dir.path().join("a.txt")).unwrap();
    editor.doc_mut(source).test_buf_mut().path = Some("a.txt".into());
    editor.feed_text("iunsaved <esc>");
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert!(picker.open_row(picker.current().unwrap()).unwrap().dirty);
    let (_, _, preview) = editor.picker_preview().unwrap();
    assert!(matches!(preview, PreviewSource::Buffer(document) if document == source));
    assert_eq!(
        editor.doc(source).buf().text().to_string(),
        "unsaved disk\n"
    );
}

#[test]
fn reopening_a_picker_revalidates_successful_disk_previews() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "before\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    for expected in ["before\n", "after\n"] {
        std::fs::write(&path, expected).unwrap();
        editor.open_picker(strop_picker::Listing::Files);
        editor.wait_picker();
        assert!(matches!(
            editor.picker_preview().unwrap().2,
            PreviewSource::Loading
        ));
        editor.wait_previews();
        let (_, _, preview) = editor.picker_preview().unwrap();
        let PreviewSource::Cached(path) = preview else {
            panic!("disk preview ready")
        };
        assert_eq!(editor.view.previews[&path].rope.to_string(), expected);
        editor.close_picker();
    }
}

/// A successful source's warning (rg's exit-0 stderr, e.g. a malformed
/// ignore line) is advisory: it displays, but the streamed results stay
/// valid and Enter still accepts (0051 §3 named boundaries, R9 partials).
#[test]
fn a_source_warning_keeps_results_acceptable() {
    use strop_core::worker::Outcome;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "needle\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_search(false);
    // The synthetic stream below belongs to a real compiled expression,
    // just like a worker's. Opening its hit must also set the last search.
    editor
        .picker
        .active
        .as_mut()
        .unwrap()
        .picker
        .inputs
        .search
        .set_text("needle");
    editor
        .picker_query_eval(strop_picker::Kind::Search)
        .unwrap();
    // register a stream by hand (the worker_lifecycle pattern: no real rg)
    let picker = editor.picker.active.as_ref().unwrap().id;
    let request = editor
        .scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        .unwrap()
        .id;
    let ticket = Ticket {
        request,
        key: PickerKey {
            picker,
            cwd: editor.world.cwd.clone(),
        },
    };
    editor.picker.active.as_mut().unwrap().active = Some(ticket.clone());
    editor.handle_picker_event(PickerEvent {
        ticket: ticket.clone(),
        msg: PickerMsg::Items(
            vec![Item {
                badge: None,
                text: "a.txt:1 · needle".into(),
                payload: Payload::Grep {
                    location: strop_core::workspace::ResourceLocation::local(
                        dir.path().join("a.txt"),
                    ),
                    line: 1,
                    col: 1,
                    match_len: 6,
                    line_text: "needle".into(),
                },
                facts: Default::default(),
            }]
            .into(),
        ),
    });
    editor.handle_picker_event(PickerEvent {
        ticket: ticket.clone(),
        msg: PickerMsg::Warning("rg: .gitignore line 3: malformed pattern".into()),
    });
    editor.handle_picker_event(PickerEvent {
        ticket,
        msg: PickerMsg::Finished(Outcome::Success(())),
    });
    editor.wait_picker();
    let glue = editor.picker.active.as_ref().unwrap();
    assert!(glue.picker.error.is_none(), "a warning is not an error");
    assert_eq!(
        glue.picker.warning.as_deref(),
        Some("rg: .gitignore line 3: malformed pattern"),
        "the warning still shows"
    );
    editor.feed(Key::Enter);
    assert!(!editor.picker_open(), "Enter accepts under a warning");
    editor.wait_io().unwrap();
    assert_eq!(editor.buf().line_text(0), "needle");
    assert!(editor.message().contains("hit 1 of 1"));
}

/// Editing qualifiers (never part of the rank needle) must not clear the
/// ranked results: staleness compares the effective needle, not the raw
/// input (0051 §4: previous results stay until the new ranking lands).
#[test]
fn qualifier_edits_do_not_clear_ranked_results() {
    let mut editor = Editor::new(Buffer::from_text("x\n"));
    editor.open_picker(strop_picker::Listing::Search);
    let glue = editor.picker.active.as_mut().unwrap();
    glue.picker.append(vec![Item {
        badge: None,
        text: "src/a.rs:1 · hit".into(),
        payload: Payload::Grep {
            location: strop_core::workspace::ResourceLocation::local(
                editor.world.cwd.join("src/a.rs"),
            ),
            line: 1,
            col: 1,
            match_len: 3,
            line_text: "hit".into(),
        },
        facts: Default::default(),
    }]);
    // a parsed qualifier query: raw input differs from the rank needle
    glue.picker.inputs.search.set_text("language:rust");
    glue.picker.rank.needle_override = Some(String::new());
    let ranking = strop_picker::rank::rank(&glue.picker.filter_request(), || false)
        .unwrap()
        .unwrap();
    assert!(glue.picker.install_ranking(ranking));
    glue.ranker.ranked(String::new());
    // typing another qualifier leaves the needle unchanged
    glue.picker
        .inputs
        .search
        .set_text("language:rust path:src/");
    editor.request_picker_ranking();
    let glue = editor.picker.active.as_ref().unwrap();
    assert_eq!(
        glue.picker.rows.len(),
        1,
        "results stay while the effective needle is unchanged"
    );
}

#[test]
fn boolean_queries_search_through_the_engine_surface() {
    // 0063 §3: the Search surface accepts the Boolean grammar — the
    // gate that demanded a flat content expression was a migration
    // gap the replacement flow exposed.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "retry request\nretry only\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_search(false);
    editor.paste_bracketed("retry AND request");
    editor.wait_picker();
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_none(), "{:?}", picker.error);
    assert!(
        !picker.items.is_empty(),
        "the conjunction matches its line: {:?}",
        picker.items.iter().map(|i| &i.text).collect::<Vec<_>>()
    );
    let glue = editor.picker.active.as_ref().unwrap();
    assert!(glue.field_query.parsed().unwrap().boolean.is_some());
    assert_eq!(
        glue.field_query.status_row(),
        "",
        "a default search draws no status row"
    );
}

#[test]
fn boolean_negative_guards_narrow_the_engine_surface() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "retry request\nretry only\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    editor.open_search(false);
    editor.paste_bracketed("retry NOT request");
    editor.wait_picker();
    let picker = &editor.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_none(), "{:?}", picker.error);
    assert_eq!(picker.items.len(), 1, "only the unguarded line survives");
}
