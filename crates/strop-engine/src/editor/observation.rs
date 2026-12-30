//! Building a [`crate::world::Observation`] from [`Editor`] (#501).

use super::{tabs, Editor, Layout};
use crate::world::Observation;

pub(super) fn build(editor: &Editor, with_text: bool) -> Observation {
    let registers = ['0', '1', '2', '-', 'a', 'b']
        .into_iter()
        .map(|name| (name.to_string(), editor.register(Some(name)).text))
        .collect();
    let sels = editor.sels();
    let selections = std::iter::once(sels.primary())
        .chain(sels.extra_heads().iter().copied())
        .collect();
    Observation {
        text: if with_text {
            editor.buf().text().to_string()
        } else {
            String::new()
        },
        // an open command line is its own state (the differential
        // harness compares it with Neovim's `mode()`)
        mode: if editor.cmdline.is_open() {
            "COMMAND"
        } else {
            editor.world.mode.chip()
        }
        .to_owned(),
        cursor: editor.head(),
        line: editor.buf().line_of(editor.head()).saturating_add(1),
        col: editor.buf().col_of(editor.head()).saturating_add(1),
        selections,
        extra_cursors: editor.extra_selections().iter().map(|s| s.head).collect(),
        cmdline: editor.cmdline.text().to_owned(),
        message: editor.world.message.clone(),
        panes: editor.world.windows.panes.len(),
        active_pane: editor.world.windows.active_pane,
        layout: editor.layout().outline(),
        tabs: editor
            .world
            .windows
            .tabs
            .layouts()
            .map(Layout::outline)
            .collect(),
        active_tab: tabs::current(editor),
        picker: editor.picker_open(),
        picker_input: editor
            .picker
            .active
            .as_ref()
            .map(|glue| glue.picker.inputs.search.text().to_string()),
        picker_items: editor
            .picker
            .active
            .as_ref()
            .map(|glue| glue.picker.items.len()),
        picker_streaming: editor
            .picker
            .active
            .as_ref()
            .map(|glue| glue.picker.streaming),
        register: editor.register(None).text,
        registers,
        dirty: editor.buf().is_dirty(),
        dirty_buffers: editor
            .world
            .docs
            .iter()
            .filter(|(_, doc)| doc.buf().is_dirty())
            .count(),
        completion: editor.completion_snapshot(true),
    }
}
