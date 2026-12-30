//! Render evidence for every built-in palette. The theme lives on the
//! editor (0088 §3), so each palette renders in-process beside every
//! other test — no child process, no global to race.
use ratatui::{backend::TestBackend, buffer::Buffer as Grid, Terminal};
use strop_core::{frontend_input::Key, theme::ThemeId, Buffer};

use super::{paint_editor as paint, Tokens};
use crate::editor::Editor;

fn draw(editor: &mut Editor) -> Grid {
    draw_at(editor, 100, 30)
}

fn draw_at(editor: &mut Editor, width: u16, height: u16) -> Grid {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| paint(editor, frame)).unwrap();
    terminal.backend().buffer().clone()
}

fn grid_text(grid: &Grid) -> String {
    let mut text = String::new();
    for y in 0..grid.area.height {
        for x in 0..grid.area.width {
            text.push_str(grid[(x, y)].symbol());
        }
        text.push('\n');
    }
    text
}

fn normalized_grid_text(grid: &Grid) -> String {
    grid_text(grid)
        .split_whitespace()
        .filter(|word| *word != "│")
        .collect::<Vec<_>>()
        .join(" ")
}

fn contains_bg(grid: &Grid, color: ratatui::style::Color) -> bool {
    grid.content.iter().any(|cell| cell.bg == color)
}

fn contains_fg(grid: &Grid, color: ratatui::style::Color) -> bool {
    grid.content.iter().any(|cell| cell.fg == color)
}

#[test]
fn all_themes_reach_source_picker_diff_help_and_statusline() {
    for id in ThemeId::ALL {
        let t = Tokens::new(id);
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.txt");
        std::fs::write(&path, "foo foo\n    source evidence\n").unwrap();
        let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.set_theme(id);
        editor.open_fixture(&path).unwrap();
        let grid = draw(&mut editor);
        assert!(contains_fg(&grid, t.text), "{} source text", id.name());
        assert!(contains_bg(&grid, t.base), "{} base", id.name());
        assert!(
            contains_bg(&grid, t.surface),
            "{} modeline on surface",
            id.name()
        );
        assert!(
            contains_bg(&grid, t.cursorline),
            "{} cursor line",
            id.name()
        );
        assert_eq!(
            t.severity(strop_engine::view::rows::diagnostics::DiagnosticSeverity::Warning),
            t.diag.warning
        );

        editor.feed_text("v");
        let grid = draw(&mut editor);
        assert!(
            contains_bg(&grid, t.selection),
            "{} visual selection",
            id.name()
        );
        editor.feed(Key::Esc);
        editor.open_picker(strop_picker::Listing::Files);
        editor.wait_picker();
        let grid = draw(&mut editor);
        assert_eq!(grid[(1, 0)].symbol(), "f");
        assert!(
            contains_bg(&grid, t.raised),
            "{} picker selection",
            id.name()
        );
        assert!(contains_bg(&grid, t.surface), "{} card surface", id.name());
        editor.feed(Key::Esc);
        editor.feed(Key::Esc);

        editor.open_search(true);
        editor.paste_bracketed("foo");
        editor.wait_picker();
        editor.feed(Key::Tab);
        editor.paste_bracketed("bar");
        editor.feed(Key::Enter);
        editor.wait_io().unwrap();
        let grid = draw(&mut editor);
        assert!(contains_fg(&grid, t.diff.del), "{} removed text", id.name());
        assert!(contains_fg(&grid, t.diff.add), "{} added text", id.name());
        assert!(
            contains_bg(&grid, t.diff.del_bg),
            "{} removed row",
            id.name()
        );
        assert!(contains_bg(&grid, t.diff.add_bg), "{} added row", id.name());

        editor.feed_text(":help\r");
        assert_eq!(editor.buf().name.as_deref(), Some("help"));
        let grid = draw(&mut editor);
        assert!(contains_fg(&grid, t.faint), "{} help rules", id.name());
        // help's keys are inked per token on the base plane (0112 §4)
        assert!(!contains_bg(&grid, t.raised), "{} help slab", id.name());
        assert!(contains_fg(&grid, t.text), "{} help keys", id.name());
        assert!(
            contains_fg(&grid, t.syn.link),
            "{} help named keys",
            id.name()
        );
    }
}

#[test]
fn theme_picker_exposes_full_detail_at_48_and_degrades_at_24() {
    for id in ThemeId::ALL {
        let root = tempfile::tempdir().unwrap();
        let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
        editor.set_theme(id);
        editor.feed_text(":theme\r");
        editor.paste_bracketed(id.name());
        editor.wait_picker();
        let grid = draw_at(&mut editor, 48, 16);
        let rendered = grid_text(&grid);
        let text = normalized_grid_text(&grid);
        let detail = rendered
            .lines()
            .find(|line| line.contains("● applied"))
            .unwrap_or_else(|| panic!("{} selected detail: {rendered}", id.name()));
        assert!(text.contains(id.label()), "{} label: {text}", id.name());
        assert!(
            detail.contains(id.name()),
            "{} canonical detail: {detail}",
            id.name()
        );
        for word in id.description().split_whitespace() {
            assert!(
                text.contains(word),
                "{} complete description missing {word:?}: {text}",
                id.name()
            );
        }
        assert!(rendered.contains("■■■■■■"), "{} six swatches", id.name());
    }

    let root = tempfile::tempdir().unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.feed_text(":theme\r");
    editor.wait_picker();
    let grid = draw_at(&mut editor, 24, 10);
    let text = grid_text(&grid);
    assert!(text.contains("Copper"), "tiny label: {text}");
    assert!(text.contains('●'), "tiny applied mark: {text}");
    assert!(text.contains('▌'), "tiny selection: {text}");
    assert!(text.contains('❯'), "input remains visible: {text}");
    assert!(!text.contains('■'), "tiny swatches omitted: {text}");
    assert!(
        !text.contains("applied"),
        "tiny detail yields to results: {text}"
    );

    editor.feed(Key::Down);
    assert!(editor.picker_open());
    editor.paste_bracketed(ThemeId::Alder.name());
    editor.wait_picker();
    editor.feed(Key::Enter);
    assert!(!editor.picker_open());
    assert_eq!(editor.theme(), ThemeId::Alder);

    editor.feed_text(":theme\r");
    editor.paste_bracketed(ThemeId::CopperLight.name());
    editor.wait_picker();
    editor.feed(Key::Esc);
    editor.feed(Key::Esc);
    assert!(!editor.picker_open());
    assert_eq!(editor.theme(), ThemeId::Alder);
}

/// `:theme NAME` with an unknown name keeps the session palette and
/// names the choices; a deleted theme is just an unknown name.
#[test]
fn unknown_theme_names_keep_the_palette_and_list_the_choices() {
    let mut editor = crate::test_editor(Buffer::from_text("x\n"));
    editor.feed_text(":theme nord\r");
    assert_eq!(editor.theme(), ThemeId::default());
    assert!(editor
        .message()
        .contains("copper, copper-light, alder, carbide"));
    assert!(editor.message().contains("nord"));
}

fn channel(value: u8) -> f64 {
    let value = f64::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn contrast(first: ratatui::style::Color, second: ratatui::style::Color) -> f64 {
    let ratatui::style::Color::Rgb(r1, g1, b1) = first else {
        panic!("{first:?} is not a true colour")
    };
    let ratatui::style::Color::Rgb(r2, g2, b2) = second else {
        panic!("{second:?} is not a true colour")
    };
    let luminance = |r, g, b| 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
    let (a, b) = (luminance(r1, g1, b1), luminance(r2, g2, b2));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn inline_diagnostics_use_full_severity_ink_on_every_cursor_line() {
    use strop_core::id::{ByteColumn, LineIndex};
    use strop_engine::view::rows::diagnostics::DiagnosticSeverity;
    use strop_lsp::{ResolvedDiag, Severity};

    for id in ThemeId::ALL {
        let t = Tokens::new(id);
        let mut editor = crate::test_editor(Buffer::from_text("word\n"));
        editor.set_theme(id);
        for (severity, ink) in [
            (Severity::Error, DiagnosticSeverity::Error),
            (Severity::Warning, DiagnosticSeverity::Warning),
            (Severity::Information, DiagnosticSeverity::Information),
            (Severity::Hint, DiagnosticSeverity::Hint),
        ] {
            editor.fixture_insert_diagnostics(
                editor.current(),
                crate::editor::DocumentDiagnostics {
                    revision: editor.buf().revision(),
                    items: vec![ResolvedDiag {
                        line: LineIndex::new(0),
                        col: ByteColumn::new(0),
                        end_line: LineIndex::new(0),
                        end_col: ByteColumn::new(4),
                        severity,
                        message: "Check this".into(),
                    }],
                },
            );
            let grid = draw_at(&mut editor, 40, 6);
            let text = (0..40)
                .map(|x| &grid[(x, 0)])
                .find(|cell| cell.symbol() == "C")
                .unwrap();
            assert_eq!(text.fg, t.severity(ink), "{id:?}: {severity:?}");
            assert_eq!(text.bg, t.cursorline, "{id:?}: {severity:?}");
            assert!(
                contrast(text.fg, text.bg) >= 4.5,
                "{id:?}: {severity:?}: {text:?}"
            );
        }
    }
}

/// The right-margin thumb is a half cell, and it must read against
/// the base plane (3:1) on every palette. A sign colour cannot also clear
/// 3:1 against the thumb (both sit on the same side of the base), so a mark
/// over the thumb is drawn on the base plane, as a notch in the bar.
#[test]
fn the_scrollbar_thumb_is_visible_on_every_theme() {
    for id in ThemeId::ALL {
        let t = Tokens::new(id);
        for plane in [t.base, t.surface, t.raised] {
            let ratio = contrast(t.scrollbar_thumb(), plane);
            assert!(
                ratio >= 3.0,
                "{}: thumb {ratio:.2}:1 on {plane:?}",
                id.name()
            );
        }
    }
}

/// A search match inside a Visual range is a real cell on the selection
/// plane, not the base. Check the final paint, after the hit has supplied ink.
#[test]
fn selected_search_hits_remain_legible_on_every_theme() {
    for id in ThemeId::ALL {
        let mut editor = crate::test_editor(Buffer::from_text("before\nfind me\nafter\n"));
        editor.set_theme(id);
        editor.feed_text("/find<cr>V");
        editor.wait_analysis();
        let grid = crate::golden_tests::frame(
            &mut editor,
            &mut crate::golden_tests::settle_analysis(),
            (100, 30),
        );
        let t = Tokens::new(id);
        let hit = grid
            .content
            .iter()
            .find(|cell| cell.bg == t.selection && cell.symbol() == "f")
            .unwrap();
        assert!(hit.modifier.contains(ratatui::style::Modifier::BOLD));
        assert!(contrast(hit.fg, hit.bg) >= 4.5, "{}: {hit:?}", id.name());
    }
}

#[test]
fn accent_roles_are_closed() {
    use crate::style::AccentRole;
    use AccentRole::{
        ActivePaneBar, ActiveTab, BlockBracket, Caret, CurrentLineNumber, PositionText,
        SelectedRowBar,
    };
    assert_eq!(
        AccentRole::ALL,
        [
            CurrentLineNumber,
            BlockBracket,
            Caret,
            SelectedRowBar,
            ActiveTab,
            PositionText,
            ActivePaneBar
        ]
    );
}

#[test]
fn only_here_is_accented() {
    for id in ThemeId::ALL {
        let root = crate::golden_tests::workspace();
        let mut editor = crate::golden_tests::editor(&root);
        editor.set_theme(id);
        editor.feed_text(":tab split<cr>:vsplit<cr>/line<cr>");
        editor.wait_analysis();
        let accent = crate::style::color(id.palette().accent);
        let source = draw(&mut editor);
        let active_pane = editor.prepared_view().panes[editor.prepared_view().active_pane].rect;
        let active_bar = (active_pane.x, active_pane.y.saturating_sub(1));
        assert_eq!(source[active_bar].symbol(), "▌", "{id:?} active pane bar");
        assert_eq!(source[active_bar].fg, accent, "{id:?} active pane bar ink");
        let check = |grid: &Grid, list: bool| {
            let mut marks = 0;
            for y in 0..30 {
                for x in 0..100 {
                    let cell = &grid[(x, y)];
                    let glyph = cell.symbol();
                    if cell.bg == accent {
                        assert!(
                            !list
                                && y > 0
                                && y < 29
                                && (x < 6 || (50..56).contains(&x))
                                && (glyph == " " || glyph.parse::<u8>().is_ok()),
                            "{id:?} ground at {x},{y}: {cell:?}"
                        );
                    }
                    if cell.fg != accent {
                        continue;
                    }
                    marks += 1;
                    let here = if list && y < 29 {
                        matches!(glyph, "▌" | "▏" | "❯")
                    } else if y == 29 {
                        x > 85 && (glyph == ":" || glyph == " " || glyph.parse::<u8>().is_ok())
                    } else {
                        y == 0
                            || ((x, y) == active_bar && glyph == "▌")
                            || matches!(glyph, "╭" | "╰" | "│")
                            || ((x < 6 || (50..56).contains(&x))
                                && (glyph == " " || glyph.parse::<u8>().is_ok()))
                    };
                    assert!(here, "{id:?} ink at {x},{y}: {cell:?}");
                }
            }
            assert!(marks > 0, "{id:?}: expected a visible active position");
        };
        check(&source, false);
        editor.open_picker(strop_picker::Listing::Files);
        editor.paste_bracketed("status");
        editor.wait_picker();
        let mut settle: crate::golden_tests::Settle = Box::new(|e| {
            e.wait_previews();
            e.wait_analysis();
        });
        let picker = crate::golden_tests::frame(&mut editor, &mut settle, (100, 30));
        check(&picker, true);
    }
}

#[test]
fn search_moves_the_fill_not_an_underline() {
    use ratatui::style::Modifier;
    for id in ThemeId::ALL {
        let t = Tokens::new(id);
        let mut editor = crate::test_editor(Buffer::from_text("x foo foo foo\n"));
        editor.set_theme(id);
        for (keys, current) in [("/foo<cr>", 0), ("n", 1), ("N", 0)] {
            editor.feed_text(keys);
            let grid = crate::golden_tests::frame(
                &mut editor,
                &mut crate::golden_tests::settle_analysis(),
                (80, 12),
            );
            let hits: Vec<_> = (0..80)
                .map(|x| &grid[(x, 0)])
                .filter(|cell| cell.symbol() == "f")
                .collect();
            assert_eq!(hits.len(), 3);
            for (index, cell) in hits.iter().enumerate() {
                let active = index == current;
                assert_eq!(cell.bg, if active { t.diag.warning } else { t.pair });
                assert_eq!(cell.modifier.contains(Modifier::BOLD), active);
                assert!(!cell.modifier.contains(Modifier::UNDERLINED));
                assert!(contrast(cell.fg, cell.bg) >= 4.5, "{id:?}: {cell:?}");
            }
        }
    }
}
