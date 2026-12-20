//! The mouse (mouse RFC): a click puts the cursor on the glyph under the
//! pointer in the pane under the pointer, a drag selects, the wheel scrolls
//! what the pointer is over. Reports arrive as typed [`MouseEvent`]s, click
//! counts already decided where the bytes were read, and go through the one
//! input path like keys: recorded, deferred behind pending work, never an
//! await. Where an event lands is decided against the frame on screen
//! (`hit`). The mouse keeps no state of its own: a press leaves the caret
//! where a drag's selection starts.

#[cfg(test)]
mod chrome_tests;
mod hit;
#[cfg(test)]
mod tests;

use strop_core::frontend_input::{MouseButton, MouseEvent, MouseKind, Wheel};
use strop_grammar as grammar;

use super::registers::PasteDestination;
use super::{Editor, Mode};

/// Lines one wheel step scrolls (Neovim's `mousescroll=ver:3`).
const WHEEL_LINES: usize = 3;
/// Cells one sideways wheel step scrolls (`mousescroll=hor:6`).
const WHEEL_CELLS: usize = 6;

/// One mouse report from the frontend.
pub(crate) fn handle(editor: &mut Editor, event: MouseEvent) {
    if !editor.mouse_capture() {
        return;
    }
    super::trace::record_mouse(editor, event);
    if editor.analysis.resolution.blocked()
        || editor.completion.defers_input()
        || !editor.analysis.resolution.queue.is_empty()
    {
        editor
            .analysis
            .resolution
            .queue
            .push_back(super::resolution::DeferredInput::Mouse(event));
        return;
    }
    editor.run_input_action(|editor| apply(editor, event));
    editor.recovery_after_event();
}

/// One report, its turn come.
pub(crate) fn apply(editor: &mut Editor, event: MouseEvent) {
    // a prompt, a picker or a menu owns the screen: nothing behind it is
    // clicked
    // (a card that owns input does the same)
    if editor.cmdline.is_open()
        || editor.picker_open()
        || editor.completion_menu().is_some()
        || editor.hover_card().is_some()
        || editor.recovery_offer().is_some()
    {
        return;
    }
    let MouseEvent {
        column,
        row,
        clicks,
        ..
    } = event;
    match event.kind {
        MouseKind::Wheel(wheel) => scroll(editor, wheel, column, row),
        MouseKind::Press(MouseButton::Left) => {
            if !chrome_press(editor, column, row) {
                left_press(editor, column, row, clicks);
            }
        }
        MouseKind::Drag(MouseButton::Left) => left_drag(editor, column, row),
        MouseKind::Press(MouseButton::Right) => extend_to(editor, column, row),
        MouseKind::Press(MouseButton::Middle) => put_at(editor, column, row),
        MouseKind::Release(_) | MouseKind::Drag(_) => {}
    }
}

/// The wheel scrolls the pane under the pointer without focusing it.
fn scroll(editor: &mut Editor, wheel: Wheel, column: u16, row: u16) {
    let Some(index) = hit::pane_at(editor, column, row) else {
        return;
    };
    if editor.panes[index].terminal_input {
        return;
    }
    match wheel {
        Wheel::Up => editor.scroll_pane(index, WHEEL_LINES, false),
        Wheel::Down => editor.scroll_pane(index, WHEEL_LINES, true),
        Wheel::Left => editor.scroll_pane_cells(index, WHEEL_CELLS, false),
        Wheel::Right => editor.scroll_pane_cells(index, WHEEL_CELLS, true),
    }
}

fn visual(editor: &Editor) -> bool {
    matches!(
        editor.mode,
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock
    )
}

/// Focus the pane under the pointer, end Visual, cancel a pending key;
/// the hit, resolved with the cursor rule of the mode left in.
fn point(editor: &mut Editor, column: u16, row: u16) -> Option<hit::Hit> {
    let index = hit::pane_at(editor, column, row)?;
    if editor.panes[index].terminal_input {
        editor.focus_pane(index);
        return None;
    }
    let top = editor.view.prepared.panes.get(index)?.view_top;
    // resolve before anything moves: the frame on screen decides
    let past_end = editor.mode == Mode::Insert;
    let hit = hit::hit_in(editor, index, column, row, top, past_end)?;
    if index != editor.active_pane {
        editor.focus_pane(index);
    }
    editor.walker.clear();
    if visual(editor) {
        editor.mode = Mode::Normal;
    }
    // a click is one cursor again (many-selections RFC, as built)
    editor.places.selecting.occurrence = None;
    editor.sels_mut().collapse_extras();
    Some(hit)
}

/// A press on the chrome around the text: a tab label switches to its tab
/// page, a pane's title row focuses the pane. `false` when the cell is
/// neither.
fn chrome_press(editor: &mut Editor, column: u16, row: u16) -> bool {
    if let Some(tab) = hit::tab_at(editor, column, row) {
        editor.walker.clear();
        super::tabs::go(editor, tab);
        return true;
    }
    if let Some(pane) = hit::title_at(editor, column, row) {
        editor.walker.clear();
        if visual(editor) {
            editor.mode = Mode::Normal;
        }
        editor.focus_pane(pane);
        return true;
    }
    false
}

/// Left press: the cursor to the glyph; a double click selects the word
/// (`iw`), a triple click the line (`V`).
fn left_press(editor: &mut Editor, column: u16, row: u16, clicks: u8) {
    let Some(hit) = point(editor, column, row) else {
        return;
    };
    editor.set_head(hit.byte);
    editor.clamp_cursor();
    if editor.mode == Mode::Insert {
        return;
    }
    match clicks {
        2 => {
            editor.enter_visual_mode(Mode::Visual);
            editor.select_visual_object(&grammar::Command {
                op: None,
                register: None,
                count: None,
                target: grammar::Target::Object {
                    inner: true,
                    obj: grammar::Object::Word,
                },
                force: None,
                keys: "iw".into(),
            });
        }
        3 => editor.enter_visual_mode(Mode::VisualLine),
        _ => {}
    }
}

/// Left drag in the focused pane: Visual from where the press left the
/// caret to the pointer. Past the pane's top or bottom edge each report
/// scrolls a line.
fn left_drag(editor: &mut Editor, column: u16, row: u16) {
    let index = editor.active_pane;
    let Some(budget) = editor
        .view
        .prepared
        .panes
        .get(index)
        .map(|pane| pane.budget)
    else {
        return;
    };
    if budget.height == 0 || editor.panes[index].terminal_input {
        return;
    }
    let bottom = budget.y + budget.height - 1;
    // inside the pane the frame on screen decides; at an edge the window
    // just scrolled, so its live top does
    let (row, top) = if row < budget.y {
        editor.scroll_pane(index, 1, false);
        (budget.y, editor.view_top())
    } else if row > bottom {
        editor.scroll_pane(index, 1, true);
        (bottom, editor.view_top())
    } else {
        (row, editor.view.prepared.panes[index].view_top)
    };
    let Some(hit) = hit::hit_in(editor, index, column, row, top, true) else {
        return;
    };
    if editor.mode == Mode::Insert {
        editor.set_head(hit.byte);
        return;
    }
    select_to(editor, hit.byte);
}

/// Right press: extend the selection to the pointer (`mousemodel=extend`).
fn extend_to(editor: &mut Editor, column: u16, row: u16) {
    let Some(index) = hit::pane_at(editor, column, row) else {
        return;
    };
    if index != editor.active_pane || editor.mode == Mode::Insert {
        return;
    }
    let top = editor.view.prepared.panes[index].view_top;
    let Some(hit) = hit::hit_in(editor, index, column, row, top, true) else {
        return;
    };
    editor.walker.clear();
    select_to(editor, hit.byte);
}

/// Visual from the anchor (the caret, outside Visual) to `byte`.
fn select_to(editor: &mut Editor, byte: usize) {
    let anchor = if visual(editor) {
        editor.anchor()
    } else {
        // a drag selects one range: the other cursors go
        editor.sels_mut().collapse_extras();
        editor.mode = Mode::Visual;
        editor.head()
    };
    editor.sels_mut().stretch_primary(anchor, byte);
    editor.view_mut().desired_column = None;
}

/// Middle press: put the `"*` register at the pointer.
fn put_at(editor: &mut Editor, column: u16, row: u16) {
    let Some(hit) = point(editor, column, row) else {
        return;
    };
    editor.set_head(hit.byte);
    editor.clamp_cursor();
    if editor.mode == Mode::Insert {
        editor.paste_from(Some('*'), PasteDestination::Insert);
    } else {
        editor.paste(Some('*'), 1, true);
    }
}
