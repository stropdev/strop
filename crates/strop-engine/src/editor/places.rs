//! The places a command goes back to: marks (`m`, `'`), the last visual range
//! (`gv`), the last insert position (`gi`), the `g;` and `g,` walk over the
//! change list, the `Space u` undo browser and the occurrence sessions. One
//! owner, so what holds a position of a document is found in one place
//! (#501, `docs/specs/state.md` `E-edit`).

use super::{selecting, undo, visual, Document, JumpRecord, Pane};
use std::collections::HashMap;
use strop_core::{
    id::{DisplayColumn, DocumentId},
    selection::Selection,
    Buffer,
};

#[cfg(test)]
mod tests;

/// The previous place offered on the welcome screen (`Enter` opens it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LastHere {
    pub(crate) path: std::path::PathBuf,
    pub(crate) line: usize,
    pub(crate) more_buffers: usize,
}

#[derive(Default)]
pub(crate) struct Places {
    /// `Space u` browser state (editor/undo.rs); None when closed.
    pub(crate) undo_browser: Option<undo::UndoBrowser>,
    /// Live occurrence selection (0049 §7): needle + add-order ranges.
    /// Occurrence sessions and the selections an undo step began from.
    pub(crate) selecting: selecting::Selecting,
    /// Marks: char → (document, byte offset). `m{a}` sets, `'{a}` jumps.
    pub(crate) marks: HashMap<char, (DocumentId, usize)>,
    /// Last visual range for `gv` (recorded per visual-mode key).
    pub(crate) last_visual: Option<visual::LastVisual>,
    /// Selection snapshots pushed by Visual `an` / `Alt-o` so `in` / `Alt-i`
    /// can unwind cleanly across single or multiple selections (#351).
    pub(crate) syntax_expand_stack: Vec<Vec<Selection>>,
    /// Where the last insert session was for `gi`.
    pub(crate) last_insert_pos: Option<(DocumentId, crate::world::LinePos)>,
    /// g;/g, walk: (index, history depth it was taken at) — a new
    /// commit invalidates the walk.
    pub(crate) change_idx: Option<(usize, usize)>,
    /// Optional previous place offered on the first-launch welcome screen (#451).
    pub(crate) last_here: Option<LastHere>,
}

pub(super) const SEEN_CAP: usize = 64;

impl JumpRecord {
    pub(super) fn valid_for(&self, buf: &Buffer) -> bool {
        let valid = |offset: usize| offset <= buf.len_bytes() && buf.is_boundary(offset);
        valid(self.offset)
            && valid(self.anchor)
            && valid(self.view_top)
            && self.extras.iter().all(|s| valid(s.anchor) && valid(s.head))
    }
}

impl Pane {
    pub(super) fn remember(&mut self, record: JumpRecord) {
        self.forget(record.document);
        if self.seen.len() == SEEN_CAP {
            self.seen.remove(0);
        }
        self.seen.push(record);
        debug_assert!(self.seen.len() <= SEEN_CAP);
    }

    pub(super) fn forget(&mut self, id: DocumentId) {
        self.seen.retain(|record| record.document != id);
    }

    pub(super) fn restore_record(&mut self, buf: &Buffer, record: &JumpRecord) {
        debug_assert_eq!(self.doc, record.document);
        let clamp = |offset: usize| buf.clamp_boundary(offset.min(buf.len_bytes()));
        self.sels.replace(
            Selection {
                anchor: clamp(record.anchor),
                head: clamp(record.offset),
            },
            record.extras.iter().map(|s| Selection {
                anchor: clamp(s.anchor),
                head: clamp(s.head),
            }),
        );
        self.view_top = buf.line_of(clamp(record.view_top));
        self.hscroll = record.hscroll;
        self.desired_column = None;
    }

    /// A new explicit destination has no saved selection to inherit.
    pub(crate) fn bind(&mut self, id: DocumentId, target: Option<&Document>) {
        self.doc = id;
        self.desired_column = None;
        // The live view replaces this entry when it leaves again.
        let own = self
            .seen
            .iter()
            .position(|r| r.document == id)
            .map(|i| self.seen.remove(i));
        if let Some(doc) = target {
            if let Some(record) = own.as_ref().or(doc.last_view.as_ref()) {
                self.restore_record(doc.buf(), record);
                return;
            }
        }
        self.sels = Default::default();
        self.view_top = 0;
        self.hscroll = DisplayColumn::new(0);
    }
}
