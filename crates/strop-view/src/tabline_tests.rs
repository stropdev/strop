//! The tab line (plans/0113 §8.4): what fits at every width, the inks,
//! and the row it takes from the panes.

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::Buffer;

use crate::editor::Editor;
use strop_engine::view::clip::width;
use strop_engine::view::tabline::{fit, runs, Tab};

fn tab(number: usize, name: &str, more: usize, unsaved: bool) -> Tab {
    Tab::new(number.to_string(), name.to_owned(), more, unsaved)
}

/// The row as text, padded with the band to `columns` cells.
fn row(tabs: &[Tab], current: usize, columns: usize) -> String {
    let text: String = runs(tabs, current, columns)
        .into_iter()
        .map(|run| run.text)
        .collect();
    let pad = columns.saturating_sub(width(&text));
    format!("{text}{}", " ".repeat(pad))
}

fn six() -> Vec<Tab> {
    vec![
        tab(1, "layout.rs", 2, false),
        tab(2, "statusline.rs", 0, true),
        tab(3, "golden_modeline_tests.rs", 1, false),
        tab(4, "1:fish", 0, false),
        tab(5, "Cargo.toml", 0, false),
        tab(6, "breadcrumb.md", 0, false),
    ]
}

fn twenty() -> Vec<Tab> {
    (1..=20)
        .map(|k| tab(k, &format!("file_{k}.rs"), 0, k == 3))
        .collect()
}

/// §5.2's targets, cell for cell.
#[test]
fn the_rows_of_the_plan() {
    let three = [
        tab(1, "layout.rs", 1, true),
        tab(2, "statusline.rs", 0, true),
        tab(3, "[scratch]", 0, false),
    ];
    for (tabs, current, columns, expected) in [
        (
            &three[..],
            0,
            80,
            " 1 layout.rs +1 ●  2 statusline.rs ●  3 [scratch]                               ",
        ),
        (
            &six()[..],
            2,
            120,
            " 1 layout.rs +2  2 statusline.rs ●  3 golden_modeline_tests.rs +1  4 1:fish  5 Cargo.toml  6 breadcrumb.md              ",
        ),
        (
            &six()[..],
            2,
            80,
            " 1 layout.… +2  2 statusl… ●  3 golden_… +1  4 1:fish  5 Cargo.t…  6 breadcr…   ",
        ),
        (
            &six()[..],
            2,
            64,
            " 1 +2  2 ●  3 golden_modeline_tests.rs +1  4  5  6              ",
        ),
        (
            &six()[..],
            2,
            48,
            " 1 +2  2 ●  3 golden_modeline_test… +1  4  5  6 ",
        ),
        (
            &twenty()[..],
            0,
            48,
            " 1 file_…  2  3 ●  4  5  6  7  8  9  10  11 ›   ",
        ),
        (
            &twenty()[..],
            10,
            48,
            "‹ 7  8  9  10  11 file_…  12  13  14  15  16 ›  ",
        ),
        (
            &twenty()[..],
            19,
            48,
            "‹ 11  12  13  14  15  16  17  18  19  20 file_… ",
        ),
    ] {
        assert_eq!(row(tabs, current, columns), expected, "{columns} columns");
    }
}

/// The kernel proves the current label always shows and the row fits
/// (`strop_engine::view::tabline_fit`, property-tested); these boundary cases check
/// the painted row against it: one tab page, a row narrower than the
/// current label, a row exactly as wide as the whole labels and one cell
/// short of it, and wide names that cut at a cell boundary.
#[test]
fn the_current_label_always_shows_and_the_row_fits() {
    let wide: Vec<Tab> = (1..=7)
        .map(|k| tab(k, &"界".repeat(k + 4), k % 3, k % 4 == 0))
        .collect();
    let whole = |tabs: &[Tab]| -> usize {
        runs(tabs, 0, usize::MAX)
            .iter()
            .map(|run| width(&run.text))
            .sum()
    };
    let cases: Vec<(Vec<Tab>, Vec<usize>)> = vec![
        (vec![tab(1, "only.rs", 0, true)], vec![1, 5, 13, 200]),
        (six(), vec![1, 3, whole(&six()) - 1, whole(&six()), 200]),
        (
            twenty(),
            vec![1, 4, 48, whole(&twenty()) - 1, whole(&twenty())],
        ),
        (wide.clone(), vec![2, 9, 30, whole(&wide) - 1, whole(&wide)]),
    ];
    for (tabs, widths) in cases {
        let count = tabs.len();
        for current in [0, count / 2, count - 1] {
            for &columns in &widths {
                let runs = runs(&tabs, current, columns);
                let here: String = runs
                    .iter()
                    .filter(|run| run.here)
                    .map(|run| run.text.as_str())
                    .collect();
                assert!(
                    here.starts_with(&format!(" {} ", current + 1)),
                    "{count} tabs, current {current}, {columns} columns: {here:?}"
                );
                let total: usize = runs.iter().map(|run| width(&run.text)).sum();
                let fit = fit(&tabs, current, columns);
                assert!(
                    total <= columns || (fit.first, fit.end) == (current, current + 1),
                    "{count} tabs, current {current}, {columns} columns: {total}"
                );
            }
        }
    }
}

fn paint(editor: &mut Editor, columns: u16, rows: u16) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    terminal.backend().buffer().clone()
}

/// The current label is the only thing on the row on the text
/// background; `●` is the warning ink; only the active name has the accent.
#[test]
fn the_current_label_sits_on_the_text_background() {
    let t = crate::tokens();
    let mut editor = crate::test_editor(Buffer::from_text("one\n"));
    editor.feed_text(":tab split<cr>x:tabnew<cr>");
    let grid = paint(&mut editor, 60, 8);
    let row: String = (0..60).map(|x| grid[(x, 0)].symbol().to_owned()).collect();
    assert!(
        row.starts_with(" 1 [scratch] ●  2 [scratch] ●  3 [scratch] "),
        "{row:?}"
    );
    let current = row[..row.find(" 3 ").unwrap()].chars().count();
    for x in 0..60u16 {
        let cell = &grid[(x, 0)];
        let on_current = (current..current + 13).contains(&usize::from(x));
        assert_eq!(
            cell.bg,
            if on_current { t.base } else { t.surface },
            "cell {x}"
        );
        assert_eq!(
            cell.fg == crate::style::color(t.id.palette().accent),
            on_current && (current + 3..current + 12).contains(&usize::from(x)),
            "cell {x}"
        );
        if cell.symbol() == "●" {
            assert_eq!(cell.fg, t.diag.warning, "cell {x}");
        }
    }
}

/// With two tab pages the panes start on row 1 and the modeline stays the
/// last row; with one, nothing moves.
#[test]
fn the_tab_line_takes_the_top_row_from_the_panes() {
    let mut editor = crate::test_editor(Buffer::from_text("one\ntwo\n"));
    paint(&mut editor, 40, 10);
    let pane = editor.prepared_view().panes[0].rect;
    assert_eq!((pane.y, pane.height), (0, 9));
    editor.feed_text(":vs<cr>:tab split<cr>");
    paint(&mut editor, 40, 10);
    let pane = editor.prepared_view().panes[0].rect;
    assert_eq!((pane.y, pane.height), (1, 8));
    editor.feed_text("gt");
    paint(&mut editor, 40, 10);
    let panes = &editor.prepared_view().panes;
    assert_eq!(panes.len(), 2);
    assert!(
        panes.iter().all(|pane| pane.rect.y == 2),
        "a title row under the tab line"
    );
    assert!(panes.iter().all(|pane| pane.rect.y + pane.rect.height == 9));
    editor.feed_text(":tabo<cr>");
    paint(&mut editor, 40, 10);
    assert!(editor
        .prepared_view()
        .panes
        .iter()
        .all(|pane| pane.rect.y == 1));
}

/// The row paints from a `TabLine` alone: no `Editor` is built.
#[test]
fn the_row_paints_from_a_value_without_an_editor() {
    use strop_engine::view::{TabEntry, TabLine};
    let entry = |number, name: &str| TabEntry {
        number,
        name: name.to_owned(),
        more: 0,
        unsaved: number == 2,
    };
    let line = TabLine {
        tabs: vec![entry(1, "a.rs"), entry(2, "b.rs")],
        current: 0,
    };
    let mut terminal = Terminal::new(TestBackend::new(24, 1)).unwrap();
    terminal
        .draw(|frame| super::tabline::render(&line, &crate::tokens(), frame, frame.area()))
        .unwrap();
    let text = crate::grid_text(terminal.backend().buffer(), 1);
    assert_eq!(text.trim_end(), " 1 a.rs  2 b.rs ●");
}

/// The hit map of a row, one character per cell: the tab page's number for a
/// label, `.` for an arrow or the band past the labels.
fn hit_map(tabs: &[Tab], current: usize, columns: usize) -> String {
    let line = strop_engine::view::TabLine {
        tabs: tabs
            .iter()
            .map(|tab| strop_engine::view::TabEntry {
                number: tab.number.parse().unwrap(),
                name: tab.name.clone(),
                more: tab.more,
                unsaved: tab.unsaved,
            })
            .collect(),
        current,
    };
    (0..columns)
        .map(|column| {
            strop_engine::view::tabline::tab_at(&line, columns, column).map_or('.', |tab| {
                char::from_digit(u32::try_from(tab + 1).unwrap(), 10).unwrap()
            })
        })
        .collect()
}

/// Where a click lands on the row where names are cut (70 and 56
/// columns), dropped (40), and tab pages scroll out (30 and 20): one
/// character per cell, the tab page"s number on a label, `.` on an arrow or
/// the band. Each map sits under the row the painter draws.
#[test]
fn the_hit_regions_follow_the_cut_names() {
    for (current, columns, row, hits) in [
        (
            2,
            70,
            " 1 layou… +2  2 statu… ●  3 golde… +1  4 1:fish  5 Cargo…  6 bread…   ",
            "11111111111112222222222223333333333333444444444455555555556666666666..",
        ),
        (
            2,
            56,
            " 1 +2  2 ●  3 golden_modeline_tests.rs +1  4  5  6      ",
            "111111222223333333333333333333333333333333444555666.....",
        ),
        (
            2,
            40,
            " 1 +2  2 ●  3 golden_model… +1  4  5  6 ",
            "1111112222233333333333333333333444555666",
        ),
        (
            2,
            30,
            "‹ 2 ●  3 golde… +1  4  5  6   ",
            ".222223333333333333444555666..",
        ),
        (2, 20, "‹ 3 golde… +1  4 ›  ", ".3333333333333444..."),
        (
            0,
            70,
            " 1 layou… +2  2 statu… ●  3 golde… +1  4 1:fish  5 Cargo…  6 bread…   ",
            "11111111111112222222222223333333333333444444444455555555556666666666..",
        ),
        (
            0,
            56,
            " 1 layout.rs +2  2 ●  3 +1  4  5  6                     ",
            "111111111111111122222333333444555666....................",
        ),
        (
            0,
            40,
            " 1 layout.rs +2  2 ●  3 +1  4  5  6     ",
            "111111111111111122222333333444555666....",
        ),
        (
            0,
            30,
            " 1 layou… +2  2 ●  3 +1  4 ›  ",
            "111111111111122222333333444...",
        ),
        (0, 20, " 1 layou… +2  2 ● › ", "111111111111122222.."),
    ] {
        let tabs = six();
        assert_eq!(self::row(&tabs, current, columns), row, "{columns} columns");
        assert_eq!(hit_map(&tabs, current, columns), hits, "{columns} columns");
    }
}
