use super::*;

#[test]
fn cursor_line_shows_eol_diagnostic() {
    let mut e = Editor::new(Buffer::from_text("let x = 1;\n"));
    let rel = "strop-eol-diag-test.rs";
    e.fixture_path(Some(rel.into()));
    e.fixture_insert_diagnostics(
        e.current(),
        crate::editor::DocumentDiagnostics {
            revision: e.buf().revision(),
            items: vec![strop_lsp::ResolvedDiag {
                line: strop_core::id::LineIndex::new(0),
                col: strop_core::id::ByteColumn::new(4),
                severity: strop_lsp::Severity::Error,
                end_line: strop_core::id::LineIndex::new(0),
                end_col: strop_core::id::ByteColumn::new(8),
                message: "mismatched types".into(),
            }],
        },
    );
    let frame = crate::frame_string(&mut e, 60, 10).unwrap();
    assert!(frame.contains("●"), "gutter sign: {frame}");
    assert!(frame.contains("▍ mismatched types"), "eol note: {frame}");
}

#[test]
fn diagnostics_use_gutter_and_eol_without_underlining_source_cells() {
    let mut e = Editor::new(Buffer::from_text("let x = 1;\n"));
    e.fixture_path(Some("strop-quiet-diag-test.rs".into()));
    e.fixture_insert_diagnostics(
        e.current(),
        crate::editor::DocumentDiagnostics {
            revision: e.buf().revision(),
            items: vec![strop_lsp::ResolvedDiag {
                line: strop_core::id::LineIndex::new(0),
                col: strop_core::id::ByteColumn::new(4),
                severity: strop_lsp::Severity::Error,
                end_line: strop_core::id::LineIndex::new(0),
                end_col: strop_core::id::ByteColumn::new(8),
                message: "mismatched types".into(),
            }],
        },
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 10)).unwrap();
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    let buffer = terminal.backend().buffer();

    let error = crate::tokens().severity(strop_paint::rows::diagnostics::DiagnosticSeverity::Error);
    assert_eq!(buffer[(0, 0)].symbol(), "●", "diagnostic gutter sign");
    assert_eq!(buffer[(0, 0)].fg, error);
    assert_eq!(buffer[(0, 0)].bg, crate::tokens().cursorline);
    assert_eq!(
        buffer[(3, 0)].bg,
        crate::style::color(crate::tokens().id.palette().accent)
    );
    let note = (0..60)
        .map(|x| &buffer[(x, 0)])
        .find(|cell| cell.symbol() == "▍")
        .expect("cursor-line diagnostic note");
    assert_eq!(note.fg, crate::tokens().dim(error));

    let gutter = e.left_inset(e.current()) as u16;
    assert_eq!(gutter, 6, "sign, three digits, the number gap");
    let source: String = (gutter..gutter + 10)
        .map(|x| buffer[(x, 0)].symbol())
        .collect();
    assert_eq!(source, "let x = 1;");
    for x in gutter..gutter + 10 {
        let cell = &buffer[(x, 0)];
        assert!(
            !cell.modifier.contains(ratatui::style::Modifier::UNDERLINED),
            "diagnostic underlined source cell {x}"
        );
        assert_eq!(
            cell.underline_color,
            ratatui::style::Color::Reset,
            "diagnostic colored source cell {x}'s underline"
        );
    }
}

#[test]
fn a_snippet_placeholder_paints_as_the_selection() {
    // 0069 D05: in Insert mode the active placeholder carries select_bg()
    // — the live fake-server capture must show it (the paint channel).
    use strop_engine::editor::completion::acceptance::SnippetStop;
    let mut e = Editor::new(Buffer::from_text("fn name(arg) {}\n"));
    e.feed(strop_core::frontend_input::Key::Char('i'));
    e.snippet_enter(vec![
        SnippetStop {
            index: 1,
            offsets: vec![(3, 7)],
        },
        SnippetStop {
            index: 2,
            offsets: vec![(8, 11)],
        },
        SnippetStop {
            index: 0,
            offsets: vec![(12, 12)],
        },
    ]);
    assert!(e.snippet_active());
    let mut terminal = viewport_terminal(30, 6);
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    let buffer = terminal.backend().buffer();
    let select = crate::tokens().selection;
    let painted: Vec<u16> = (0..30).filter(|x| buffer[(*x, 0)].bg == select).collect();
    // "fn name(arg) {}" — 6-cell gutter, "fn " (3), so "name" is cells 9..13
    assert_eq!(
        painted,
        [9, 10, 11, 12],
        "the placeholder carries select_bg()"
    );
}

#[test]
fn last_text_row_and_four_digit_gutter_keep_caret_alignment() {
    let mut e = Editor::new(Buffer::from_text(&"x\n".repeat(1001)));
    e.set_head(e.buf().line_start(1000));
    let mut terminal = viewport_terminal(12, 4);
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    assert_eq!(
        row_symbols(terminal.backend().buffer(), 0, 2, 8),
        [" ", "1", "0", "0", "1", " ", " ", "x"]
    );
    // the caret is allowed on the LAST text row (the old renderer hid it)
    terminal.backend_mut().assert_cursor_position((7, 2));
}

#[test]
fn typed_diff_rows_keep_fixed_numbers_and_scrolled_content() {
    let mut e = Editor::new(Buffer::from_text("scratch\n"));
    e.fixture_git_context();
    let hunk = strop_git::Hunk {
        kind: strop_git::HunkKind::Add,
        new_start: 1,
        new_count: 1,
        old_start: 0,
        old_count: 0,
        lines: vec![strop_git::DiffLine {
            origin: strop_git::LineOrigin::Addition,
            old_lineno: None,
            new_lineno: Some(1),
            text: "ab\t界e\u{301}\x1bZ".as_bytes().to_vec(),
            has_newline: true,
        }],
    };
    e.open_delta(
        "delta",
        crate::editor::PreparedDiff::new("abcdef".into(), vec![hunk]),
        None,
        None,
    );
    e.set_head(e.buf().line_start(2) + 10);
    let mut terminal = viewport_terminal(14, 6); // 10 fixed diff cells + 3 content + track
    terminal.draw(|f| crate::paint_editor(&mut e, f)).unwrap();
    assert_eq!(e.view().hscroll.get(), 6);
    assert_eq!(
        row_symbols(terminal.backend().buffer(), 0, 2, 14),
        ["▎", " ", " ", " ", " ", " ", " ", "1", " ", " ", "e\u{301}", "\u{fffd}", "Z", " "]
    );
    // the file's heading is laid out against the pane, not the line: its
    // rule fills the number gutter whatever the sideways scroll (0100)
    assert_eq!(
        row_symbols(terminal.backend().buffer(), 0, 0, 10),
        ["─", "─", "─", "─", "─", "─", "─", "─", "─", " "]
    );
    terminal.backend_mut().assert_cursor_position((12, 2));
}

#[test]
fn unattached_combining_cluster_cannot_rewrite_the_gutter() {
    let e = Editor::new(Buffer::from_text("\u{301}A\n"));
    let grid = clipped_row(&e, 0, 2, &super::super::RowStyle::default());
    // a zero-width cluster occupies no cell: A stays at cell 0 and the
    // second cell is blank — the cluster can never shift the row
    assert_eq!(row_symbols(&grid, 0, 0, 2), ["A", " "]);
    assert_eq!(
        e.buf().cell_col_with_tab(2usize, e.config().tab_size).get(),
        0
    );
}
