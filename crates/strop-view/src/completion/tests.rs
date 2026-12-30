use super::*;
use ratatui::backend::{Backend, TestBackend};
use ratatui::buffer::Buffer as Grid;
use strop_core::Buffer;
use strop_engine::editor::events;
use strop_engine::editor::Editor;
use strop_engine::view::{CompletionItem, DocumentationView, ProviderLine};

fn fixture(text: &str, keys: &str) -> Editor {
    let mut editor = crate::test_editor_in(Buffer::from_text(text), "/completion-cells".into());
    let (sender, receiver) = events::channel();
    editor.connect_events(strop_engine::editor::events::TestLane::arc(sender));
    editor.feed_text(keys);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while editor
        .completion_menu()
        .is_none_or(|menu| menu.selected().is_none())
    {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(!remaining.is_zero(), "completion never became selectable");
        editor.handle_app_event(receiver.recv_timeout(remaining).unwrap());
    }
    editor
}

fn t() -> Tokens {
    crate::tokens()
}

#[test]
fn kind_and_source_colors_reuse_picker_families() {
    let t = t();
    assert_eq!(t.kind("func"), t.syn.function);
    assert_eq!(t.kind("ctor"), t.syn.function);
    assert_eq!(t.kind("class"), t.syn.r#type);
    assert_eq!(t.kind("type"), t.syn.r#type);
    assert_eq!(t.kind("var"), t.syn.string);
    assert_eq!(t.kind("mod"), t.syn.namespace);
    assert_eq!(t.kind("word"), t.secondary);
    assert_eq!(t.source("lsp"), t.syn.r#type);
    assert_eq!(t.source("buf"), t.syn.string);
}

#[test]
fn selected_word_cells_keep_prefix_hierarchy_and_real_unicode_anchor() {
    let mut editor = fixture("界界response 界界result\n\t界界re\n", "G$a<c-n>");
    let mut terminal = ratatui::Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(&mut editor, frame))
        .unwrap();
    let caret = terminal.backend_mut().get_cursor_position().unwrap();
    let grid = terminal.backend().buffer();
    // Row caret.y + 1 is the top hairline rule (#1192); candidates start on caret.y + 2.
    let label = caret.x - 6;
    let row = caret.y + 2;
    assert_eq!(grid[(label - 2, row)].symbol(), "▌");
    let mut column = label - 2;
    while column < label + 30 {
        let cell = &grid[(column, row)];
        assert_eq!(cell.bg, t().raised, "selection band at {column}");
        // A wide glyph paints its covered cell; TestBackend stores a reset
        // placeholder there, just as the canonical frame dumper accounts for.
        column += Span::raw(cell.symbol()).width().max(1) as u16;
    }
    assert_eq!(grid[(label, row)].symbol(), "界");
    assert_eq!(grid[(label + 4, row)].symbol(), "r");
    assert_eq!(grid[(label + 5, row)].symbol(), "e");
    for column in [label, label + 2, label + 4, label + 5] {
        assert_eq!(grid[(column, row)].fg, t().text);
        assert!(grid[(column, row)].modifier.contains(Modifier::BOLD));
    }
    assert_eq!(grid[(label + 6, row)].fg, t().text);
    assert!(!grid[(label + 6, row)].modifier.contains(Modifier::BOLD));
    assert_eq!(
        editor.buf().text().to_string(),
        "界界response 界界result\n\t界界re\n"
    );
}

#[test]
fn narrow_split_and_bottom_edge_keep_card_inside_owning_pane_off_caret() {
    for (columns, rows, text, keys, above) in [
        (26, 12, "response result\nre\n", "G$a<c-n>", false),
        (100, 16, "response result\nre\n", ":vs<cr>G$a<c-n>", false),
        (
            60,
            10,
            "response result\n\n\n\n\n\n\nre\n",
            "G$a<c-n>",
            true,
        ),
    ] {
        let mut editor = fixture(text, keys);
        let mut terminal = ratatui::Terminal::new(TestBackend::new(columns, rows)).unwrap();
        terminal
            .draw(|frame| crate::paint_editor(&mut editor, frame))
            .unwrap();
        let caret = terminal.backend_mut().get_cursor_position().unwrap();
        let pane = editor.prepared_view().panes[editor.active_pane()].rect;
        let grid = terminal.backend().buffer();
        let mut selected_cells = Vec::new();
        for y in 0..rows {
            for x in 0..columns {
                if grid[(x, y)].bg == t().raised {
                    selected_cells.push((x, y));
                }
            }
        }
        let &(first, selected_row) = selected_cells.first().unwrap();
        assert_eq!(grid[(first, selected_row)].symbol(), "▌");
        assert_eq!(selected_row < caret.y, above);
        for (x, y) in selected_cells {
            assert!(x >= pane.x && x < pane.x + pane.width - 1);
            assert!(y >= pane.y && y < pane.y + pane.height);
            assert_ne!(y, caret.y, "completion must leave the typed line visible");
        }
        let line = row_text(grid, selected_row);
        assert!(line.contains("word"), "{line}");
        assert!(!line.contains("buf"), "{line}");
        assert_eq!(editor.buf().text().to_string(), text);
    }
}

fn row_text(grid: &Grid, row: u16) -> String {
    crate::row_symbols(grid, row).collect()
}

fn draw(menu: &CompletionView, size: (u16, u16), caret: (u16, u16)) -> Grid {
    draw_in(&t(), menu, size, caret)
}

fn plate(name: &str, menu: &CompletionView, size: (u16, u16), caret: (u16, u16)) {
    crate::golden::assert_plate(name, |id| draw_in(&Tokens::new(id), menu, size, caret));
}

fn draw_in(t: &Tokens, menu: &CompletionView, size: (u16, u16), caret: (u16, u16)) -> Grid {
    let mut terminal = ratatui::Terminal::new(TestBackend::new(size.0, size.1)).unwrap();
    terminal
        .draw(|frame| render(Some(menu), t, frame, frame.area(), Some(caret)))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn methods() -> CompletionView {
    let item = |label: &str| CompletionItem {
        label: label.to_owned(),
        kind: "method",
        source: "lsp",
        detail: "(value: T)".to_owned(),
        unsupported: None,
    };
    CompletionView {
        len: 2,
        selected: None,
        prefix: "pu".to_owned(),
        prefix_cells: 2,
        widest: Some(36),
        first: 0,
        rows: vec![item("push"), item("push_within_capacity")],
        note: None,
        providers: Vec::new(),
        documentation: Some(DocumentationView {
            text: "fn push(&mut self, value: T)\nAppends an element to the back of a collection."
                .to_owned(),
            spans: vec![strop_syntax::Span {
                start: 0,
                end: 2,
                class: strop_syntax::Class::Keyword,
                emphasis: strop_syntax::Emphasis::default(),
            }],
            truncated: false,
        }),
    }
}

#[test]
fn golden_language_completion() {
    let mut menu = methods();
    menu.prefix.clear();
    menu.prefix_cells = 0;
    for (name, signature) in [
        ("pop", "() -> Option<T>"),
        ("partition_point", "(pred: P) -> usize"),
        ("ptr_range", "() -> Range<*const T>"),
    ] {
        menu.rows.insert(
            menu.rows.len() - 1,
            CompletionItem {
                label: name.into(),
                detail: signature.into(),
                kind: "method",
                source: "lsp",
                unsupported: None,
            },
        );
    }
    menu.len = menu.rows.len();
    plate("completion-trigger", &menu, (72, 16), (6, 0));
    menu.rows.drain(1..4);
    menu.len = menu.rows.len();
    menu.prefix = "pu".into();
    menu.prefix_cells = 2;
    plate("completion-offer", &menu, (72, 12), (8, 0));
    menu.selected = Some(1);
    menu.documentation.as_mut().unwrap().text = "fn push_within_capacity(&mut self, value: T) -> Result<(), T>\nAppends if there is spare capacity, or returns it.".into();
    plate("completion-choice-above", &menu, (48, 12), (8, 11));
}

#[test]
fn empty_prefix_marks_the_first_offer_without_matching_letters() {
    let mut menu = methods();
    menu.prefix.clear();
    menu.prefix_cells = 0;
    let grid = draw(&menu, (100, 30), (27, 18));
    assert_eq!(row_text(&grid, 19).trim(), "─".repeat(64));
    assert_eq!(grid[(25, 20)].symbol(), "▌");
    assert_eq!(grid[(25, 20)].fg, t().faint);
    assert_eq!(grid[(27, 20)].symbol(), "p");
    assert!(!grid[(27, 20)].modifier.contains(Modifier::BOLD));
}

#[test]
fn offered_and_chosen_rows() {
    let mut menu = methods();
    let grid = draw(&menu, (100, 30), (29, 18));
    assert_eq!(row_text(&grid, 19).trim(), "─".repeat(64));
    assert_eq!(grid[(25, 20)].symbol(), "▌");
    assert_eq!(grid[(25, 20)].fg, t().faint);
    assert_eq!(grid[(25, 20)].bg, t().surface);
    assert_eq!(grid[(27, 20)].symbol(), "p");
    assert_eq!(grid[(29, 20)].fg, t().text);
    assert_eq!(grid[(29, 21)].fg, t().secondary);
    assert_eq!(grid[(31, 20)].fg, t().muted);
    for y in [20, 21] {
        assert!(grid[(27, y)].modifier.contains(Modifier::BOLD));
        assert!(grid[(28, y)].modifier.contains(Modifier::BOLD));
        assert!(!grid[(29, y)].modifier.contains(Modifier::BOLD));
        let kind: String = crate::row_symbols(&grid, y).skip(82).take(6).collect();
        assert_eq!(kind, "method");
        assert_eq!(grid[(82, y)].fg, t().muted);
        assert!(!row_text(&grid, y).contains("lsp"));
    }
    assert!(row_text(&grid, 20).contains("push(value: T)"));
    assert_eq!(row_text(&grid, 22).trim(), "─".repeat(64));
    assert_eq!(grid[(27, 23)].symbol(), "f");
    assert_eq!(grid[(27, 23)].fg, t().syn.keyword);
    assert_eq!(grid[(27, 24)].fg, t().secondary);
    assert_eq!(grid[(25, 25)].bg, ratatui::style::Color::Reset);

    // A preview changed the displayed width, not the typed prefix.
    menu.selected = Some(1);
    menu.prefix_cells = 20;
    let grid = draw(&menu, (100, 30), (47, 18));
    assert_eq!(grid[(25, 20)].symbol(), " ");
    assert_eq!(grid[(25, 21)].symbol(), "▌");
    assert_eq!(
        Some(grid[(25, 21)].fg),
        t().here(crate::style::AccentRole::SelectedRowBar).fg
    );
    assert!((25..89).all(|x| grid[(x, 21)].bg == t().raised));
    assert_eq!(grid[(29, 21)].fg, t().text);
    assert_eq!(grid[(82, 21)].fg, t().readable(t().muted, t().raised));
    assert!(!grid[(29, 21)].modifier.contains(Modifier::BOLD));
    assert!(row_text(&grid, 21).contains("push_within_capacity(value: T)"));
}

#[test]
fn documentation_yields_to_the_list_and_counts_wrapped_rows() {
    let mut menu = methods();
    // At 24 columns, 20 cells of documentation remain after the scrollbar
    // and insets. The wide word spans two rows, and an empty line counts.
    let doc = menu.documentation.as_mut().unwrap();
    doc.text = format!("fn push()\r\n{}\nnext\n\nend", "界".repeat(11));
    doc.spans.push(strop_syntax::Span {
        start: "fn push()\r\n".len(),
        end: "fn push()\r\n".len() + 11 * "界".len(),
        class: strop_syntax::Class::Type,
        emphasis: strop_syntax::Emphasis::default(),
    });
    for (caret, top) in [(0, 2), (9, 5)] {
        let grid = draw(&menu, (24, 10), (22, caret));
        assert!(row_text(&grid, caret).trim().is_empty());
        assert!(row_text(&grid, top - 1).contains('─'));
        assert!(row_text(&grid, top).contains("push(value"));
        assert!(row_text(&grid, top + 1).contains("push_within"));
        assert!(row_text(&grid, top + 2).contains("5 more rows"));
        assert_eq!(grid[(2, top + 3)].fg, t().syn.keyword);
        assert!((0..10).all(|y| grid[(23, y)].bg == ratatui::style::Color::Reset));
    }
    let rule_only = draw(&menu, (24, 6), (22, 0));
    assert!(row_text(&rule_only, 1).contains('─'));
    assert!(row_text(&rule_only, 2).contains("push(value"));
    let taller = draw(&menu, (24, 12), (22, 0));
    assert!(row_text(&taller, 4).contains("4 more rows"));
    assert_eq!(row_text(&taller, 6).trim(), "界".repeat(10));
    assert_eq!(taller[(2, 6)].fg, t().syn.r#type);

    let mut menu = methods();
    menu.documentation.as_mut().unwrap().truncated = true;
    let grid = draw(&menu, (100, 30), (29, 18));
    assert!(row_text(&grid, 22).contains("truncated"));
    assert!(!row_text(&grid, 22).contains("more rows"));
    let clipped = draw(&menu, (100, 8), (29, 0));
    assert!(row_text(&clipped, 4).contains("2 more rows · truncated"));
}

#[test]
fn tiny_pane_keeps_the_choice_before_any_documentation() {
    let mut menu = methods();
    menu.selected = Some(1);
    let grid = draw(&menu, (26, 3), (4, 2));
    assert!(row_text(&grid, 1).contains("▌ push_within"));
    assert!(row_text(&grid, 2).trim().is_empty());
    for size in [(12, 8), (60, 1)] {
        let grid = draw(&menu, size, (5, 0));
        assert!(crate::grid_text(&grid, size.1).trim().is_empty());
    }
}

#[test]
fn unsupported_and_provider_failures_remain_visible() {
    let mut menu = methods();
    menu.note = Some("limited");
    menu.rows[1].unsupported = Some("snippet unsupported");
    let grid = draw(&menu, (80, 18), (8, 1));
    assert!(row_text(&grid, 2).contains("limited"));
    assert!(row_text(&grid, 4).contains("push_within_capacity snippet unsupported"));
    let grid = draw(&menu, (26, 12), (10, 1));
    assert!(row_text(&grid, 4).contains("unsupported"));

    menu.len = 0;
    menu.rows.clear();
    menu.note = None;
    menu.documentation = None;
    menu.providers = vec![
        ProviderLine {
            source: "lsp",
            state: "failed",
            explanation: "server quit".into(),
        },
        ProviderLine {
            source: "buf",
            state: "off",
            explanation: "not requested".into(),
        },
    ];
    let grid = draw(&menu, (60, 12), (8, 1));
    assert!(row_text(&grid, 2).contains('─'));
    assert_eq!(row_text(&grid, 3).trim(), "lsp  server quit");
    assert!(row_text(&grid, 4).trim().is_empty());
}

#[test]
fn completion_keys_only_on_the_bottom_row() {
    for columns in [100, 80, 48] {
        let mut editor = fixture("response result\nre\n", "G$a<c-n>");
        let frame = crate::frame_string(&mut editor, columns, 16).unwrap();
        let bottom = frame.lines().last().unwrap();
        let accept = if columns == 48 {
            "^y accept"
        } else {
            "ctrl-y accept"
        };
        assert!(
            bottom.contains("INSERT") && bottom.contains(accept),
            "{frame}"
        );
        assert!(
            !frame.lines().take(15).any(|line| line.contains("ctrl-y")
                || line.contains("ctrl-e")
                || line.contains("s-tab")),
            "{frame}"
        );
        editor.feed(strop_core::frontend_input::Key::CtrlE);
        assert!(editor.completion_menu().is_none());
        let frame = crate::frame_string(&mut editor, columns, 16).unwrap();
        assert!(!frame.contains(accept));
    }
}
