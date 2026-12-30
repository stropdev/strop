//! Frame-content regressions for engine behavior (0046): these tests
//! assert on rendered cell grids, and cell-grid production is the
//! binary's — so they live beside the renderer and drive the engine
//! through `strop_engine`'s public surface.
use strop_core::frontend_input::Key;
use strop_core::Buffer;

/// The tab glyph and the caret read the same layout, driven by the
/// editor's tab width.
#[test]
fn review_tab_glyph_and_caret_use_same_layout() {
    let mut e = crate::test_editor(Buffer::from_text("\tX\n"));
    e.feed_text("l");
    let backend = ratatui::backend::TestBackend::new(40, 8);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    let x_col = (0..40u16)
        .find(|x| terminal.backend().buffer()[(*x, 0)].symbol() == "X")
        .unwrap() as usize;
    // the contract: the glyph and the caret read the same layout,
    // driven by the editor's tab width
    let caret = e.left_inset(e.current())
        + e.buf()
            .cell_col_with_tab(e.head(), e.config().tab_size)
            .get();
    assert_eq!(x_col, caret, "rendered X and caret must agree after a tab");
}

#[test]
fn extra_cursors_render_without_panicking() {
    let mut e = crate::test_editor(Buffer::from_text("one\ntwo\nthree\n"));
    e.fixture_add_cursor_below();
    let frame = crate::frame_string(&mut e, 40, 10).unwrap();
    assert!(frame.contains("one") && frame.contains("two"));
}

/// `#1194`: unified `ExcerptSet` paints the `EXCERPT` mode chip, protected
/// `[x]` / `[ ]` seam headers, and `:w apply N` bottom row hints.
#[test]
fn excerpt_set_renders_chip_seams_source_lines_and_skip_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let file_a = dir.path().join("alpha.rs");
    let file_b = dir.path().join("beta.rs");
    std::fs::write(&file_a, "fn alpha() {}\n").unwrap();
    std::fs::write(&file_b, "fn beta() {}\n").unwrap();

    let mut e = crate::test_editor_in(Buffer::from_text(""), dir.path().to_owned());
    strop_engine::editor::excerpt::open_search_excerpt_set(
        &mut e,
        strop_engine::editor::excerpt::ExcerptOrigin::SearchCollection,
        "fn",
        vec![
            (strop_core::workspace::ResourceLocation::local(file_a), 0),
            (strop_core::workspace::ResourceLocation::local(file_b), 0),
        ],
        0,
    )
    .unwrap();

    let frame = crate::frame_string(&mut e, 90, 10).unwrap();
    assert!(frame.contains("[x] alpha.rs"), "seam a missing:\n{frame}");
    assert!(frame.contains("[x] beta.rs"), "seam b missing:\n{frame}");
    assert!(frame.contains("EXCERPT"), "EXCERPT chip missing:\n{frame}");
    assert!(frame.contains("apply 2"), "expected apply 2 hint:\n{frame}");

    // Toggle alpha.rs off -> `[ ] alpha.rs  · skipped` and `apply 1`.
    e.feed_text("ggx");
    let after = crate::frame_string(&mut e, 90, 10).unwrap();
    assert!(
        after.contains("[ ] alpha.rs  · skipped"),
        "skipped seam missing:\n{after}"
    );
    assert!(
        after.contains("apply 1"),
        "expected apply 1 hint after skip:\n{after}"
    );
}

/// AR01: paint is a readonly query. Repeated draws with no engine/view
/// change keep the view epoch, admit ZERO worker tickets (hunk/analysis/
/// preview/pair counters stay flat) and leave the viewport untouched.
#[test]
fn repeated_paint_without_change_admits_no_work_or_viewport_drift() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("probe.rs");
    std::fs::write(&path, "fn main() {\n    let x = (1);\n}\n").unwrap();
    let mut e = crate::test_editor(Buffer::from_text(""));
    e.open_fixture(&path).unwrap();
    e.wait_analysis();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 10)).unwrap();
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    e.wait_analysis();
    assert!(
        !e.analysis_pending_probe(),
        "work admitted by first paint drained"
    );
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    e.wait_analysis();
    let epoch = e.view_epoch();
    let admitted = e.admission_probe();
    let (top, origin, head) = (e.view().view_top, e.view().hscroll.get(), e.head());
    for _ in 0..5 {
        terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    }
    assert_eq!(e.view_epoch(), epoch, "unchanged repaints skip preparation");
    assert_eq!(
        e.admission_probe(),
        admitted,
        "unchanged repaints admit zero tickets"
    );
    assert!(
        !e.analysis_pending_probe(),
        "unchanged repaints admit no analysis"
    );
    assert_eq!(
        (e.view().view_top, e.view().hscroll.get(), e.head()),
        (top, origin, head)
    );
    // A real change re-arms preparation exactly once.
    e.feed(Key::Char('j'));
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    assert_ne!(e.view_epoch(), epoch);
    assert_ne!(e.head(), head);
}

/// AR03: an edit between preparation and paint leaves the published
/// window stale-keyed — a stale-revision viewport cannot act, and the
/// readonly paint cannot mutate engine state to cover for it.
#[test]
fn stale_prepared_window_reports_stale_and_paint_cannot_act() {
    let mut e = crate::test_editor(Buffer::from_text("one\ntwo\nthree\n"));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(40, 8)).unwrap();
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    let doc = e.current();
    let epoch = e.view_epoch();
    e.feed_text("x");
    let live = e.document(doc).map(|d| d.buf().revision()).unwrap();
    let prepared = &e.prepared_view().panes[0];
    assert!(
        prepared.is_stale(live),
        "prepared window keys the old revision"
    );
    let admitted = e.admission_probe();
    let (top, head) = (e.view().view_top, e.head());
    // The readonly paint itself (no preparation): no admission, no
    // viewport mutation, no selection/history effect.
    terminal
        .draw(|f| {
            crate::render(
                &strop_engine::editor::paint_view::view(&e),
                &mut Default::default(),
                f,
            );
        })
        .unwrap();
    assert_eq!(e.admission_probe(), admitted);
    assert_eq!((e.view().view_top, e.head()), (top, head));
    assert_eq!(e.view_epoch(), epoch, "paint never re-prepares");
    // The next admitted preparation re-keys the window.
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    assert!(!e.prepared_view().panes[0].is_stale(live));
    assert!(e.view_epoch().generation > epoch.generation);
}

#[test]
fn key_soup_never_panics() {
    // seeded LCG drives thousands of keystrokes across buffer shapes:
    // cursors, pickers, surfaces, undo — every path must stay total
    let keys =
        "hjklwbe0$GwWbBeEdyc><iIoOaAvVspPxXuQq ?%fFtT/\",.:;[]{}()m'rcnNZSL=+-_!@#^&*|~123456789 ";
    let shapes = ["", "x\n", "fn main() {\n    let x = 1;\n}\n", "a\nb\nc\n"];
    let mut state = 0x9e3779b97f4a7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for (round, shape) in shapes.iter().enumerate() {
        let mut e = crate::test_editor(Buffer::from_text(shape));
        for _ in 0..3000 {
            let c = keys.as_bytes()[(next() as usize) % keys.len()] as char;
            e.feed(Key::Char(c));
            if round % 3 == 0 && next() % 7 == 0 {
                e.feed(Key::Esc);
            }
            if next() % 11 == 0 {
                e.drain_picker();
                e.drain_git_jobs();
                e.drain_lsp();
                e.drain_clipboard();
            }
        }
        // a frame render must never panic either (cursor invariants)
        let _ = crate::frame_string(&mut e, 80, 24).unwrap();
    }
}

#[test]
fn blame_gutter_refuses_unsaved_shifted_lines() {
    use crate::git_fixtures::{editor_in, git_out, pump_ready};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git_out(root, &["init", "-q"]);
    git_out(root, &["config", "user.email", "t@t.t"]);
    git_out(root, &["config", "user.name", "t"]);
    let path = root.join("lines");
    std::fs::write(&path, "one\ntwo\nthree\nfour\nfive\n").unwrap();
    git_out(root, &["add", "lines"]);
    git_out(root, &["commit", "-qm", "c1"]);
    std::fs::write(&path, "one\ntwo\nTHREE\nfour\nfive\n").unwrap();
    git_out(root, &["commit", "-qam", "c2"]);
    let sha = git_out(root, &["rev-parse", "--short=7", "HEAD"]);
    let mut e = editor_in(root, "lines");
    e.feed_text(" gB");
    pump_ready(&mut e, |e| e.blame_gutter_for(e.first_doc()).is_some());
    let frame = crate::frame_string(&mut e, 100, 12).unwrap();
    assert!(
        frame
            .lines()
            .any(|l| l.contains(&sha) && l.contains("THREE")),
        "{frame}"
    );

    e.feed_text("ggddGoafter<esc>");
    assert_eq!(
        e.buf().text().to_string(),
        "two\nTHREE\nfour\nfive\nafter\n"
    );
    let frame = crate::frame_string(&mut e, 100, 12).unwrap();
    assert!(!frame.contains(&sha), "{frame}");
    e.feed_text("3G<cr>"); // the stale gutter's single-line card fallback
    let frame = crate::frame_string(&mut e, 100, 12).unwrap();
    assert!(frame.contains("save unsaved changes first"), "{frame}");
    assert!(!frame.contains(&sha), "{frame}");
    e.feed_text(" gB"); // toggle the existing gutter off, even while dirty
    e.feed_text(" gB"); // refuse to enable it over unsaved text
    let frame = crate::frame_string(&mut e, 100, 12).unwrap();
    assert!(frame.contains("save unsaved changes first"), "{frame}");
    assert!(!frame.contains(&sha), "{frame}");
}

/// Golden shape: the blame column renders per line.
#[test]
fn blame_gutter_renders() {
    use crate::git_fixtures::{fixture, git_out, pump_ready, settle};

    let (dir, mut e) = fixture();
    let root = dir.path().to_path_buf();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text(" gB");
    pump_ready(&mut e, |e| e.blame_gutter_for(e.first_doc()).is_some());
    let frame = crate::frame_string(&mut e, 100, 10).unwrap();
    let first_sha = git_out(&root, &["rev-parse", "HEAD~1"]);
    assert!(
        frame.contains(&format!("{} t ", &first_sha[..7])),
        "blame cell: {frame}"
    );
    assert!(
        frame.contains("fn a() {}"),
        "content still renders right of the gutter: {frame}"
    );
}

/// A remote file's search, yank, edit and readonly commands use the real
/// buffer, and the frame shows the remote identity.
#[test]
fn remote_search_yank_edit_and_readonly_commands_use_the_real_buffer() {
    use strop_engine::editor::test_support::remote::{io_editor as editor, open};
    use strop_engine::editor::DocumentSource;

    let mut editor = editor("origin\n");
    open(&mut editor, "first\nneedle detail\nlast\n");
    editor.feed_text("/needle<cr>yy");
    assert_eq!(editor.buf().line_of(editor.head()), 1);
    assert_eq!(editor.register(None).text, "needle detail\n");
    editor.feed_text("dd");
    assert_eq!(editor.buf().text(), "first\nlast\n");
    editor.feed_text(":view<cr>");
    assert!(editor.buf().readonly);
    editor.feed_text("u");
    assert_eq!(
        editor.buf().text(),
        "first\nlast\n",
        "readonly refuses edits"
    );
    assert!(editor.buf().path.is_none());
    assert!(matches!(editor.cur().source, DocumentSource::Remote(_)));
    editor.feed(Key::Esc);
    let frame = crate::frame_string(&mut editor, 100, 8).unwrap();
    assert!(frame.contains("ssh:fixture"));
    assert!(frame.contains("app.log"));
    assert!(frame.contains("[RO]"));
}

#[test]
fn narrow_remote_modeline_retains_source_identity_during_status_messages() {
    use strop_engine::editor::test_support::remote::{io_editor as editor, open};

    let mut editor = editor("origin\n");
    open(&mut editor, "remote contents\n");
    editor.set_message("an active operation has detailed status information ".repeat(8));
    let frame = crate::frame_string(&mut editor, 80, 8).unwrap();
    let modeline = frame.lines().last().unwrap();
    assert!(modeline.contains("ssh:fixture"), "{modeline}");
    assert!(modeline.contains("app.log"), "{modeline}");
}

/// regression (0.3.3 user crash): Space R, type a query, type more —
/// the respawn cleared items but not rows, and the replace renderer
/// indexed items[stale_row] → panic
#[test]
fn respawn_never_renders_stale_rows() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "alpha one\nalpha two\n").unwrap();
    std::fs::write(dir.path().join("b.txt"), "alpha three\n").unwrap();
    let mut e = crate::test_editor_in(Buffer::from_text("x\n"), dir.path().to_path_buf());
    e.open_search(true);

    e.feed_text("alpha");
    e.wait_picker();
    assert!(
        !e.picker().unwrap().picker.items.is_empty(),
        "rg delivered matches"
    );
    e.feed_text("b"); // respawn: items + rows both clear
    let frame = crate::frame_string(&mut e, 80, 20).unwrap();
    assert!(
        frame.contains("Find  alphab") && frame.contains("With"),
        "{frame}"
    );
    assert!(frame.contains("preparing results…"), "{frame}");
    assert!(
        !frame.contains("No matches") && !frame.contains("alpha one"),
        "{frame}"
    );
    e.wait_picker();
    let settled = crate::frame_string(&mut e, 80, 20).unwrap();
    assert!(settled.contains("No matches “alphab”"), "{settled}");
}

/// a bad filter must read as an error in the card, not a silent empty
/// list or a modeline flash (cleared on the next key)
#[test]
fn rg_error_is_sticky_in_the_card() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), "foo\n").unwrap();
    let mut e = crate::test_editor_in(Buffer::from_text("x\n"), dir.path().to_path_buf());
    e.open_search(true);
    // Semantic compilation belongs to the owned worker, never input/render.
    e.feed_text("foo glob:\"**/bad[\"");
    e.wait_picker();
    let err = e
        .picker()
        .unwrap()
        .picker
        .error
        .clone()
        .expect("query error captured");
    // navigation, not a query edit: the error survives (a query
    // edit clears it — the new search might be valid)
    e.feed(Key::Alt('n')); // field normal mode
    e.feed(Key::Char('j'));
    let frame = crate::frame_string(&mut e, 80, 20).unwrap();
    assert!(
        frame.contains(&err.chars().take(24).collect::<String>()),
        "error in the card: {frame}"
    );
}

#[test]
fn directory_metadata_preserves_unknown_zero_and_native_row_identity() {
    use strop_core::workspace::{
        DirectoryEntry, DirectorySnapshot, EntryKind, EntryName, ListingState, Observation,
        Permissions, ResourceLocation,
    };
    use strop_engine::editor::test_support::remote::snapshot_editor as editor;
    use strop_engine::editor::{Directory, Document};
    let entry = |name: &str, kind, permissions, size| {
        let mut observation = Observation::unknown(kind);
        observation.permissions = permissions;
        observation.size = size;
        DirectoryEntry {
            name: EntryName::new(name.into()).unwrap(),
            observation,
            error: None,
        }
    };
    let location = ResourceLocation::remote(
        strop_core::workspace::RemoteEndpoint::parse("ssh://fixture").unwrap(),
        "/repo".into(),
    );
    let directory = Directory::new(DirectorySnapshot {
        location,
        entries: vec![
            entry(
                "line\nbreak",
                EntryKind::SymbolicLink,
                Some(Permissions::new(0o777).unwrap()),
                Some(7),
            ),
            entry("missing", EntryKind::Unknown, None, None),
            entry(
                "zero",
                EntryKind::File,
                Some(Permissions::new(0).unwrap()),
                Some(0),
            ),
        ]
        .into(),
        state: ListingState::Complete,
    });
    let mut editor = editor("origin\n");
    let document = Document::directory(Buffer::from_text(&directory.text()), directory);
    let id = editor.admit_document(document).unwrap();
    editor.switch_to(id);
    let frame = crate::frame_string(&mut editor, 80, 10).unwrap();
    let missing = frame.lines().find(|line| line.contains("missing")).unwrap();
    let zero = frame.lines().find(|line| line.contains("zero")).unwrap();
    // unknown size and age read blank; a measured zero reads 0
    assert!(missing.trim_end().ends_with("missing"), "{missing}");
    assert!(zero.contains("  0  "), "{zero}");
    let text = editor.buf().text().to_string();
    let link = text.find("line\\nbreak").unwrap();
    editor.set_head(link);
    let source = editor
        .directory()
        .unwrap()
        .entry_location(strop_core::id::LineIndex::new(
            editor.buf().line_of(editor.head()),
        ))
        .unwrap();
    assert_eq!(source.path, std::path::Path::new("/repo/line\nbreak"));
    editor.feed_text("yy");
    assert_eq!(
        editor.register(None).text.matches('\n').count(),
        1,
        "a native newline never creates another actionable row"
    );
}

#[test]
fn last_search_highlights_persistently() {
    let mut e = crate::test_editor(Buffer::from_text("foo bar foo\n"));
    e.feed_text("/foo\r");
    // committed: no pending pattern, but hits must still compute
    assert!(e.search_pattern().is_none());
    assert_eq!(e.last_search().unwrap().query.source(), "foo");
    let frame = crate::frame_string(&mut e, 40, 8).unwrap();
    assert!(frame.contains("foo bar foo"));
}

#[test]
fn backward_prompt_is_present_in_the_actual_headless_frame() {
    let mut e = crate::test_editor(Buffer::from_text("foo\nbar\n"));
    e.feed_text("?ba");
    let frame = crate::frame_string(&mut e, 40, 8).unwrap();
    assert!(
        frame.contains("SEARCH    ?ba"),
        "the backward line is the bottom row with its pattern: {frame}"
    );
}

#[test]
fn pipe_line_is_the_bottom_row_on_normal_and_visual_surfaces() {
    for visual in [false, true] {
        let mut e = crate::test_editor(Buffer::from_text("unchanged\n"));
        if visual {
            e.feed_text("v");
        }
        e.feed_text(" |tr a-z A-Z");
        let frame = crate::frame_string(&mut e, 60, 10).unwrap();
        assert!(frame.contains("   PIPE     |tr a-z A-Z"), "{frame}");
        assert_eq!(e.buf().text().to_string(), "unchanged\n");
    }
}

#[test]
fn same_line_replacements_share_one_exact_styled_review() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "foo foo\n").unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), dir.path().to_path_buf());
    let source = editor.open_fixture(&path).unwrap();
    editor.open_search(true);
    editor.paste_bracketed("foo");
    editor.wait_picker();
    editor.feed(Key::Tab);
    editor.paste_bracketed("bar");
    editor.feed(Key::Enter);
    editor.wait_io().unwrap();
    let text = editor.buf().text().to_string();
    assert_eq!(text.matches("-foo foo").count(), 1, "{text}");
    assert_eq!(text.matches("+bar bar").count(), 1, "{text}");
    let removed = editor.buf().line_of(text.find("-foo foo").unwrap()) as u16;
    let added = editor.buf().line_of(text.find("+bar bar").unwrap()) as u16;
    let t = crate::tokens();
    for (width, prefix) in [(80, 10), (48, 2)] {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 24)).unwrap();
        terminal
            .draw(|frame| crate::paint_editor(&mut editor, frame))
            .unwrap();
        let grid = terminal.backend().buffer();
        let row = |y: u16| {
            (0..width)
                .map(|x| grid[(x, y)].symbol())
                .collect::<String>()
        };
        assert!(row(0).contains("2 in 1 file"));
        assert!(row(2).contains("+1 -1"));
        if width == 80 {
            assert_eq!(grid[(4, removed)].symbol(), "1");
            assert_eq!(grid[(8, removed)].symbol(), " ");
            assert_eq!(grid[(4, added)].symbol(), " ");
            assert_eq!(grid[(8, added)].symbol(), "1");
        }
        for (y, sign, tint, emphasis) in [
            (removed, "-", t.diff.del_bg, t.diff.del_strong_bg),
            (added, "+", t.diff.add_bg, t.diff.add_strong_bg),
        ] {
            assert_eq!(grid[(prefix, y)].symbol(), sign);
            assert_eq!(grid[(prefix, y)].bg, tint);
            assert_eq!(grid[(prefix + 1, y)].bg, emphasis);
            assert_eq!(grid[(prefix + 4, y)].bg, t.base);
            assert_eq!(grid[(prefix + 5, y)].bg, emphasis);
        }
    }
    editor.feed(Key::Enter);
    assert_eq!(editor.doc(source).buf().text().to_string(), "bar bar\n");
}

#[test]
fn search_keeps_outer_geometry_and_recovers_active_field_after_tiny_resize() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.txt");
    let text = "needle\n".repeat(40);
    std::fs::write(&path, &text).unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.open_search(false);
    editor.paste_bracketed("needle");
    editor.wait_picker();
    for _ in 0..20 {
        editor.feed(Key::Down);
    }
    for (width, height) in [(140, 40), (100, 30), (80, 24)] {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| crate::paint_editor(&mut editor, frame))
            .unwrap();
        let before = terminal.backend().buffer().clone();
        editor.feed(Key::CtrlT);
        terminal
            .draw(|frame| crate::paint_editor(&mut editor, frame))
            .unwrap();
        let after = terminal.backend().buffer();
        assert_eq!(before[(1, 0)].symbol(), "s");
        assert_eq!(after[(1, 0)].symbol(), "r");
        for (x, y) in [(width - 2, 0), (1, height - 2), (width - 2, height - 2)] {
            assert_eq!(before[(x, y)].symbol(), after[(x, y)].symbol());
        }
        assert_eq!(editor.picker().unwrap().picker.selected, 20);
        editor.feed(Key::CtrlT);
    }
    editor.feed(Key::CtrlT);
    editor.paste_bracketed("replacement");
    let top = editor.picker().unwrap().picker.scroll_top;
    let tiny = crate::frame_string(&mut editor, 12, 4).unwrap();
    assert!(tiny.contains("With"), "{tiny}");
    assert_eq!(editor.picker().unwrap().picker.scroll_top, top);
    for (width, height) in [(1, 1), (2, 2), (3, 3), (140, 40)] {
        crate::frame_string(&mut editor, width, height).unwrap();
    }
    let restored = crate::frame_string(&mut editor, 140, 40).unwrap();
    assert!(restored.contains("replacement"), "{restored}");
    assert_eq!(editor.picker().unwrap().picker.selected, 20);
}

/// The frame's focus facts decide the layer bounds and the caret from a
/// hand-built `View`: no `Editor` is built.
#[test]
fn the_focus_facts_place_the_layers_and_the_caret_without_an_editor() {
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;
    use ratatui::Terminal;
    use strop_engine::view::{Cards, Focus, PaneLayout, TabLine, View};
    use strop_engine::view::{CellRect, ViewGeometry};
    let cell = |x, y, width, height| CellRect {
        x,
        y,
        width,
        height,
    };
    let layout = PaneLayout {
        active: 1,
        panes: vec![cell(0, 1, 10, 8), cell(11, 1, 9, 8)],
        dividers: vec![cell(10, 1, 1, 8)],
    };
    let area = Rect::new(0, 0, 20, 10);
    assert_eq!(
        crate::buffer::active_area(&layout, area),
        Rect::new(11, 1, 9, 8)
    );
    assert_eq!(
        crate::buffer::layer_bounds(&layout, area),
        Rect::new(0, 0, 20, 9)
    );
    assert_eq!(
        crate::buffer::active_area(&PaneLayout::default(), area),
        Rect::new(0, 0, 0, 0)
    );
    let view = View {
        tab_line: TabLine::default(),
        bottom: None,
        cmdline: None,
        echo: None,
        caret: Some((3, 2)),
        cards: Cards::default(),
        which_key: None,
        completion: None,
        focus: Focus {
            source_position: false,
            geometry: ViewGeometry {
                columns: 20,
                rows: 10,
            },
            theme: strop_core::theme::ThemeId::Copper,
            text_input: false,
            active: None,
            picker: None,
            layout,
        },
        has_panes: true,
        now: 0,
        picker: None,
        undo: None,
        panes: Vec::new(),
    };
    let mut terminal = Terminal::new(TestBackend::new(20, 10)).unwrap();
    let mut cursor = None;
    let mut at = None;
    terminal
        .draw(|frame| at = crate::place_buffer_cursor(&view, frame, &mut cursor))
        .unwrap();
    assert_eq!(at, Some((3, 2)));
    // the native cursor goes where the caret cell is
    assert_eq!(cursor, Some((3, 2)));
}
