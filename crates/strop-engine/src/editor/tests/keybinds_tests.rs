use super::*;

#[test]
fn marks_set_and_jump() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first.txt");
    let second = directory.path().join("second.txt");
    std::fs::write(&first, "one\ntwo\nthree\n").unwrap();
    std::fs::write(&second, "alpha\nbeta\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(&first).unwrap());
    e.feed_text("jj"); // line 3
    e.feed_text("gmb"); // mark b here
    e.feed_text(&format!(":e {}<cr>", second.display()));
    e.wait_io().unwrap();
    assert_eq!(e.buf().path.as_deref(), Some(second.as_path()));
    e.feed_text("'b"); // jump back to mark
    assert_eq!(e.buf().path.as_deref(), Some(first.as_path()));
    assert_eq!(e.buf().line_of(e.head()), 2);
}

#[test]
fn pathless_save_is_an_error_not_a_lie() {
    // 0015: :w on a scratch must never report "written"
    let mut e = Editor::new(Buffer::from_text("unsaved\n"));
    e.feed_text(":w\r");
    assert!(e.message.contains("no file name"), "{}", e.message);
    // :wq must not close the dirty scratch either
    e.feed_text(":wq\r");
    assert_eq!(e.buf().text().to_string(), "unsaved\n");
    // :w {path} names it and persists
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("named.txt");
    e.feed_text(&format!(":w {}\r", p.display()));
    e.wait_io().unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "unsaved\n");
    assert_eq!(e.buf().path.as_deref(), Some(p.as_path()));
}

#[test]
fn failed_pipe_never_touches_the_source() {
    // 0015: `| false` preserves the range; stderr explains itself
    let mut e = Editor::new(Buffer::from_text("keep me\n"));
    e.feed_text("V");
    e.feed_text(" |false");
    e.feed(strop_core::frontend_input::Key::Enter);
    let result = e.recv_shell(crate::editor::test_support::PATIENCE).unwrap();
    e.handle_shell_result(result);
    assert_eq!(e.buf().text().to_string(), "keep me\n");
    assert!(e.message.starts_with("pipe failed"), "{}", e.message);
}
fn tall_editor() -> Editor {
    let text: String = (1..=100).map(|i| format!("line {i:03}\n")).collect();
    let mut e = Editor::new(Buffer::from_text(&text));
    e.view_rows = 20;
    e
}

#[test]
fn ctrl_d_u_scroll_half_pages() {
    let mut e = tall_editor();
    e.feed_text("<c-d>");
    assert_eq!(e.buf().line_of(e.head()), 10);
    e.feed_text("<c-u>");
    assert_eq!(e.buf().line_of(e.head()), 0);
    // a pending count is the scroll size (vim)
    e.feed_text("5<c-d>");
    assert_eq!(e.buf().line_of(e.head()), 5);
}

#[test]
fn view_place_centers_and_edges() {
    let mut e = tall_editor();
    e.feed_text("50G");
    e.view_place('z');
    let line = e.buf().line_of(e.head());
    assert_eq!(e.view_top() + 10, line);
    e.view_place('t');
    assert_eq!(e.view_top(), line);
    e.view_place('b');
    assert_eq!(e.view_top() + 20, line + 1);
}

#[test]
fn visible_jumps_and_counts() {
    let mut e = tall_editor();
    e.set_head(e.buf().line_start(30));
    e.view_mut().view_top = 30;
    e.feed_text("H");
    assert_eq!(e.buf().line_of(e.head()), 30);
    e.feed_text("3L");
    assert_eq!(e.buf().line_of(e.head()), 30 + 20 - 1 - 2);
    e.feed_text("M");
    assert_eq!(e.buf().line_of(e.head()), 30 + 9);
}

#[test]
fn gv_reselects_and_gi_reinserts() {
    let mut e = Editor::new(Buffer::from_text("hello world\nsecond\n"));
    e.feed_text("vll");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("gv");
    assert_eq!(e.mode, crate::editor::Mode::Visual);
    let p = e.sels().primary();
    assert_eq!((p.anchor.min(p.head), p.anchor.max(p.head)), (0, 2));
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("2Gix");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("gg");
    e.feed_text("gi");
    assert_eq!(e.mode, crate::editor::Mode::Insert);
    assert_eq!(e.buf().line_of(e.head()), 1);
}

#[test]
fn alternate_buffer_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "aaa\n").unwrap();
    std::fs::write(&b, "bbb\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(a.to_str().unwrap()).unwrap());
    e.feed_text(&format!(":e {}\r", b.display()));
    e.wait_io().unwrap();
    assert!(e.buf().path.as_deref().unwrap().ends_with("b.txt"));
    e.feed_text("<c-^>");
    assert!(e.buf().path.as_deref().unwrap().ends_with("a.txt"));
    e.feed_text("<c-^>");
    assert!(e.buf().path.as_deref().unwrap().ends_with("b.txt"));
}
#[test]
fn diagnostic_jumps_wrap() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("d.txt");
    std::fs::write(&p, "aaa\nbbb\nccc\nddd\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(p.to_str().unwrap()).unwrap());
    e.cwd = dir.path().to_path_buf();
    let mk = |line: usize, msg: &str| strop_lsp::ResolvedDiag {
        line: strop_core::id::LineIndex::new(line),
        col: strop_core::id::ByteColumn::new(0),
        end_line: strop_core::id::LineIndex::new(line),
        end_col: strop_core::id::ByteColumn::new(1),
        severity: strop_lsp::Severity::Error,
        message: msg.into(),
    };
    e.diags.insert(
        e.current(),
        crate::editor::DocumentDiagnostics {
            revision: e.buf().revision(),
            items: vec![mk(1, "second"), mk(3, "fourth")],
        },
    );
    e.feed_text("]d");
    assert_eq!(e.buf().line_of(e.head()), 1);
    e.feed_text("]d");
    assert_eq!(e.buf().line_of(e.head()), 3);
    e.feed_text("]d"); // wraps to the first
    assert_eq!(e.buf().line_of(e.head()), 1);
    e.feed_text("[d"); // wraps back to the last
    assert_eq!(e.buf().line_of(e.head()), 3);
}
#[test]
fn a_cli_opened_missing_file_saves_under_the_editor_cwd() {
    // field report: `strop <new-file>` refused the first save with
    // "InvalidPath: an absolute non-control resource path is required".
    // The CLI open keeps the relative name it was given; the store guard
    // requires an absolute target, so the save admission must resolve it
    // against the editor's cwd — not the process cwd (tests never write
    // outside the tempdir).
    let dir = tempfile::tempdir().unwrap();
    let name = std::path::PathBuf::from("missing-file.txt");
    let buffer = Buffer::from_read(name.clone(), ropey::Rope::new(), None, name, true);
    let mut e = Editor::new_in(buffer, dir.path().to_path_buf());
    e.feed_text("ibrand new text");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text(":w\r");
    e.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("missing-file.txt")).unwrap(),
        "brand new text"
    );
    assert_eq!(e.message(), "written");
    assert!(!e.buf().is_dirty());
}

#[test]
fn write_to_path_respects_overwrite_policy() {
    // 0020 §1: ordinary :w existing refuses; :w! forces; a failed
    // write leaves path/dirty untouched
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "content a\n").unwrap();
    std::fs::write(&b, "content b\n").unwrap();
    let mut e = Editor::new(crate::editor::test_support::open_buffer(a.to_str().unwrap()).unwrap());
    e.feed_text("ix");
    e.feed(strop_core::frontend_input::Key::Esc);
    // ordinary :w b.txt — b exists: refused, b unchanged
    e.feed_text(&format!(":w {}\r", b.display()));
    e.wait_io().unwrap();
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "content b\n");
    assert!(e.buf().path.as_deref().unwrap().ends_with("a.txt"));
    assert!(e.buf().is_dirty());
    // :w! b.txt — forced
    e.feed_text(&format!(":w! {}\r", b.display()));
    e.wait_io().unwrap();
    assert!(std::fs::read_to_string(&b)
        .unwrap()
        .starts_with("xcontent a"));
    assert!(e.buf().path.as_deref().unwrap().ends_with("b.txt"));
    assert!(!e.buf().is_dirty());
    // a failed write (unwritable dir) keeps identity
    e.feed_text("iy");
    e.feed(strop_core::frontend_input::Key::Esc);
    let missing = dir.path().join("missing").join("q.txt");
    e.feed_text(&format!(":w {}<cr>", missing.display()));
    e.wait_io().unwrap();
    assert!(e.buf().path.as_deref().unwrap().ends_with("b.txt"));
    assert!(e.buf().is_dirty());
}

#[test]
fn grep_respawns_reach_the_production_event_source() {
    // 0020 §2: connect_events + query edits — results must arrive
    // through Event (the 0.9.0 silent-drop regression), and a
    // stale generation's messages are ignored
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hit.txt"), "needle here\n").unwrap();
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.cwd = dir.path().to_path_buf();
    let (tx, rx) = crate::editor::events::channel();
    e.connect_events(crate::editor::events::TestLane::arc(tx));
    e.open_picker(strop_picker::Listing::Search);
    // type the query: respawns flow through the forwarded channel
    for c in "needle".chars() {
        e.feed(strop_core::frontend_input::Key::Char(c));
    }
    // pump the PRODUCTION event source until Done (bounded)
    let deadline = std::time::Instant::now() + crate::editor::test_support::PATIENCE;
    let mut saw_hit = false;
    let mut done = false;
    while std::time::Instant::now() < deadline && !done {
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(ev) => {
                e.handle_app_event(ev);
                let glue = e.picker.as_ref().unwrap();
                saw_hit = saw_hit
                    || glue
                        .picker
                        .rows
                        .iter()
                        .any(|row| glue.picker.items[row.item].text.contains("hit.txt"));
                done = !glue.picker.streaming && glue.rank_pending.is_none();
            }
            Err(crate::editor::events::RecvTimeoutError::Timeout) => {}
            Err(crate::editor::events::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(saw_hit, "grep results arrived through Event");
    assert!(done, "the stream completed");
    // a superseded request's messages are dropped at the handler
    let before = e.picker.as_ref().unwrap().picker.rows.len();
    let stale = strop_core::worker::Ticket {
        request: strop_core::worker::WorkerId::new(u64::MAX), // never allocated
        key: crate::editor::picker::PickerKey {
            picker: e.picker.as_ref().unwrap().id,
            cwd: e.cwd.clone(),
        },
    };
    e.handle_app_event(crate::editor::events::Completion::Stream(
        crate::editor::picker::PickerEvent {
            ticket: stale,
            msg: strop_picker::PickerMsg::Items(
                vec![strop_picker::Item {
                    badge: None,
                    text: "STALE".into(),
                    payload: strop_picker::Payload::Buffer(*e.mru.first().unwrap()),
                    facts: Default::default(),
                }]
                .into(),
            ),
        },
    ));
    assert_eq!(e.picker.as_ref().unwrap().picker.rows.len(), before);
}

#[test]
fn project_replace_is_byte_exact_past_multibyte() {
    // 0020 §3: é before the match must not break verification
    let mut e = Editor::new(Buffer::from_text("éé foo\n"));
    let id = e.current();
    let hits = vec![crate::editor::picker::ReplacementHit {
        line: 1,
        col: 6,
        match_len: 3,
        text: "éé foo".into(),
    }];
    let (applied, _, stale) = e.replace_in_buffer_pub(id, &hits, "bar");
    assert_eq!((applied, stale), (1, 0));
    assert_eq!(e.buf().text().to_string(), "éé bar\n");
    // and inside the match itself
    let mut e = Editor::new(Buffer::from_text("féé and féé\n"));
    let id = e.current();
    let hits = vec![crate::editor::picker::ReplacementHit {
        line: 1,
        col: 1,
        match_len: 5,
        text: "féé and féé".into(),
    }];
    let (applied, _, stale) = e.replace_in_buffer_pub(id, &hits, "x");
    assert_eq!((applied, stale), (1, 0));
    assert_eq!(e.buf().text().to_string(), "x and féé\n");
}

#[test]
fn failed_open_keeps_the_scratch_document() {
    // 0020 §11: :e on a directory errors and the scratch stays current
    let mut e = Editor::new(Buffer::from_text(""));
    let dir = tempfile::tempdir().unwrap();
    e.feed_text(&format!(":e {}\r", dir.path().display()));
    assert!(
        e.message.contains("error")
            || e.message.contains("Is a directory")
            || !e.message.is_empty()
    );
    // the editor still has a live current document (no panic on render)
    let _ = e.buf();
    assert_eq!(e.docs.len(), 1);
}
#[test]
fn edits_map_marks_jumps_and_other_panes() {
    // 0020 §14: one document in two panes + a mark; an edit above
    // the anchors moves ALL of them
    let mut e = Editor::new(Buffer::from_text("aaa\nbbb TARGET\nccc\n"));
    e.feed_text("jgma"); // mark a on the TARGET line
    e.feed_text(":vs<cr>"); // second pane, same doc (cursor on TARGET)
    e.feed_text(" w1"); // back to pane 1
    e.feed_text("ggOheader");
    e.feed(strop_core::frontend_input::Key::Esc);
    // the mark moved from line 1 to line 2
    let (_, mpos) = e.places.marks[&'a'];
    assert_eq!(e.buf().line_of(mpos), 2);
    // pane 2's cursor tracked the edit: still on TARGET (line 2 now)
    let pane2 = &e.panes[1];
    assert_eq!(e.buf().line_of(pane2.sels.primary().head), 2);
    assert!(e
        .buf()
        .text()
        .byte_slice(e.buf().line_start(2)..e.buf().line_end(2))
        .to_string()
        .contains("TARGET"));
}
#[test]
fn incremental_syntax_equals_fresh_parse() {
    // 0022 §1's contract: after every edit transaction, the kept
    // tree's spans equal a from-scratch parse — property corpus
    let scripts: Vec<Vec<&str>> = vec![
        vec!["ix", "<esc>", "u", "<c-r>", "dd", "u"],
        vec!["ofn main() {", "<esc>", "ciwrun", "<esc>", "u", "yyP"],
        vec!["dw", "u", "ciwasync", "<esc>", "3x", "u"],
    ];
    for script in scripts {
        let mut e = Editor::new(Buffer::from_text("fn demo() {\n    let x = 1;\n}\n"));
        e.fixture_path(Some(std::path::PathBuf::from("/tmp/demo.rs")));
        // warm the tree BEFORE edits — without this the test passes
        // trivially through the full-parse fallback
        e.analysis_fixture().unwrap();
        for keys in &script {
            match *keys {
                "<esc>" => e.feed(strop_core::frontend_input::Key::Esc),
                "<c-r>" => e.feed(strop_core::frontend_input::Key::CtrlR),
                k => e.feed_text(k),
            }
        }
        let revision = e.buf().revision();
        let rope = e.buf().text().clone();
        let len = e.buf().len_bytes();
        // incremental: the kept tree + lazy reparse
        let inc = e.analysis_fixture().unwrap().spans.clone();
        // fresh: no old tree at all
        let mut fresh = strop_syntax::Highlighter::for_path(
            std::path::Path::new("/tmp/demo.rs"),
            &rope,
            &e.analysis.queries,
        )
        .unwrap();
        let expected = fresh.highlight(&rope, revision, 0, len).unwrap();
        assert_eq!(
            inc, expected,
            "script {script:?}: incremental spans diverged"
        );
    }
}

#[test]
fn a_mark_inside_a_deleted_word_collapses_to_its_start_and_is_not_removed() {
    // POS-5: only a wholly deleted line removes a mark; `0dw` takes the start
    // of a line and leaves the rest of it. (Neovim keeps the column instead,
    // so this is an engine case, not a comparison case.)
    let mut e = Editor::new(Buffer::from_text("alpha beta\ngamma\n"));
    e.feed_text("ll");
    e.feed_text("gma");
    e.feed_text("0dw");
    e.feed_text("gg`ax");
    assert_eq!(e.buf().text().to_string(), "eta\ngamma\n");
}

#[test]
fn readonly_terminal_split() {
    let mut e = Editor::new(Buffer::from_text("source\n"));
    e.fixture_readonly(true);
    let source = e.current();
    e.feed_text(" t");
    assert_eq!(e.panes.len(), 2);
    assert_ne!(e.current(), source);
    assert!(e.terminal_document(e.current()).is_some());
    assert!(e.terminal_input_active());
    assert!(e.doc(source).buf().readonly);
    assert_eq!(e.doc(source).buf().text(), "source\n");
}

#[test]
fn readonly_workspace_symbols() {
    let directory = tempfile::tempdir().unwrap();
    let mut e = Editor::new_in(
        Buffer::from_text("source\n"),
        directory.path().to_path_buf(),
    );
    e.fixture_readonly(true);
    e.feed_text(" S");
    e.wait_picker();
    assert_eq!(
        e.picker().map(|glue| glue.picker.kind),
        Some(strop_picker::Kind::WorkspaceSymbols)
    );
    assert!(e.buf().readonly);
    assert_eq!(e.buf().text(), "source\n");
}

#[test]
fn readonly_selection_drop() {
    let mut e = Editor::new(Buffer::from_text("one two\n"));
    e.fixture_readonly(true);
    e.sels_mut().plant_extra(4);
    assert_eq!(e.sels().count(), 2);
    e.feed_text(" mx");
    assert_eq!(e.sels().count(), 1);
    assert_eq!(e.head(), 4);
    assert_eq!(e.buf().text(), "one two\n");
    assert!(!e.buf().is_dirty());
}

#[test]
fn readonly_occurrences_can_be_selected_but_not_deleted() {
    let mut e = Editor::new(Buffer::from_text("foo foo foo\n"));
    e.fixture_readonly(true);
    e.feed_text("gbgb");
    assert_eq!(e.mode, Mode::Visual);
    assert_eq!(e.sels().count(), 2);
    e.feed_text(" mx");
    assert_eq!(e.sels().count(), 1);
    e.feed_text("gB");
    assert_eq!(e.sels().count(), 2);
    e.feed_text("d");
    assert!(e.message.contains("readonly"), "{}", e.message);
    assert_eq!(e.buf().text(), "foo foo foo\n");
    assert!(!e.buf().is_dirty());
}

#[test]
fn readonly_navigation_and_replayed_edits_check_the_resolved_operation() {
    let mut e = Editor::new(Buffer::from_text("xaxax\n"));
    e.fixture_readonly(true);
    e.feed_text("fa;");
    assert_eq!(e.head(), 3);
    e.feed_text(",");
    assert_eq!(e.head(), 1);
    e.feed_text("0\"ayl");
    e.feed_text("@a");
    assert!(e.message.contains("readonly"), "{}", e.message);
    assert_eq!(e.buf().text(), "xaxax\n");
    assert!(!e.buf().is_dirty());
}

#[test]
fn readonly_write_quit_refuses_a_dirty_buffer() {
    let mut e = Editor::new(Buffer::from_text("old\n"));
    e.feed_text("Inew <esc>");
    assert!(e.buf().is_dirty());
    e.fixture_readonly(true);
    e.feed_text("ZZ");
    assert!(!e.should_quit);
    assert!(e.message.contains("readonly"), "{}", e.message);
    assert_eq!(e.buf().text(), "new old\n");
}
