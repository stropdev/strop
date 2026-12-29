//! Building a [`crate::world::Observation`] from [`Editor`] (#501).

use super::{tabs, Editor, Layout};
use crate::world::Observation;

impl Editor {
    /// The editor as an observer sees it. Reads only; builds the buffer's
    /// text, so a caller on a hot path that does not need it wants
    /// [`state_json`].
    ///
    /// Needs an open document ([`Editor::has_documents`]).
    pub fn observation(&self) -> Observation {
        self.observation_with_text(true)
    }

    pub(super) fn observation_with_text(&self, with_text: bool) -> Observation {
        let registers = ['0', '1', '2', '-', 'a', 'b']
            .into_iter()
            .map(|name| (name.to_string(), self.register(Some(name)).text))
            .collect();
        let sels = self.sels();
        let selections = std::iter::once(sels.primary())
            .chain(sels.extra_heads().iter().copied())
            .collect();
        Observation {
            text: if with_text {
                self.buf().text().to_string()
            } else {
                String::new()
            },
            // an open command line is its own state (the differential
            // harness compares it with Neovim's `mode()`)
            mode: if self.cmdline.is_open() {
                "COMMAND"
            } else {
                self.world.mode.chip()
            }
            .to_owned(),
            cursor: self.head(),
            line: self.buf().line_of(self.head()).saturating_add(1),
            col: self.buf().col_of(self.head()).saturating_add(1),
            selections,
            extra_cursors: self.extra_selections().iter().map(|s| s.head).collect(),
            cmdline: self.cmdline.text().to_owned(),
            message: self.world.message.clone(),
            panes: self.world.panes.len(),
            active_pane: self.world.active_pane,
            layout: self.layout().outline(),
            tabs: self.world.tabs.layouts().map(Layout::outline).collect(),
            active_tab: tabs::current(self),
            picker: self.picker_open(),
            picker_input: self
                .picker
                .active
                .as_ref()
                .map(|glue| glue.picker.input.text().to_string()),
            picker_items: self
                .picker
                .active
                .as_ref()
                .map(|glue| glue.picker.items.len()),
            picker_streaming: self
                .picker
                .active
                .as_ref()
                .map(|glue| glue.picker.streaming),
            register: self.register(None).text,
            registers,
            dirty: self.buf().is_dirty(),
            dirty_buffers: self
                .world
                .docs
                .iter()
                .filter(|(_, doc)| doc.buf().is_dirty())
                .count(),
            completion: self.completion_snapshot(true),
        }
    }
}
