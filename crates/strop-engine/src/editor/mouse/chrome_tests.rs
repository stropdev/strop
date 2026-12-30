//! Clicks on the chrome around the text: tab labels, pane titles, and the
//! cards that swallow a click.

use crate::view::tabline::{runs, tabs};
use crate::view::ViewGeometry;
use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind};
use strop_core::Buffer;

use crate::editor::{paint_view, tabs as pages, Editor};

fn geometry(columns: u16) -> ViewGeometry {
    ViewGeometry { columns, rows: 12 }
}

fn click(editor: &mut Editor, (column, row): (u16, u16)) {
    editor.handle_frontend_input(Input::Mouse(MouseEvent {
        kind: MouseKind::Press(MouseButton::Left),
        column,
        row,
        modifiers: Modifiers::default(),
        clicks: 1,
    }));
}

/// An editor with `names` as tab pages, the first current, at `columns`.
fn paged(names: &[&str], columns: u16) -> Editor {
    let mut editor = Editor::new(Buffer::from_text("one\ntwo\n"));
    for name in names {
        editor.feed_text(&format!(":tabnew {name}<cr>"));
        editor.wait_io().unwrap();
    }
    editor.feed_text("1gt");
    editor.prepare_view(geometry(columns));
    editor
}

/// The first and last cell of every run that picks a tab page, per page.
fn regions(editor: &Editor, columns: u16) -> Vec<(usize, u16, u16)> {
    let line = paint_view::tab_line(editor);
    let mut at = 0u16;
    let mut regions: Vec<(usize, u16, u16)> = Vec::new();
    for run in runs(&tabs(&line), line.current, usize::from(columns)) {
        let width = u16::try_from(crate::view::clip::width(&run.text)).unwrap();
        if let Some(tab) = run.tab {
            match regions.last_mut() {
                Some(last) if last.0 == tab => last.2 = at + width - 1,
                _ => regions.push((tab, at, at + width - 1)),
            }
        }
        at += width;
    }
    regions
}

#[test]
fn a_click_on_a_tab_label_switches_to_that_tab_page() {
    let mut editor = paged(&["alpha.rs", "beta.rs"], 80);
    assert_eq!(pages::current(&editor), 0);
    // at 80 columns every label is whole, so the row does not reflow
    for (tab, first, last) in regions(&editor, 80).into_iter().rev() {
        for column in [first, last] {
            click(&mut editor, (column, 0));
            assert_eq!(pages::current(&editor), tab, "column {column}");
            editor.prepare_view(geometry(80));
        }
    }
}

#[test]
fn a_click_past_the_labels_or_below_the_row_leaves_the_tab_page() {
    let mut editor = paged(&["alpha.rs"], 80);
    let (_, _, end) = *regions(&editor, 80).last().unwrap();
    click(&mut editor, (end + 1, 0));
    click(&mut editor, (79, 0));
    assert_eq!(pages::current(&editor), 0);
}

#[test]
fn where_names_are_cut_a_click_hits_what_the_painter_drew() {
    // names cut to a few cells, and the last tab page's label still starts
    // where the cut labels end
    let names = [
        "a_very_long_file_name.rs",
        "another_long_name.rs",
        "third.rs",
    ];
    for columns in [60, 44, 30, 22] {
        for (tab, first, last) in regions(&paged(&names, columns), columns) {
            for column in [first, last] {
                // a fresh editor: the row reflows once another page is current
                let mut editor = paged(&names, columns);
                click(&mut editor, (column, 0));
                assert_eq!(
                    pages::current(&editor),
                    tab,
                    "{columns} columns, column {column}"
                );
            }
        }
    }
}

#[test]
fn a_click_on_a_pane_title_focuses_the_pane_and_keeps_the_cursor() {
    let mut editor = Editor::new(Buffer::from_text("left\nright\n"));
    editor.feed_text(":sp<cr>");
    editor.prepare_view(geometry(60));
    let other = 1 - editor.world.windows.active_pane;
    let head = editor.head();
    let rect = editor.prepared_view().panes[other].rect;
    click(&mut editor, (rect.x + 2, rect.y - 1));
    assert_eq!(editor.world.windows.active_pane, other);
    assert_eq!(
        editor.head(),
        head,
        "a title click does not move the cursor"
    );
    // and back, on the last cell of the title
    editor.prepare_view(geometry(60));
    let first = editor.prepared_view().panes[1 - other].rect;
    click(&mut editor, (first.x + first.width - 1, first.y - 1));
    assert_eq!(editor.world.windows.active_pane, 1 - other);
}

#[test]
fn a_card_that_owns_input_swallows_the_click() {
    let mut editor = Editor::new(Buffer::from_text("one\ntwo\n"));
    editor.prepare_view(geometry(60));
    editor
        .fixture_set_hover_card(Some("fn main()".to_owned()))
        .unwrap();
    let rect = editor.prepared_view().panes[0].rect;
    click(&mut editor, (rect.x + 1, rect.y + 1));
    assert_eq!(editor.head(), 0, "nothing behind the card is clicked");
}
