//! Search-line contracts (0027 §1, issue 13; R5/R7): live incsearch
//! from the full saved origin, counts/registers surviving entry,
//! abort restoration of every selection and the viewport, and the
//! overlays that must NOT fire on a plain search. Real input paths; no
//! sleeps, filesystem fixtures or shell execution.

use super::*;

fn selection_pairs(e: &Editor) -> Vec<(usize, usize)> {
    std::iter::once(e.sels().primary())
        .chain(e.extra_selections().iter().copied())
        .map(|selection| (selection.anchor, selection.head))
        .collect()
}

#[test]
fn enter_uses_the_preview_origin_for_every_counted_cursor() {
    let mut e = Editor::new(Buffer::from_text("x hit y hit z hit\n"));
    e.sels_mut().plant_extra(6);
    e.feed_text("2/hi");
    assert_eq!(e.all_cursors(), vec![8, 14]);
    e.feed(Key::Enter);
    assert_eq!(e.all_cursors(), vec![8, 14]);
    assert_eq!(
        e.editing
            .repeat
            .last_search
            .as_ref()
            .map(|s| s.query.source()),
        Some("hi")
    );
    assert!(!e.cmdline.is_open());
    e.feed(Key::CtrlO);
    assert_eq!(e.head(), 8, "same-line dedup leaves the live position");
}

#[test]
fn escape_restores_all_anchors_duplicates_and_both_view_axes() {
    let text = "zero foo\none foo\ntwo\nthree\nfour\nfive far\n";
    let mut e = Editor::new(Buffer::from_text(text));
    e.sels_mut().stretch_primary(9, 10);
    e.sels_mut()
        .set_extra_selections(vec![strop_core::selection::Selection {
            anchor: 1,
            head: 2,
        }]);
    e.view_mut().view_top = 1;
    e.view_mut().hscroll = strop_core::id::DisplayColumn::new(3);
    let pairs = selection_pairs(&e);
    let origin = e.view().clone();
    e.feed_text("/far");
    assert_eq!(e.head(), text.find("far").unwrap());
    e.scroll_to_cursor(2);
    assert_ne!(e.view().view_top, origin.view_top);
    e.feed(Key::Esc);
    assert_eq!(selection_pairs(&e), pairs);
    assert_eq!(e.view().view_top, origin.view_top);
    assert_eq!(e.view().hscroll, origin.hscroll);
    assert!(!e.cmdline.is_open());
    assert_eq!(e.buf().text().to_string(), text);
}

#[test]
fn backspace_on_an_empty_line_and_escape_both_cancel_and_release_input() {
    for cancel in ["<bs>", "<esc>", "x<bs><bs>", "x<c-c>"] {
        let mut e = Editor::new(Buffer::from_text("foo\n"));
        e.feed_text("/");
        e.feed_text(cancel);
        assert!(!e.cmdline.is_open());
        e.feed_text("x");
        assert_eq!(e.buf().text().to_string(), "oo\n");
    }
}

#[test]
fn unmatched_and_invalid_queries_do_not_edit_or_leave_jumped_cursors() {
    for query in ["zz", "["] {
        let mut e = Editor::new(Buffer::from_text("aa foo\nbb\n"));
        e.feed_text("ll");
        let origin = selection_pairs(&e);
        e.feed_text("/");
        e.feed_text(query);
        assert_eq!(selection_pairs(&e), origin);
        e.feed(Key::Enter);
        assert_eq!(selection_pairs(&e), origin);
        assert_eq!(e.buf().text().to_string(), "aa foo\nbb\n");
        assert!(!e.world.message.is_empty());
        if query == "[" {
            assert!(e.editing.repeat.last_search.is_none());
        }
    }
}

#[test]
fn prompt_edit_cancel_matrix_uses_identical_modal_rules_on_all_surfaces() {
    for readonly in [false, true] {
        for visual in [false, true] {
            for open in [":", "/", "?", " |"] {
                let mut e = Editor::new(Buffer::from_text("a fx then fox\nother\n"));
                e.fixture_readonly(readonly);
                if visual {
                    e.feed_text("v");
                }
                let origin = selection_pairs(&e);
                e.feed_text(open);
                if readonly && open == " |" {
                    assert!(!e.cmdline.is_open());
                    assert!(!e.world.message.is_empty());
                    continue;
                }
                e.feed_text("fox<left><bs>");
                assert!(e.cmdline.text().ends_with("fx"));
                e.feed(Key::Esc);
                assert!(!e.cmdline.is_open());
                assert_eq!(selection_pairs(&e), origin);
                assert_eq!(e.buf().text().to_string(), "a fx then fox\nother\n");
                // Vim: `:` ends Visual mode (the range is typed for it);
                // the other prompts return to the selection.
                let expected = if visual && open != ":" {
                    Mode::Visual
                } else {
                    Mode::Normal
                };
                assert_eq!(e.world.mode, expected);
            }
        }
    }
}

#[test]
fn prompt_accept_matrix_reaches_ex_search_and_pipe_error_effects() {
    for readonly in [false, true] {
        for visual in [false, true] {
            for (keys, expected) in [(":2<cr>", 9), ("/foo<cr>", 5), ("?foo<cr>", 5)] {
                let mut e = Editor::new(Buffer::from_text("zero foo\nsecond\n"));
                e.fixture_readonly(readonly);
                if visual {
                    e.feed_text("v");
                }
                e.feed_text(keys);
                assert_eq!(e.head(), expected);
                assert!(!e.cmdline.is_open());
                assert_eq!(e.buf().text().to_string(), "zero foo\nsecond\n");
            }
        }
    }
    for visual in [false, true] {
        let mut e = Editor::new(Buffer::from_text("a\nb\n"));
        if visual {
            e.feed_text("vj");
        }
        e.feed_text(" |<cr>");
        assert!(!e.cmdline.is_open());
        assert_eq!(e.world.mode, Mode::Normal);
        assert!(!e.world.message.is_empty()); // pipe_run rejected the empty command
        assert_eq!(e.buf().text().to_string(), "a\nb\n");
    }
}

#[test]
fn ex_completion_updates_the_same_caret_used_by_later_typing() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text(":hel<tab>p");
    assert_eq!(e.cmdline.text(), ":helpp");
    e.feed_text("<bs><esc><esc>");
    assert_eq!(e.buf().text().to_string(), "x\n");
    assert!(!e.cmdline.is_open());
}

#[test]
fn plus_register_yank_takes_a_count() {
    let mut e = Editor::new(Buffer::from_text("hello world again\n"));
    e.feed_text("\"+2yw");
    assert_eq!(e.register(Some('+')).text, "hello world ");
    assert!(e.clipboard.write.is_some());
}

#[test]
fn a_file_outside_the_project_never_re_roots_files_search_or_terminals() {
    use strop_core::workspace::ResourceLocation;
    let fixture = tempfile::tempdir().unwrap();
    let project = fixture.path().join("workspace");
    let library = fixture.path().join("rustup/library/core/src");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(library.join("option.rs"), "pub enum Option<T> {}\n").unwrap();
    let mut editor = Editor::new_in(
        crate::editor::test_support::open_buffer(project.join("src/main.rs")).unwrap(),
        project.clone(),
    );
    let pinned = ResourceLocation::local(project.clone());
    assert_eq!(editor.current_workspace_root(), pinned);

    let outside = editor
        .world
        .docs
        .try_insert(crate::editor::document::Document::new(
            crate::editor::test_support::open_buffer(library.join("option.rs")).unwrap(),
        ))
        .unwrap();
    editor.switch_to(outside);
    assert_eq!(editor.current_workspace_root(), pinned);
    editor.open_picker(strop_picker::Listing::Files);
    assert_eq!(
        editor.picker.active.as_ref().unwrap().file_root.as_ref(),
        Some(&pinned)
    );
    editor.close_picker();
    editor.open_search(false);
    assert_eq!(editor.search_scope().unwrap().root, pinned);
    editor.close_picker();
    editor.feed_text(":pwd<cr>");
    assert_eq!(editor.world.message, project.display().to_string());

    editor.browse_directory(&library.to_string_lossy()).unwrap();
    editor.wait_io().unwrap();
    assert_eq!(
        editor.current_workspace_root(),
        ResourceLocation::local(library)
    );
}

#[test]
fn plain_search_and_nonsearch_bodies_never_leak_structural_overlays() {
    for (keys, pattern) in [
        (" |sed s/a/b/", None),
        (":w /etc", None),
        ("/const", Some("const")),
        ("?const", Some("const")),
        ("/", None),
    ] {
        let mut e = Editor::new(Buffer::from_text("alpha const void*);\nbeta\n"));
        e.feed_text(keys);
        assert_eq!(e.search_pattern(), pattern);
        assert!(e.preview().unwrap().is_none());
        assert!(e.find_candidates().is_none());
    }
    let mut e = Editor::new(Buffer::from_text("alpha const\n"));
    e.feed_text("/const<esc><esc>df");
    assert_eq!(
        e.find_candidates(),
        Some(FindPending {
            ch: 'f',
            backward: false
        })
    );
    e.feed_text("t");
    assert!(e.find_candidates().is_none());
}

#[test]
fn backward_and_wrapping_search_keep_preview_commit_and_jump_agreeing() {
    let mut e = Editor::new(Buffer::from_text("hit then end\n"));
    e.feed_text("$/hit");
    assert_eq!(e.head(), 0);
    e.feed(Key::Enter);
    assert_eq!(e.head(), 0);
    e.jump_back();
    assert_eq!(e.head(), 0, "the live same-line record replaces the origin");
    let mut e = Editor::new(Buffer::from_text("aa yy\nzz\n"));
    e.feed_text("G$");
    let origin = e.head();
    e.feed_text("?yy");
    assert_eq!(e.head(), 3);
    e.feed_text("<bs><bs>");
    assert_eq!(e.head(), origin);
}

#[test]
fn readonly_buffers_keep_live_search_and_enter_on_the_same_path() {
    let text = "zero foo\none foobar\n";
    let mut e = Editor::new(Buffer::from_text(text));
    e.fixture_readonly(true);
    e.feed_text("/foob");
    assert_eq!(e.head(), 13);
    e.feed(Key::Backspace);
    assert_eq!(e.head(), 5);
    e.feed(Key::Enter);
    assert_eq!(e.head(), 5);
    e.feed_text("G$?foo<cr>");
    assert_eq!(e.head(), 13);
    assert!(!e.cmdline.is_open());
    assert_eq!(e.buf().text().to_string(), text);
}

#[test]
fn document_switch_cancels_before_rebinding_and_never_executes_the_old_operator() {
    let mut e = Editor::new(Buffer::from_text("a foo\n"));
    let first = e.current();
    let other = e
        .world
        .docs
        .try_insert(Document::scratch(Buffer::from_text("different\n")))
        .unwrap();
    e.feed_text("d/foo");
    e.switch_to(other);
    assert!(!e.cmdline.is_open());
    assert_eq!(e.current(), other);
    e.feed(Key::Enter);
    assert_eq!(e.doc(first).buf().text().to_string(), "a foo\n");
    assert_eq!(e.buf().text().to_string(), "different\n");
}

// ---- the accepted/stale mutation boundary (Main's apply gateway) ----

fn insertion(at: usize, text: &str) -> Vec<strop_core::Replacement> {
    vec![strop_core::Replacement::new(
        strop_core::Range::charwise(at, at),
        text.to_owned(),
    )]
}

#[test]
fn accepted_origin_edit_restores_before_remapping_and_consumes_pending_operator() {
    let mut e = Editor::new(Buffer::from_text("a hit\n"));
    let doc = e.current();
    e.feed_text("d/hit");
    assert_eq!(e.head(), 2);
    e.apply(doc, e.buf().revision(), insertion(0, "X"), false)
        .unwrap();
    assert!(!e.cmdline.is_open());
    assert_eq!(
        e.head(),
        1,
        "map the origin at zero, not the incsearch hit at two"
    );
    e.feed(Key::Enter);
    assert_eq!(e.buf().text().to_string(), "Xa hit\n");
}

#[test]
fn stale_and_overlapping_batches_do_not_cancel_or_move_the_prompt() {
    let mut e = Editor::new(Buffer::from_text("a hit\n"));
    e.feed_text("d/hit");
    let doc = e.current();
    let revision = e.buf().revision();
    let wrong = strop_core::id::BufferRevision::new(revision.get() + 1);
    let origin = selection_pairs(&e);
    assert!(e.apply(doc, wrong, insertion(0, "X"), false).is_err());
    assert!(e.cmdline.is_open());
    assert_eq!(selection_pairs(&e), origin);
    let overlapping = vec![
        strop_core::Replacement::new(strop_core::Range::charwise(0, 3), "left".to_owned()),
        strop_core::Replacement::new(strop_core::Range::charwise(2, 4), "right".to_owned()),
    ];
    assert!(e.apply(doc, revision, overlapping, false).is_err());
    assert!(e.cmdline.is_open());
    assert_eq!(selection_pairs(&e), origin);
    assert_eq!(e.buf().text().to_string(), "a hit\n");
    e.feed(Key::Enter);
    assert_eq!(e.buf().text().to_string(), "hit\n");
}

#[test]
fn unrelated_document_commit_preserves_the_live_prompt_and_focus() {
    let mut e = Editor::new(Buffer::from_text("a hit\n"));
    let doc = e.current();
    let other = e
        .world
        .docs
        .try_insert(Document::scratch(Buffer::from_text("other\n")))
        .unwrap();
    e.feed_text("d/hit");
    let shown = selection_pairs(&e);
    e.apply(
        other,
        e.doc(other).buf().revision(),
        insertion(0, "X"),
        false,
    )
    .unwrap();
    assert_eq!(e.current(), doc);
    assert!(e.cmdline.is_open());
    assert_eq!(selection_pairs(&e), shown);
    assert_eq!(e.doc(other).buf().text().to_string(), "Xother\n");
    e.feed(Key::Enter);
    assert_eq!(e.buf().text().to_string(), "hit\n");
}

#[test]
fn equal_revision_and_reused_slot_cannot_accept_another_documents_prompt() {
    for reuse_slot in [false, true] {
        let mut e = Editor::new(Buffer::from_text("a hit\n"));
        let original = e.current();
        e.feed_text("d/hit");
        if reuse_slot {
            e.world.docs.remove(original);
        }
        let other = e
            .world
            .docs
            .try_insert(Document::scratch(Buffer::from_text("other\n")))
            .unwrap();
        // Simulate delivery that bypassed the normal switch hook; validity is
        // still checked at acceptance using generation-bearing DocumentId.
        e.view_mut().doc = other;
        e.feed(Key::Enter);
        assert!(!e.cmdline.is_open());
        assert_eq!(e.current(), other);
        assert_eq!(e.buf().text().to_string(), "other\n");
        if !reuse_slot {
            assert_eq!(e.doc(original).buf().text().to_string(), "a hit\n");
        }
    }
}
