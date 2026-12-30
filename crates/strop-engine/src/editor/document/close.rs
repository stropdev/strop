//! Closing documents: `:q`'s guards and landing ([`Editor::close_buffer`]),
//! the teardown both it and a collection's released loans share
//! ([`Editor::release_document`], 0101 §6.2), and vim's [No Name] rule.

use strop_core::id::DocumentId;

use super::super::Editor;
use crate::world::jumps::JumpRecord;
use crate::world::panes::CloseIntent;
use crate::world::status::Notice;

/// What a teardown hands back to the close that asked for it.
pub(crate) struct Released {
    /// Where a closing surface returns the cursor (0051 §7 R07).
    pub return_to: Option<JumpRecord>,
    /// A change review whose document this was.
    pub review: Option<crate::editor::changes::review::ChangeProposal>,
}

impl Editor {
    /// vim's [No Name] rule: the untouched initial scratch buffer is
    /// replaced by the first real thing you open. `replacement` is the
    /// document taking over (0023 §1): panes on the scratch rebind to
    /// it FIRST — the drop used to strand them (the :vs crash probe).
    pub(crate) fn drop_stale_scratch(&mut self, replacement: DocumentId) {
        // find the pristine scratch (pathless, untouched) wherever it is
        // — the replacement exists by now, so len() is no longer the
        // signal (0023: it must fire AFTER the insert so panes can rebind)
        let scratch = self.world.docs.iter().find_map(|(id, d)| {
            let b = d.buf();
            (b.path.is_none()
                && !b.is_dirty()
                && b.len_bytes() == 0
                && b.name.is_none()
                && id != replacement)
                .then_some(id)
        });
        let Some(scratch) = scratch else {
            return;
        };
        if self
            .cmdline
            .line()
            .is_some_and(|prompt| prompt.origin().pane.doc == scratch)
        {
            self.cancel_cmdline();
        }
        for pane in self
            .world
            .windows
            .panes
            .iter_mut()
            .chain(self.world.windows.tabs.panes_mut())
        {
            pane.forget(scratch);
            if pane.doc == scratch {
                pane.doc = replacement;
            }
        }
        self.lsp_close_document(scratch);
        self.world.docs.remove(scratch);
        self.world.mru.retain(|&x| x != scratch);
        if self.view().doc == scratch {
            self.view_mut().doc = replacement;
        }
    }

    /// The teardown of one document, and nothing else: no guard, no
    /// landing, no cursor moves (0101 §6.2). Every service that keeps
    /// something per document lets go of it here, so `:q` and a released
    /// collection loan close a document the same way. The caller has
    /// already moved every pane off it — except `close_buffer`, which
    /// rebinds the panes from the returned record.
    pub(crate) fn release_document(&mut self, closed: DocumentId) -> Released {
        for pane in self
            .world
            .windows
            .panes
            .iter_mut()
            .chain(self.world.windows.tabs.panes_mut())
        {
            pane.forget(closed);
        }
        self.retain_file_jumps(closed);
        debug_assert!(
            !self
                .collect
                .collections
                .values()
                .any(|collection| collection
                    .excerpts
                    .iter()
                    .any(|excerpt| excerpt.source == closed)),
            "a released file held no excerpt"
        );
        self.drop_remote_write(closed);
        self.analysis
            .forget(super::super::analysis::AnalysisTarget::Document(closed));
        self.cancel_directory_filter(closed);
        self.lsp_close_document(closed);
        self.shell_document_closed(closed);
        self.revoke_git_requests_for(closed);
        self.git.blame_gutters.remove(&closed);
        self.collect.collections.remove(&closed);
        super::super::excerpt::forget_excerpt_set(self, closed, "excerpt buffer closed");
        let review = self.collect.review.forget(closed);
        self.filesystem_forget_view(closed);
        let return_to = self
            .world
            .docs
            .remove(closed)
            .and_then(|document| document.return_point().cloned());
        self.world.mru.retain(|&x| x != closed);
        self.world.generation += 1; // document set changed: old jobs are stale (0011 §2)
        Released { return_to, review }
    }

    /// Close the current document; quits when the last one closes.
    /// Returns false when unsaved changes block the close. Generational
    /// ids mean no reindexing anywhere (0014 wave 2).
    pub(crate) fn close_buffer(&mut self, force: bool) -> bool {
        self.close_buffer_with_intent(force, CloseIntent::Release)
    }

    pub(in crate::editor) fn close_buffer_with_intent(
        &mut self,
        force: bool,
        intent: CloseIntent,
    ) -> bool {
        self.remember_directory_view();
        if !force && self.world.docs.len() == 1 && self.files.filesystem.unconfirmed() > 0 {
            self.world.message =
                "some file changes are still unconfirmed; wait for the check, or :q! to force"
                    .into();
            return false;
        }
        // A collection's dirty bit is presentation state (0049 §5): the
        // sources hold the real unsaved edits — the view always closes.
        let view_only = self.collect.collections.contains_key(&self.current());
        if self.buf().is_dirty() && !force && !view_only {
            self.say(Notice::unsaved_buffer(self, intent));
            return false;
        }
        self.cancel_cmdline();
        self.cancel_open(strop_core::worker::CancelReason::OwnerClosed);
        if self.world.docs.len() == 1 {
            self.request_session_save();
        }
        let closed = self.current();
        self.remove_collection_source(closed);
        let released = self.release_document(closed);
        let next = self
            .world
            .docs
            .iter()
            .next()
            .map(|(first, _)| self.world.mru.first().copied().unwrap_or(first));
        if let Some(next) = next {
            for pane in self
                .world
                .windows
                .panes
                .iter_mut()
                .chain(self.world.windows.tabs.panes_mut())
            {
                if pane.doc == closed {
                    pane.bind(next, self.world.docs.get(next));
                }
            }
            self.switch_to(next);
            self.clamp_cursor();
            // a closing surface hands the cursor and view back to the
            // document it opened from — by id, no index math (0011 §1)
            if let Some(ret) = released
                .return_to
                .filter(|ret| self.world.docs.get(ret.document).is_some())
            {
                self.jump_to(ret);
            } else if self.doc(next).directory_metadata_ref().is_some() {
                self.restore_directory_view(next);
            }
        } else {
            self.collect.build = None;
            self.world.windows.panes.clear();
            self.world.windows.active_pane = 0;
            self.world.windows.tabs = Default::default();
            self.world.should_quit = true;
        }
        self.lsp_retire_workspace_servers();
        if let Some(review) = released.review.filter(|_| !self.world.should_quit) {
            self.review_closed(review);
        }
        if view_only && !self.world.should_quit {
            // The landing above put a file on screen; it is kept. The
            // rest of what this collection loaded goes (0101 §6.1).
            crate::editor::collections::loans::release_unheld(self);
        }
        debug_assert!(crate::editor::tabs::well_formed(self));
        true
    }

    /// Both `:bd` and an open-list close address a document, not a pane.
    pub(crate) fn delete_buffer_by_id(&mut self, target: DocumentId, force: bool) {
        if target == self.current() {
            self.delete_buffer(force);
            return;
        }
        let mut pane = self.view().clone();
        self.switch_to(target);
        self.delete_buffer(force);
        if self.world.should_quit || self.world.docs.get(pane.doc).is_none() {
            return;
        }
        let refused = self.world.docs.get(target).is_some();
        let message = std::mem::take(&mut self.world.message);
        self.switch_to(pane.doc);
        let active = self.world.windows.active_pane;
        if !refused {
            pane.forget(target);
            // Teardown attached closed-file coordinates to the live history.
            pane.jumps = std::mem::take(&mut self.view_mut().jumps);
        }
        if let Some(slot) = self.world.windows.panes.get_mut(active) {
            *slot = pane;
        }
        if refused {
            // Say why, and leave the user looking at their own buffer.
            self.world.message = message;
        }
    }
}
