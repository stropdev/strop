//! Splits (0001 pillar 4: splits are core vim grammar). The panes form
//! vim's window tree (plans/0104, `layout.rs`): `:sp` and `:vs` divide the
//! current pane and nest as needed; closing one gives its cells to its
//! neighbours. `panes[k]` is window `k` in reading order. Documents are
//! shared between panes; the selections and scroll are per-pane (0014: the
//! pane OWNS them — no sync_to/from_pane copy-back, the active pane's state
//! is the editor's).

use strop_core::id::DocumentId;

use super::{document::DocumentSource, feedback::Notice, Editor};
pub(crate) use crate::world::panes::{Axis, Layout, Pane};
pub(crate) use crate::world::panes::{CloseIntent, Closing};

mod focus;

impl Editor {
    /// A focus change leaves the original pane alive, so only the document
    /// needs a copy. A buffer switch replaces the pane's live view as well.
    pub(super) fn remember_place(&mut self, leaving_buffer: bool) {
        let id = self.current();
        if !self.world.docs.get(id).is_some_and(|d| {
            matches!(
                d.source,
                DocumentSource::File | DocumentSource::Scratch | DocumentSource::Remote(_)
            )
        }) {
            return;
        }
        let record = self.jump_record();
        if leaving_buffer {
            self.view_mut().remember(record.clone());
        }
        if let Some(doc) = self.world.docs.get_mut(id) {
            doc.last_view = Some(record);
        }
    }

    pub(super) fn pane_for_document(&self, id: DocumentId) -> Pane {
        let mut pane = Pane::fresh(id, self.view().jumps.clone());
        pane.bind(id, self.world.docs.get(id));
        pane
    }
    /// The active pane — the editor's selections/scroll ARE its state.
    #[inline]
    pub fn view(&self) -> &Pane {
        &self.world.windows.panes[self.world.windows.active_pane]
    }

    /// Engine-internal pane mutation (0056 AR02): the frontend reads
    /// through [`Editor::view`]/[`Editor::panes`] and moves viewports
    /// through admitted actions and [`Editor::prepare_view`].
    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut Pane {
        &mut self.world.windows.panes[self.world.windows.active_pane]
    }

    /// Readonly pane list (0056 AR02): frontends lay out and stamp
    /// against this; splits/focus go through admitted actions.
    pub fn panes(&self) -> &[Pane] {
        &self.world.windows.panes
    }

    #[inline]
    pub fn active_pane(&self) -> usize {
        self.world.windows.active_pane
    }

    /// The window tree.
    #[inline]
    pub(crate) fn layout(&self) -> &Layout {
        &self.world.windows.tabs.layout
    }

    pub(super) fn layout_matches_panes(&self) -> bool {
        self.world.windows.tabs.layout.well_formed()
            && self.world.windows.tabs.layout.leaves() == self.world.windows.panes.len().max(1)
            && (self.world.windows.panes.is_empty()
                || self.world.windows.active_pane < self.world.windows.panes.len())
    }

    /// The new pane opens after the active one along `axis` and takes focus.
    fn insert_pane(&mut self, axis: Axis, pane: Pane) {
        self.remember_place(false);
        self.world
            .windows
            .tabs
            .layout
            .split(self.world.windows.active_pane, axis);
        self.world
            .windows
            .panes
            .insert(self.world.windows.active_pane + 1, pane);
        self.world.windows.panes[self.world.windows.active_pane].focused = self.world.focus_epoch;
        self.world.windows.active_pane += 1;
        self.world.focus_epoch += 1;
        debug_assert!(self.layout_matches_panes());
    }

    /// Close the active pane (two or more); its neighbour takes its cells
    /// and the focus.
    fn remove_active_pane(&mut self) {
        self.remember_place(false);
        let focus = self
            .world
            .windows
            .tabs
            .layout
            .remove(self.world.windows.active_pane);
        self.world
            .windows
            .panes
            .remove(self.world.windows.active_pane);
        self.world.windows.active_pane = focus;
        self.world.focus_epoch += 1;
        debug_assert!(self.layout_matches_panes());
    }

    /// `:only`, `ctrl-w o`: the active pane becomes the only one.
    pub(crate) fn keep_only_active_pane(&mut self) {
        if self.world.windows.panes.len() < 2 {
            return;
        }
        self.cancel_cmdline();
        let only = self
            .world
            .windows
            .panes
            .swap_remove(self.world.windows.active_pane);
        self.world.windows.panes = vec![only];
        self.world.windows.tabs.layout = Layout::Leaf;
        self.world.windows.active_pane = 0;
        self.world.focus_epoch += 1;
        self.cancel_open(strop_core::worker::CancelReason::OwnerClosed);
        self.discover_git();
        debug_assert!(self.layout_matches_panes());
    }
    /// Split the active pane. `vertical` = `:vs` (new pane to the right).
    /// Without a path the pane shows the same document (the split point).
    pub fn split(&mut self, vertical: bool, path: Option<&str>) {
        if let Some(path) = path {
            self.request_user_open(path, super::io::OpenIntent::Split { vertical });
        } else {
            self.split_document(vertical, self.current());
        }
    }
    pub fn split_document(&mut self, vertical: bool, doc: strop_core::id::DocumentId) {
        self.split_view(vertical, doc);
        self.discover_git();
        self.lsp_attach_document(self.current());
    }

    /// A picker can copy the source view and record its origin in the new
    /// pane before switching. The landing owns service attachment in that case.
    pub(super) fn split_view(&mut self, vertical: bool, doc: DocumentId) {
        // a text prompt belongs to the pane/document it was opened on:
        // splitting away cancels it (R7) before any view state moves
        self.cancel_cmdline();
        self.cancel_open(strop_core::worker::CancelReason::Superseded);
        // A split copies the live view, not the old pane's private buffer history.
        let pane = if doc == self.current() {
            // a split makes a new window: it copies the view, not the identity
            Pane {
                id: crate::world::panes::next_id(),
                seen: Vec::new(),
                ..self.view().clone()
            }
        } else {
            self.pane_for_document(doc)
        };
        self.insert_pane(if vertical { Axis::Row } else { Axis::Column }, pane);
    }

    /// What `:q` on the active pane closes.
    pub(crate) fn closing(&self) -> Closing {
        let current = self.current();
        if self
            .cmdline
            .window
            .is_some_and(|window| window.doc == current)
        {
            Closing::CommandLineWindow
        } else if self.is_commit_message(current) {
            // closing the commit message is what commits (or aborts)
            Closing::Buffer
        } else if self.world.windows.panes.len() > 1 {
            Closing::Pane
        } else if self.world.windows.tabs.count() > 1 {
            Closing::TabPage
        } else {
            Closing::Buffer
        }
    }

    /// `ctrl-w c` and `:close` refuse here (Vim's E444): the last window
    /// of the last tab page. A commit message in a split still closes as
    /// a buffer, as it did before tab pages.
    pub(crate) fn closes_last_window(&self) -> bool {
        self.world.windows.panes.len() == 1 && self.closing() == Closing::Buffer
    }

    /// `:q`: the pane; a tab page's only pane closes the tab page; the
    /// last pane of the last tab page closes the buffer.
    pub(crate) fn close_pane_or_buffer(&mut self, force: bool) {
        match self.closing() {
            // `:q` in the command-line window closes it, buffer and all
            Closing::CommandLineWindow => super::cmdline::window::close(self),
            Closing::Pane => {
                self.cancel_cmdline();
                self.remove_active_pane();
                self.cancel_open(strop_core::worker::CancelReason::OwnerClosed);
                // the surviving pane's document may differ from the closed
                // pane's — git discovery follows the view, no copy-back
                self.discover_git();
            }
            // its buffers stay open, as with Neovim's 'hidden'
            Closing::TabPage => {
                super::tabs::close_current(self);
            }
            Closing::Buffer => {
                self.close_buffer_with_intent(force, CloseIntent::Quit);
            }
        }
    }

    /// `ctrl-w T`: the active pane leaves its tab page (closed there as
    /// `ctrl-w c` would) and becomes the only pane of a new one after it.
    fn pane_to_tab(&mut self) {
        if let Some(refused) = super::tabs::refusal(self) {
            self.world.message = refused.into();
            return;
        }
        if self.world.windows.panes.len() == 1 {
            self.world.message = "already only one window".into();
            return;
        }
        let pane = self.view().clone();
        self.cancel_cmdline();
        self.remove_active_pane();
        super::tabs::open(self, pane);
    }

    /// `:qa` / `:qall` — quit the editor, closing every buffer through the
    /// real close path (leases, sessions, remote permits all settle). vim:
    /// refuses while any buffer is dirty; `:qa!` discards.
    pub(crate) fn quit_all(&mut self, force: bool) {
        if !force && self.files.filesystem.unconfirmed() > 0 {
            self.world.message =
                "some file changes are still unconfirmed; wait for the check, or :qa! to force"
                    .into();
            return;
        }
        if !force {
            if let Some(warning) = Notice::unsaved_session(self) {
                self.say(warning);
                return;
            }
        }
        let session_policy = self.world.session_policy;
        self.request_session_save();
        self.world.session_policy = crate::session::SessionPolicy::Disabled;
        while !self.world.docs.is_empty() {
            if !self.close_buffer(force) {
                self.world.session_policy = session_policy;
                return;
            }
        }
        self.world.session_policy = session_policy;
    }

    /// Table shim (0008 stage 2): `Space w 1-9` focuses a pane by number.
    pub(crate) fn pane_move_pub(&mut self, key: char) {
        self.pane_move(key);
    }

    /// `ctrl-w {key}`: vim's window commands on the window tree. Directions
    /// stop at the edge, as in vim; panes are always equal, so `=` has
    /// nothing to do and says nothing.
    pub(crate) fn window_command(&mut self, key: char) {
        let panes = self.world.windows.panes.len();
        match key {
            'h' | 'j' | 'k' | 'l' | 'w' => self.pane_move(key),
            'W' if panes > 1 => {
                self.focus_pane((self.world.windows.active_pane + panes - 1) % panes)
            }
            'p' if panes > 1 => {
                let previous = (0..panes)
                    .filter(|index| *index != self.world.windows.active_pane)
                    .max_by_key(|index| self.world.windows.panes[*index].focused);
                if let Some(previous) = previous {
                    self.focus_pane(previous);
                }
            }
            'W' | 'p' => self.world.message = "no other pane".into(),
            's' => self.split(false, None),
            'v' => self.split(true, None),
            'n' => {
                let scratch = super::document::Document::scratch(strop_core::Buffer::from_text(""));
                match self.insert_document(scratch) {
                    Ok(document) => self.split_document(false, document),
                    Err(error) => self.world.message = error.to_string(),
                }
            }
            // vim: `c` never closes the last window (E444), but a tab
            // page's only one closes the tab page; `q` is `:q`
            'c' if self.closes_last_window() => {
                self.world.message = "cannot close the last window".into()
            }
            'c' | 'q' => self.close_pane_or_buffer(false),
            'o' if panes == 1 => self.world.message = "already only one window".into(),
            'o' => self.keep_only_active_pane(),
            'T' => self.pane_to_tab(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
