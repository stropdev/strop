//! Double click in a list buffer, Alt-click and Ctrl-click.

use crate::view::ViewGeometry;
use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind};
use strop_core::Buffer;

use crate::editor::{Editor, Mode};

const GEOMETRY: ViewGeometry = ViewGeometry {
    columns: 60,
    rows: 12,
};

fn press(editor: &mut Editor, (column, row): (u16, u16), modifiers: Modifiers, clicks: u8) {
    editor.handle_frontend_input(Input::Mouse(MouseEvent {
        kind: MouseKind::Press(MouseButton::Left),
        column,
        row,
        modifiers,
        clicks,
    }));
}

fn plain(editor: &mut Editor, at: (u16, u16), clicks: u8) {
    press(editor, at, Modifiers::default(), clicks);
}

const ALT: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: true,
    super_key: false,
    hyper: false,
    meta: false,
};
const CTRL: Modifiers = Modifiers {
    control: true,
    alt: false,
    ..ALT
};

/// The screen cell of text cell `cell` on row `row` of the first pane.
fn cell(editor: &Editor, row: usize, cell: usize) -> (u16, u16) {
    let pane = editor.prepared_view().panes[0];
    let x = usize::from(pane.budget.x) + editor.left_inset(pane.doc) + cell;
    (
        u16::try_from(x).unwrap(),
        pane.budget.y + u16::try_from(row).unwrap(),
    )
}

#[test]
fn a_double_click_in_a_folder_opens_the_entry_a_single_click_only_selects() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("child")).unwrap();
    std::fs::write(root.path().join("child/inner.txt"), "inside\n").unwrap();
    std::fs::write(root.path().join("other.txt"), "outside\n").unwrap();
    let mut editor = Editor::new_in(Buffer::from_text("origin\n"), root.path().to_path_buf());
    editor.feed_text(":e .<cr>");
    editor.wait_io().unwrap();
    editor.prepare_view(GEOMETRY);
    assert_eq!(editor.buf().text(), "child/\nother.txt\n");
    let at = cell(&editor, 1, 2);
    plain(&mut editor, at, 1);
    assert_eq!(
        editor.buf().line_of(editor.head()),
        1,
        "the row is selected"
    );
    assert!(editor.directory().is_some(), "one click does not open it");
    plain(&mut editor, at, 2);
    editor.wait_io().unwrap();
    assert!(editor.directory().is_none());
    assert_eq!(editor.buf().text(), "outside\n");
}

#[test]
fn a_double_click_in_a_text_buffer_still_selects_the_word() {
    let mut editor = Editor::new(Buffer::from_text("alpha beta\n"));
    editor.prepare_view(GEOMETRY);
    let at = cell(&editor, 0, 7);
    plain(&mut editor, at, 2);
    assert_eq!(editor.world.mode, Mode::Visual);
}

#[test]
fn alt_click_plants_a_cursor_and_alt_click_on_it_removes_it() {
    let mut editor = Editor::new(Buffer::from_text("alpha beta\ngamma delta\n"));
    editor.prepare_view(GEOMETRY);
    let first = cell(&editor, 0, 6);
    let second = cell(&editor, 1, 2);
    press(&mut editor, first, ALT, 1);
    press(&mut editor, second, ALT, 1);
    // the primary stayed, two cursors were planted
    assert_eq!(editor.head(), 0);
    assert_eq!(editor.sels().count(), 3);
    let mut heads = editor.sels().heads();
    heads.sort_unstable();
    assert_eq!(heads, [0, 6, 13]);
    // the same cell again takes that cursor away
    press(&mut editor, first, ALT, 1);
    let mut heads = editor.sels().heads();
    heads.sort_unstable();
    assert_eq!(heads, [0, 13]);
    // the cursors edit together
    editor.feed_text("x");
    assert_eq!(editor.buf().text(), "lpha beta\ngama delta\n");
}

#[test]
fn alt_click_on_the_primary_or_in_visual_changes_nothing() {
    let mut editor = Editor::new(Buffer::from_text("alpha beta\n"));
    editor.prepare_view(GEOMETRY);
    let on_primary = cell(&editor, 0, 0);
    press(&mut editor, on_primary, ALT, 1);
    assert_eq!(editor.sels().count(), 1);
    editor.feed_text("v");
    let elsewhere = cell(&editor, 0, 5);
    press(&mut editor, elsewhere, ALT, 1);
    assert_eq!(editor.sels().count(), 1);
    assert_eq!(editor.world.mode, Mode::Visual);
}

#[test]
fn ctrl_click_places_the_cursor_and_runs_go_to_definition() {
    let at_pointer = |modifiers: Modifiers| {
        let mut editor = Editor::new(Buffer::from_text("alpha beta\ngamma delta\n"));
        editor.prepare_view(GEOMETRY);
        let at = cell(&editor, 1, 3);
        press(&mut editor, at, modifiers, 1);
        editor
    };
    let ctrl = at_pointer(CTRL);
    assert_eq!(ctrl.head(), 14);
    // what `gd` says with the cursor there, and the plain click says nothing
    let mut keys = at_pointer(Modifiers::default());
    assert_eq!(keys.head(), 14);
    let quiet = keys.world.message.clone();
    keys.feed_text("gd");
    assert_ne!(
        keys.world.message, quiet,
        "`gd` has something to say without a server"
    );
    assert_eq!(ctrl.world.message, keys.world.message);
}
