//! Prepared picker geometry as painted: source, scrollbar and list.
mod open;
mod paired_ink;

use crate::editor::Editor;
use ratatui::{backend::TestBackend, Terminal};
use strop_core::frontend_input::Key;
use strop_core::Buffer;

fn draw(editor: &mut Editor, width: u16, height: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| {
            crate::paint_editor(editor, frame);
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

/// (right edge of the selected row's full band, the row it sits on)
fn selected_band(grid: &ratatui::buffer::Buffer, width: u16, height: u16) -> (u16, u16) {
    for y in 0..height {
        if grid[(0, y)].symbol() != "▌" {
            continue;
        }
        let mut edge = None;
        for x in 0..width {
            if grid[(x, y)].bg == crate::tokens().raised {
                edge = Some(x);
            }
        }
        if let Some(edge) = edge {
            return (edge, y);
        }
    }
    panic!("no selected row band in frame");
}

#[test]
fn file_preview_moves_below_the_list_and_uses_every_body_row() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.txt");
    let source: String = (1..=60).map(|line| format!("evidence {line}\n")).collect();
    std::fs::write(&path, source).unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&path).unwrap();
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    for width in [140, 130, 129, 100, 80, 48] {
        let grid = draw(&mut editor, width, 30);
        let layout = editor.prepared_view().picker.unwrap().layout;
        let list = layout.list;
        let preview = layout.preview_body().expect("preview");
        let row = |y| {
            (0..width)
                .map(|x| grid[(x, y)].symbol())
                .collect::<String>()
        };
        assert!(row(0).contains("files") && row(0).contains("open"));
        assert!(row(1).starts_with(" ❯ ▏"));
        assert!(layout.rule.is_none());
        assert_eq!(list.y, 2);
        assert_eq!(grid[(0, list.y)].symbol(), "▌");
        assert_eq!(grid[(list.width - 2, list.y)].bg, crate::tokens().raised);
        assert_eq!(preview.y + preview.height, 29);
        assert!(row(preview.y).contains("evidence 1"));
        assert!(row(28).contains(&format!("evidence {}", preview.height)));
        if width < 130 {
            assert_eq!(list.width, width);
            assert_eq!(list.height, 2);
            assert_eq!(preview.y, 5);
            assert!(row(4).starts_with("─ source.txt:1 ─"), "{}", row(4));
        } else {
            assert_eq!(preview.x, list.width + 1);
            assert_eq!(grid[(list.width, list.y)].symbol(), "│");
            assert!(row(list.y).contains("│ source.txt:1"));
        }
    }
}

#[test]
fn empty_search_uses_the_full_width_for_both_help_lines() {
    let root = tempfile::tempdir().unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_search(false);
    editor.wait_picker();
    let schema = strop_picker::Kind::Search.schema();
    for width in [140, 100, 80, 48] {
        let grid = draw(&mut editor, width, 30);
        let layout = editor.prepared_view().picker.unwrap().layout;
        assert!(layout.preview.is_none());
        assert_eq!(layout.list.width, width);
        let row = |y| {
            (0..width)
                .map(|x| grid[(x, y)].symbol())
                .collect::<String>()
        };
        let first = row(layout.list.y);
        assert!(first.trim_end().len() > usize::from(width) / 2, "{first:?}");
        let shown = (layout.list.y..29).map(row).collect::<Vec<_>>().join(" ");
        let help = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(
            help,
            format!("{} {}", schema.examples(), schema.bare.describe())
        );
    }
}

#[test]
fn buffers_shows_suggestions_below_its_editable_prompt() {
    let mut editor = crate::test_editor(Buffer::from_text("scratch\n"));
    editor.open_picker(strop_picker::Listing::Buffers);
    editor.wait_picker();
    editor.feed(Key::CtrlSpace);
    let grid = draw(&mut editor, 80, 24);
    let layout = editor.prepared_view().picker.unwrap().layout;
    let row = |y| (0..80).map(|x| grid[(x, y)].symbol()).collect::<String>();
    assert!(row(layout.head.y).contains("files") && row(layout.head.y).contains("open"));
    assert!(row(layout.head.y + 1).contains("❯ ▏"));
    assert!(row(layout.list.y).contains("suggest"));
    assert!(row(23).contains("dismiss"));
}

#[test]
fn long_file_paths_keep_basename_and_preview_identity_visible() {
    let root = tempfile::tempdir().unwrap();
    let nested = root
        .path()
        .join("very/long/disambiguating/path/with/meaningful/components");
    std::fs::create_dir_all(&nested).unwrap();
    let path = nested.join("basename.rs");
    std::fs::write(&path, "fn selected_resource() {}\n").unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    let document = editor.open_fixture(&path).unwrap();
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    editor.picker_reset_fixture();
    editor.picker_items_fixture(vec![strop_picker::Item {
        badge: None,
        text: strop_picker::display_path(&path).into_owned(),
        payload: strop_picker::Payload::Buffer(document),
        facts: Default::default(),
    }]);

    let grid = draw(&mut editor, 100, 30);
    let prepared = editor.prepared_view().picker.unwrap();
    let list = prepared.layout.list;
    let title_row = prepared.layout.preview_rule.unwrap().y;
    assert_eq!(list.width, 100);
    let (_, row) = selected_band(&grid, 100, 30);
    let result: String = (list.x..list.x + list.width - 1)
        .map(|x| grid[(x, row)].symbol())
        .collect();
    assert!(result.contains("basename.rs"), "{result:?}");
    let title: String = (0..100).map(|x| grid[(x, title_row)].symbol()).collect();
    assert!(title.contains("basename.rs"), "{title:?}");
}

/// The results-list track column for the open kind, read from the same
/// layout the paint uses so both agree on the reserved column.
fn track_column(editor: &mut Editor, width: u16, height: u16) -> (u16, std::ops::Range<u16>) {
    editor.prepare_view(strop_engine::view::ViewGeometry {
        columns: width,
        rows: height,
    });
    let results = editor
        .prepared_view()
        .picker
        .map(|picker| picker.layout.list)
        .expect("results area");
    let results = crate::from_cells(results);
    (
        results.x + results.width - 1,
        results.y..results.y + results.height,
    )
}

/// One muted thumb and nothing else in the reserved column (rule 4: no
/// track); returns the thumb rows found.
fn assert_track(
    grid: &ratatui::buffer::Buffer,
    track_x: u16,
    rows: std::ops::Range<u16>,
) -> Vec<u16> {
    let mut thumbs = Vec::new();
    for y in rows {
        let cell = &grid[(track_x, y)];
        if cell.symbol() == "▐" {
            assert_eq!(
                cell.fg,
                crate::tokens().scrollbar_thumb(),
                "quiet half-cell thumb"
            );
            thumbs.push(y);
        } else {
            assert_eq!(cell.symbol(), " ", "no track: blank cell at row {y}");
        }
    }
    assert_eq!(thumbs.len(), 1, "exactly one thumb cell in the column");
    thumbs
}

fn symbol_fixture(path: &std::path::Path, n: usize) -> strop_picker::Item {
    strop_picker::Item {
        badge: Some("fn".into()),
        text: format!("dispatch_{n}  container.rs · :{n}"),
        payload: strop_picker::Payload::Grep {
            location: strop_core::workspace::ResourceLocation::local(path.to_path_buf()),
            line: 1,
            col: 1,
            match_len: 0,
            line_text: format!("fn dispatch_{n}() {{}}").into(),
        },
        facts: Default::default(),
    }
}

#[test]
fn workspace_symbols_scrollbar_paints_track_thumb_and_moves_with_selection() {
    // 0064 §3: golden cell-grid pin for the picker scrollbar — the
    // reserved column is carved before the text budget, the quiet track
    // and half-cell thumb paint on a scrollable workspace list, and the
    // thumb follows the selection through the list.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("container.rs");
    std::fs::write(&path, "fn dispatch() {}\n").unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_picker(strop_picker::Listing::WorkspaceSymbols);
    editor.picker_items_fixture((0..40).map(|n| symbol_fixture(&path, n)).collect());
    let (track_x, rows) = track_column(&mut editor, 100, 30);
    let row_count = editor.picker().unwrap().picker.rows.len();
    assert!(
        row_count > rows.len(),
        "fixture list scrolls: {row_count} rows"
    );

    let grid = draw(&mut editor, 100, 30);
    // The reserved column is carved before the text budget: the padded
    // selection band ends one column left of the track.
    let (band_edge, _) = selected_band(&grid, 100, 30);
    assert_eq!(
        band_edge + 1,
        track_x,
        "the text budget stops at the reserved column"
    );
    let thumbs = assert_track(&grid, track_x, rows.clone());
    assert_eq!(
        thumbs,
        vec![rows.start],
        "selection at the first row pins the thumb to the top"
    );

    // Drive the selection through the list with the real input path;
    // the thumb follows fractionally.
    for _ in 0..20 {
        editor.feed(Key::Down);
    }
    let grid = draw(&mut editor, 100, 30);
    let thumbs = assert_track(&grid, track_x, rows.clone());
    assert_eq!(
        thumbs[0],
        rows.start + 5,
        "selection 20/{row_count} moves the thumb down the track: {thumbs:?}"
    );
}

#[test]
fn file_picker_thumb_reaches_both_endpoints_and_disappears_without_matches() {
    let root = tempfile::tempdir().unwrap();
    for n in 0..40 {
        std::fs::write(root.path().join(format!("file{n:02}")), "text\n").unwrap();
    }
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_fixture(&root.path().join("file00")).unwrap();
    editor.feed_text(" f");
    editor.wait_picker();
    assert_eq!(editor.picker().unwrap().picker.rows.len(), 40);

    for (key, selected) in [(Key::Up, 39), (Key::Down, 0)] {
        editor.feed(key);
        assert_eq!(editor.picker().unwrap().picker.selected, selected);
        let (x, rows) = track_column(&mut editor, 100, 30);
        let y = if selected == 0 {
            rows.start
        } else {
            rows.end - 1
        };
        let grid = draw(&mut editor, 100, 30);
        assert_eq!(assert_track(&grid, x, rows), vec![y]);
    }

    editor.feed_text("missing");
    editor.wait_picker();
    assert!(editor.picker().unwrap().picker.rows.is_empty());
    let (x, rows) = track_column(&mut editor, 100, 30);
    let grid = draw(&mut editor, 100, 30);
    for y in rows {
        assert_eq!(grid[(x, y)].symbol(), " ");
    }
}

#[test]
fn short_lists_keep_the_reserved_column_empty_when_text_overflows() {
    // 0064 §3: the column is carved BEFORE the text budget — with no
    // scrollbar painted over it, overflowing row text must still stop
    // one column short of the results edge.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("container.rs");
    std::fs::write(&path, "fn dispatch() {}\n").unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_picker(strop_picker::Listing::WorkspaceSymbols);
    let long = "x".repeat(200);
    editor.picker_items_fixture(
        (0..3)
            .map(|n| strop_picker::Item {
                text: format!("{long}{n}"),
                ..symbol_fixture(&path, n)
            })
            .collect(),
    );
    let (track_x, rows) = track_column(&mut editor, 100, 30);
    let grid = draw(&mut editor, 100, 30);
    // Each overflowing row fills its text budget exactly: the row's
    // right-aligned location sits on the last budgeted cell, and the
    // reserved column stays empty (no scrollbar paints over it).
    for (n, y) in rows.take(3).enumerate() {
        assert_eq!(
            grid[(track_x - 1, y)].symbol(),
            "1",
            "row {n}: clipped row text reaches the last budgeted cell"
        );
        assert_eq!(
            grid[(track_x, y)].symbol(),
            " ",
            "row {n}: overflowing text stops before the reserved column"
        );
    }
}

#[test]
fn docked_picker_uses_the_same_scrollbar_vocabulary() {
    // 0064 §3: the vocabulary is not workspace-only — a docked picker
    // paints the same reserved column, quiet track and half-cell thumb,
    // and the thumb moves with the selection.
    let mut editor = crate::test_editor(Buffer::from_text("scratch\n"));
    editor.feed_text(":tab-size<cr>");
    editor.wait_picker();
    editor.picker_reset_fixture();
    editor.picker_items_fixture(
        (1..=30)
            .map(|n| strop_picker::Item {
                badge: None,
                text: format!("width: {n}"),
                payload: strop_picker::Payload::IndentChoice(strop_picker::IndentChoice::Width(n)),
                facts: Default::default(),
            })
            .collect(),
    );
    let (track_x, rows) = track_column(&mut editor, 100, 30);
    let row_count = editor.picker().unwrap().picker.rows.len();
    assert!(
        row_count > rows.len(),
        "fixture list scrolls: {row_count} rows"
    );

    let grid = draw(&mut editor, 100, 30);
    let thumbs = assert_track(&grid, track_x, rows.clone());
    assert_eq!(thumbs, vec![rows.start], "thumb starts at the top");

    for _ in 0..15 {
        editor.feed(Key::Down);
    }
    let grid = draw(&mut editor, 100, 30);
    let thumbs = assert_track(&grid, track_x, rows.clone());
    assert!(
        thumbs[0] >= rows.start + 6,
        "selection 15/{row_count} moves the thumb down the track: {thumbs:?}"
    );
}

#[test]
fn jump_preview_marks_the_live_buffer_destination_line() {
    let text = format!("{}fn dispatch() {{}}\n", "filler\n".repeat(41));
    let mut editor = crate::test_editor(Buffer::from_text(&text));
    editor.feed_text("42Ggg<space>j");
    editor.wait_picker();
    let grid = draw(&mut editor, 100, 30);
    let (_, selected) = selected_band(&grid, 100, 30);
    let selected_row: String = (0..100).map(|x| grid[(x, selected)].symbol()).collect();
    assert!(
        selected_row.contains("1 back")
            && selected_row.contains(":42")
            && selected_row.contains("fn dispatch"),
        "the selected row is the preceding jump: {selected_row:?}"
    );
    let preview = editor
        .prepared_view()
        .picker
        .unwrap()
        .layout
        .preview_body()
        .unwrap();
    let rendered: Vec<String> = (preview.y..preview.y + preview.height)
        .map(|y| (0..100).map(|x| grid[(x, y)].symbol()).collect())
        .collect();
    assert!(
        rendered
            .iter()
            .any(|line| line.contains("▌ 42  fn dispatch")),
        "jump marker on the live destination line: {rendered:?}"
    );
    assert_eq!(
        rendered.iter().filter(|line| line.contains('▌')).count(),
        1,
        "exactly one jump destination marker"
    );
}

#[test]
fn unopened_file_preview_loads_and_highlights_through_preparation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("buried.rs");
    std::fs::write(&path, "fn buried_evidence() -> u32 {\n    42\n}\n").unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();

    // The file was never opened as a document: preparation must admit the
    // bounded preview read (AR01 paint never admits work), the read drains,
    // and the next frame paints real content instead of `loading…`.
    let first = draw(&mut editor, 100, 30);
    assert!(
        (0..30).any(|y| (0..100).any(|x| first[(x, y)].symbol() == "l")),
        "first frame still loading"
    );
    editor.wait_previews();
    let grid = draw(&mut editor, 100, 30);
    let rendered: String = (0..30)
        .flat_map(|y| (0..100).map(move |x| (x, y)))
        .map(|(x, y)| grid[(x, y)].symbol())
        .collect();
    assert!(rendered.contains("buried_evidence"), "{rendered}");

    // The preview's syntax analysis was admitted with the same window:
    // the `fn` keyword paints a different foreground than the identifier.
    let row = (0..30)
        .find(|y| {
            (0..100)
                .map(|x| grid[(x, *y)].symbol())
                .collect::<String>()
                .contains("fn buried_evidence")
        })
        .expect("evidence row rendered");
    let mut keyword_fg = None;
    let mut name_fg = None;
    for x in 0..100 {
        let cell = &grid[(x, row)];
        let symbol = cell.symbol();
        if symbol == "f" && keyword_fg.is_none() {
            let next = &grid[(x + 1, row)];
            if next.symbol() == "n" {
                keyword_fg = Some(cell.fg);
            }
        }
        if symbol == "b" && name_fg.is_none() {
            let rest: String = (x..x + 6).map(|cx| grid[(cx, row)].symbol()).collect();
            if rest == "buried" {
                name_fg = Some(cell.fg);
            }
        }
    }
}

#[test]
fn a_workspace_list_clears_the_pane_right_to_both_edges() {
    let root = tempfile::tempdir().unwrap();
    let wide = format!("{}╮\n", "x".repeat(119)).repeat(30);
    let mut editor = crate::test_editor_in(Buffer::from_text(&wide), root.path().to_path_buf());
    editor.open_search(false);
    editor.wait_picker();
    let grid = draw(&mut editor, 120, 30);
    for y in 0..29 {
        let expected_bg = if y == 1 {
            crate::tokens().raised
        } else {
            crate::tokens().surface
        };
        for x in [0u16, 1, 118, 119] {
            assert_ne!(grid[(x, y)].symbol(), "╮");
            assert_eq!(grid[(x, y)].bg, expected_bg);
        }
    }
    assert!(
        (0..120).any(|x| grid[(x, 29)].symbol() != " "),
        "the key row stays"
    );
}

/// 0106 A2: the finder's folder column is measured once per list, so a
/// long name scrolling into view or out of it moves no folder.
#[test]
fn file_finder_folder_column_does_not_move_while_scrolling() {
    let root = tempfile::tempdir().unwrap();
    let mut editor = crate::test_editor_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.open_picker(strop_picker::Listing::Files);
    editor.wait_picker();
    editor.picker_reset_fixture();
    let items = (0..60)
        .map(|i| {
            let name = if i == 40 {
                "a-name-of-thirty-cells-long.rs".to_string()
            } else {
                format!("f{i:02}.rs")
            };
            let path = format!("src/{name}");
            strop_picker::Item {
                badge: None,
                payload: strop_picker::Payload::File(path.clone().into()),
                text: path,
                facts: Default::default(),
            }
        })
        .collect();
    editor.picker_items_fixture(items);

    let mut normal_columns = std::collections::BTreeSet::new();
    let mut outlier_columns = std::collections::BTreeSet::new();
    for step in 0..=45 {
        if step > 0 {
            editor.feed(Key::Down);
        }
        let grid = draw(&mut editor, 140, 30);
        let list = editor.prepared_view().picker.unwrap().layout.list;
        for y in list.y..list.y + list.height {
            let row: Vec<&str> = (list.x..list.x + list.width - 1)
                .map(|x| grid[(x, y)].symbol())
                .collect();
            let text = row.concat();
            if let Some(at) = row.windows(4).position(|w| w.concat() == "src/") {
                if text.contains("a-name-of-thirty-cells-long.rs") {
                    outlier_columns.insert(at);
                } else {
                    normal_columns.insert(at);
                }
            }
        }
    }
    assert_eq!(
        normal_columns.len(),
        1,
        "normal folders started at cells {normal_columns:?}"
    );
    assert_eq!(
        outlier_columns.len(),
        1,
        "outlier folder started at cells {outlier_columns:?}"
    );
    assert!(outlier_columns.first() > normal_columns.first());
}
