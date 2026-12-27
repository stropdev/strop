use super::*;

fn draw(editor: &mut Editor, width: u16, height: u16) -> ratatui::buffer::Buffer {
    let mut terminal = viewport_terminal(width, height);
    terminal.draw(|f| crate::paint_editor(editor, f)).unwrap();
    terminal.backend().buffer().clone()
}

fn grid_text(grid: &ratatui::buffer::Buffer) -> String {
    (0..grid.area.height)
        .map(|y| row_symbols(grid, 0, y, grid.area.width).join(""))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Copy, Debug)]
enum OpenRoute {
    Cli,
    Picker,
    Edit,
}

fn open_through(route: OpenRoute, root: &std::path::Path, path: &std::path::Path) -> Editor {
    let editor = match route {
        OpenRoute::Cli => Editor::new_in(
            crate::editor::test_support::open_buffer(path).unwrap(),
            root.to_path_buf(),
        ),
        OpenRoute::Edit => {
            let mut editor = Editor::new_in(Buffer::from_text(""), root.to_path_buf());
            editor.feed_text(&format!(":e {}\r", path.display()));
            editor.wait_io().unwrap();
            editor
        }
        OpenRoute::Picker => {
            let mut editor = Editor::new_in(Buffer::from_text(""), root.to_path_buf());
            editor.open_picker(strop_picker::Listing::Files);
            editor.picker_items_fixture(vec![strop_picker::Item {
                badge: None,
                text: "src/sample.rs".into(),
                payload: strop_picker::Payload::File(path.to_path_buf()),
                facts: Default::default(),
            }]);
            editor.feed(strop_core::frontend_input::Key::Enter);
            editor.wait_io().unwrap();
            editor
        }
    };
    assert_eq!(
        editor.buf().path.as_deref(),
        Some(path),
        "route {route:?}, message: {}",
        editor.message()
    );
    editor
}

#[test]
fn cli_picker_and_edit_project_the_same_workspace_relative_title() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("src/sample.rs");
    std::fs::create_dir(source.parent().unwrap()).unwrap();
    std::fs::write(&source, "fn main() {}\n").unwrap();

    for route in [OpenRoute::Cli, OpenRoute::Picker, OpenRoute::Edit] {
        let mut editor = open_through(route, root.path(), &source);
        editor.split(true, None);
        let titles = row_symbols(&draw(&mut editor, 100, 6), 0, 0, 100).join("");
        assert_eq!(titles.matches("src/sample.rs").count(), 2, "{titles}");
        assert!(titles.contains("─ 1 src/sample.rs"), "{titles}");
        assert!(titles.contains("▌ 2 src/sample.rs"), "{titles}");
        assert!(!titles.contains(root.path().to_string_lossy().as_ref()));
    }
}

#[test]
fn duplicate_outside_dirty_and_readonly_titles_keep_their_context() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let first_path = root.path().join("one/shared.rs");
    let second_path = root.path().join("two/shared.rs");
    let outside_path = outside.path().join("outside.rs");
    for path in [&first_path, &second_path] {
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(path, "\n").unwrap();
    }
    std::fs::write(&outside_path, "\n").unwrap();

    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    let first = editor.open_fixture(&first_path).unwrap();
    let second = editor.open_fixture(&second_path).unwrap();
    editor.open_fixture(&outside_path).unwrap();
    editor.split_document(true, first);
    editor.split_document(true, second);
    editor.fixture_dirty();
    editor.fixture_readonly(true);

    let titles = row_symbols(&draw(&mut editor, 180, 6), 0, 0, 180).join("");
    assert!(titles.contains("one/shared.rs"), "{titles}");
    assert!(titles.contains("─ 2 one/shared.rs"), "{titles}");
    assert!(titles.contains("▌ 3 two/shared.rs"), "{titles}");
    assert!(titles.contains(outside_path.to_string_lossy().as_ref()));
    assert!(titles.contains('●'), "{titles}");
    assert!(titles.contains("[RO]"), "{titles}");

    let titles = row_symbols(&draw(&mut editor, 48, 16), 0, 0, 48).join("");
    assert!(
        titles.contains("─ 1 /"),
        "outside authority remains absolute: {titles}"
    );
    assert!(
        titles.contains("one/shared.rs") || titles.contains("o/shared.rs"),
        "first duplicate keeps context: {titles}"
    );
    assert!(
        titles.contains("two/shared.rs") || titles.contains("t/shared.rs") || titles.contains("t/"),
        "second duplicate keeps distinct context: {titles}"
    );
}

#[test]
fn remote_pane_identity_is_document_scoped_and_keeps_authority_when_narrow() {
    let mut editor = strop_engine::editor::test_support::remote::snapshot_editor("remote\n");
    let scratch = editor.first_doc();
    editor.split_document(true, scratch);

    let grid = draw(&mut editor, 100, 6);
    let titles = row_symbols(&grid, 0, 0, 100).join("");
    assert!(
        titles.contains("─ 1 ssh:fixture /repo/app.log"),
        "the authority is its own segment, never spliced into the path: {titles}"
    );
    assert!(!titles.contains("ssh://"), "{titles}");
    assert!(
        !titles.contains("[RO]"),
        "a connected host is editable: {titles}"
    );
    assert!(titles.contains("▌ 2 [scratch]"), "{titles}");

    let grid = draw(&mut editor, 48, 16);
    let titles = row_symbols(&grid, 0, 0, 48).join("");
    assert!(
        titles.contains("ssh:fixture /…") && titles.contains(".log"),
        "narrow: the host and the name's tail survive, the directory yields: {titles}"
    );

    editor.focus_pane(0);
    let grid = draw(&mut editor, 100, 6);
    let titles = row_symbols(&grid, 0, 0, 100).join("");
    assert!(titles.contains("▌ 1 ssh:fixture /repo/app.log"), "{titles}");
    assert!(titles.contains("─ 2 [scratch]"), "{titles}");
}

#[test]
fn narrow_titles_preserve_focus_flags_geometry_and_single_vertical_rule() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sample.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();

    for vertical in [true, false] {
        let mut editor = Editor::new_in(
            crate::editor::test_support::open_buffer(&path).unwrap(),
            root.path().to_path_buf(),
        );
        editor.fixture_dirty();
        editor.fixture_readonly(true);
        editor.split(vertical, None);
        let mut terminal = viewport_terminal(48, 16);
        terminal
            .draw(|f| crate::paint_editor(&mut editor, f))
            .unwrap();

        if vertical {
            let grid = terminal.backend().buffer();
            let second_title = (0..48).find(|&x| grid[(x, 0)].symbol() == "2").unwrap();
            // `┬▌ 2 …`: the divider meets the title rules in a junction,
            // then runs down as the one vertical rule
            assert_eq!(grid[(second_title - 1, 0)].symbol(), " ");
            assert_eq!(grid[(second_title - 2, 0)].symbol(), "▌");
            assert_eq!(grid[(second_title - 3, 0)].symbol(), "┬");
            assert_eq!(
                grid[(second_title - 3, 1)].symbol(),
                "│",
                "the divider column"
            );
            assert_eq!(grid[(47, 1)].symbol(), " ", "reserved column, no track");
        } else {
            // stacked: the lower title is the boundary, nothing closes
            let grid = terminal.backend().buffer();
            let rows: Vec<String> = (0..grid.area.height)
                .map(|y| row_symbols(grid, 0, y, 48).join(""))
                .collect();
            assert!(
                rows.iter().skip(1).any(|row| row.starts_with("▌ 2 ")),
                "{rows:?}"
            );
        }
        assert_no_corners(terminal.backend().buffer());

        for (width, height) in [(48, 16), (24, 10), (48, 16)] {
            terminal.backend_mut().resize(width, height);
            terminal
                .draw(|f| crate::paint_editor(&mut editor, f))
                .unwrap();
            let text = grid_text(terminal.backend().buffer());
            assert!(text.contains("▌ 2 "), "{text}");
            assert!(text.contains('●'), "{text}");
            assert!(text.contains("[RO]"), "{text}");
            assert_no_corners(terminal.backend().buffer());
        }
    }
}

/// Corners are for cards (0103 §4.1): no pane frame draws one.
fn assert_no_corners(grid: &ratatui::buffer::Buffer) {
    let text = grid_text(grid);
    assert!(!text.contains(['╭', '╮', '╰', '╯']), "{text}");
}

/// The active pane's title rule leads with `▌` in the accent and continues in
/// `fg.muted`; an inactive pane's rule leads with `─` in `fg.faint`. The
/// divider and its junction belong to neither pane and are always `fg.faint`.
/// Moving focus moves only the active bar, never a divider or junction symbol.
#[test]
fn title_rules_carry_focus_and_the_divider_does_not() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sample.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    for vertical in [true, false] {
        let mut editor = Editor::new_in(
            crate::editor::test_support::open_buffer(&path).unwrap(),
            root.path().to_path_buf(),
        );
        editor.split(vertical, None);
        let t = crate::style::Tokens::new(editor.theme());
        let bar_ink = t
            .here(crate::style::AccentRole::ActivePaneBar)
            .fg
            .expect("accent ink");
        let mut frames = Vec::new();
        for _ in 0..2 {
            let grid = draw(&mut editor, 80, 24);
            let active = editor.prepared_view().active_pane;
            let rects: Vec<_> = editor
                .prepared_view()
                .panes
                .iter()
                .map(|pane| pane.rect)
                .collect();
            for (i, rect) in rects.iter().enumerate() {
                let lead = &grid[(rect.x, rect.y - 1)];
                let tail = &grid[(rect.x + rect.width - 1, rect.y - 1)];
                if i == active {
                    assert_eq!(lead.symbol(), "▌", "pane {i} vertical={vertical}");
                    assert_eq!(lead.fg, bar_ink, "pane {i} vertical={vertical}");
                    assert_eq!(tail.symbol(), "─", "pane {i} vertical={vertical}");
                    assert_eq!(tail.fg, t.muted, "pane {i} vertical={vertical}");
                } else {
                    assert_eq!(lead.symbol(), "─", "pane {i} vertical={vertical}");
                    assert_eq!(lead.fg, t.faint, "pane {i} vertical={vertical}");
                    assert_eq!(tail.symbol(), "─", "pane {i} vertical={vertical}");
                    assert_eq!(tail.fg, t.faint, "pane {i} vertical={vertical}");
                }
            }
            if vertical {
                let dx = rects[0].x + rects[0].width;
                assert_eq!(grid[(dx, 0)].symbol(), "┬");
                assert_eq!(grid[(dx, 0)].fg, t.faint);
                assert_eq!(grid[(dx, 5)].symbol(), "│");
                assert_eq!(grid[(dx, 5)].fg, t.faint);
            } else {
                assert_eq!(
                    rects[0].y + rects[0].height + 1,
                    rects[1].y,
                    "one row per boundary"
                );
            }
            frames.push(grid_text(&grid));
            editor.focus_pane(1 - active);
        }
        assert_ne!(frames[0], frames[1], "focus moves the active bar");
        assert_eq!(
            frames[0].replace('▌', "─"),
            frames[1].replace('▌', "─"),
            "focus moves only the active bar"
        );
    }
}

#[test]
fn single_pane_has_no_title_rule_and_no_active_bar() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("only.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    let mut editor = Editor::new_in(
        crate::editor::test_support::open_buffer(&path).unwrap(),
        root.path().to_path_buf(),
    );
    let grid = draw(&mut editor, 80, 12);
    let top = row_symbols(&grid, 0, 0, 80).join("");
    assert!(!top.contains('▌'), "one pane has no active bar: {top:?}");
    assert!(
        !top.contains("only.rs"),
        "one pane has no title rule: {top:?}"
    );
    assert!(top.contains("fn main() {}"), "row 0 is content: {top:?}");

    editor.terminal_fixture_at(
        strop_workspace::ResourceLocation::local("/work".into()),
        &[("$ echo hi", strop_terminal::model::Style::default())],
        strop_terminal::model::Phase::Running,
    );
    editor.feed_text("i");
    let grid = draw(&mut editor, 80, 12);
    let top = row_symbols(&grid, 0, 0, 80).join("");
    assert!(!top.contains('▌'), "one terminal pane has no bar: {top:?}");
    assert!(
        !top.contains("term://"),
        "one terminal pane has no title rule: {top:?}"
    );
}

#[test]
fn two_and_three_panes_mark_only_the_active_title_and_omit_inactive_carets() {
    use strop_core::theme::ThemeId;

    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    std::fs::create_dir(&src).unwrap();
    let first = src.join("ledger.rs");
    let second = src.join("report.rs");
    let third = src.join("main.rs");
    std::fs::write(&first, "use std::collections::BTreeMap;\n").unwrap();
    std::fs::write(&second, "use crate::ledger::Ledger;\n").unwrap();
    std::fs::write(&third, "use std::env;\n").unwrap();

    for id in ThemeId::ALL {
        let t = crate::style::Tokens::new(id);
        let accent = t
            .here(crate::style::AccentRole::ActivePaneBar)
            .fg
            .expect("accent ink");

        let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.set_theme(id);
        let first_doc = editor.open_fixture(&first).unwrap();
        let second_doc = editor.open_fixture(&second).unwrap();
        let third_doc = editor.open_fixture(&third).unwrap();
        editor.switch_to(first_doc);
        editor.split_document(true, second_doc);

        // Two panes: pane 2 active, pane 1 inactive with no filled block cursor.
        let grid = draw(&mut editor, 100, 20);
        let rects: Vec<_> = editor
            .prepared_view()
            .panes
            .iter()
            .map(|pane| pane.rect)
            .collect();
        assert_eq!(rects.len(), 2);
        assert_eq!(grid[(rects[0].x, rects[0].y - 1)].symbol(), "─");
        assert_eq!(grid[(rects[0].x, rects[0].y - 1)].fg, t.faint);
        assert_eq!(grid[(rects[1].x, rects[1].y - 1)].symbol(), "▌");
        assert_eq!(grid[(rects[1].x, rects[1].y - 1)].fg, accent);
        assert_ne!(grid[(rects[1].x + 1, rects[1].y - 1)].fg, accent);
        assert_eq!(
            grid[(rects[0].x + 6, rects[0].y)].bg,
            t.base,
            "{id:?}: inactive pane draws no block cursor"
        );

        // Three panes (L-shape like split-1): cycle focus across all three.
        editor.split_document(false, third_doc);
        for target in [2, 0, 1] {
            editor.focus_pane(target);
            let grid = draw(&mut editor, 100, 24);
            let rects: Vec<_> = editor
                .prepared_view()
                .panes
                .iter()
                .map(|pane| pane.rect)
                .collect();
            assert_eq!(rects.len(), 3);
            for (i, rect) in rects.iter().enumerate() {
                let lead = &grid[(rect.x, rect.y - 1)];
                if i == target {
                    assert_eq!(lead.symbol(), "▌", "{id:?} target={target} pane={i}");
                    assert_eq!(lead.fg, accent, "{id:?} target={target} pane={i}");
                } else {
                    assert_eq!(lead.symbol(), "─", "{id:?} target={target} pane={i}");
                    assert_eq!(lead.fg, t.faint, "{id:?} target={target} pane={i}");
                    assert_eq!(
                        grid[(rect.x + 6, rect.y)].bg,
                        t.base,
                        "{id:?} target={target} inactive pane={i} draws no block cursor"
                    );
                }
            }
        }
    }
}

#[test]
fn terminal_pane_in_a_split_carries_the_active_bar() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sample.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    let mut editor = Editor::new_in(
        crate::editor::test_support::open_buffer(&path).unwrap(),
        root.path().to_path_buf(),
    );
    let t = crate::style::Tokens::new(editor.theme());
    let accent = t
        .here(crate::style::AccentRole::ActivePaneBar)
        .fg
        .expect("accent ink");

    editor.split_document(false, editor.current());
    editor.terminal_fixture_at(
        strop_workspace::ResourceLocation::local("/work".into()),
        &[("$ echo hi", strop_terminal::model::Style::default())],
        strop_terminal::model::Phase::Running,
    );

    // Active terminal pane in NORMAL mode, then TERMINAL input mode.
    for input_mode in [false, true] {
        if input_mode {
            editor.feed_text("i");
            assert!(editor.terminal_input_active());
        }
        let grid = draw(&mut editor, 80, 20);
        let rects: Vec<_> = editor
            .prepared_view()
            .panes
            .iter()
            .map(|pane| pane.rect)
            .collect();
        assert_eq!(rects.len(), 2);
        assert_eq!(grid[(rects[0].x, rects[0].y - 1)].symbol(), "─");
        assert_eq!(grid[(rects[0].x, rects[0].y - 1)].fg, t.faint);
        assert_eq!(grid[(rects[1].x, rects[1].y - 1)].symbol(), "▌");
        assert_eq!(grid[(rects[1].x, rects[1].y - 1)].fg, accent);
        assert_eq!(
            grid[(rects[0].x + 6, rects[0].y)].bg,
            t.base,
            "inactive file pane draws no block cursor"
        );
    }

    // Switching focus back to the file pane moves the bar to pane 1.
    editor.focus_pane(0);
    let grid = draw(&mut editor, 80, 20);
    let rects: Vec<_> = editor
        .prepared_view()
        .panes
        .iter()
        .map(|pane| pane.rect)
        .collect();
    assert_eq!(grid[(rects[0].x, rects[0].y - 1)].symbol(), "▌");
    assert_eq!(grid[(rects[0].x, rects[0].y - 1)].fg, accent);
    assert_eq!(grid[(rects[1].x, rects[1].y - 1)].symbol(), "─");
    assert_eq!(grid[(rects[1].x, rects[1].y - 1)].fg, t.faint);
}

#[test]
fn workspace_title_clipping_prints_controls_and_preserves_graphemes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("deep/tab\t界e\u{301}.rs");
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "\n").unwrap();
    let mut editor = Editor::new_in(
        crate::editor::test_support::open_buffer(&path).unwrap(),
        root.path().to_path_buf(),
    );
    editor.split(true, None);

    let grid = draw(&mut editor, 24, 10);
    let titles = row_symbols(&grid, 0, 0, 24).join("");
    assert!(!titles.contains('\t'), "{titles:?}");
    assert!(titles.contains('界'), "{titles:?}");
    assert!(titles.contains("e\u{301}.rs"), "{titles:?}");
}

#[test]
fn non_utf8_workspace_title_uses_lossy_display_without_changing_identity() {
    use std::os::unix::ffi::OsStrExt;

    let root = tempfile::tempdir().unwrap();
    let path = root
        .path()
        .join(std::ffi::OsStr::from_bytes(b"bad-\xff.rs"));
    std::fs::write(&path, "\n").unwrap();
    let mut editor = Editor::new_in(
        crate::editor::test_support::open_buffer(&path).unwrap(),
        root.path().to_path_buf(),
    );
    editor.split(true, None);

    let grid = draw(&mut editor, 48, 16);
    let titles = row_symbols(&grid, 0, 0, 48).join("");
    assert!(titles.contains('\u{fffd}'), "{titles:?}");
    assert_eq!(editor.buf().path.as_deref(), Some(path.as_path()));
}
