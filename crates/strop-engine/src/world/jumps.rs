//! Per-window jumplist data model (`#501`, RFC D3 `World`).

use crate::files::FileTarget;
use strop_core::id::{DisplayColumn, DocumentId};
use strop_core::{Buffer, ReadonlyReason};

pub const JUMP_LIST_CAP: usize = 100;

/// One indexed history per window. `None` is below the newest entry.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JumpList {
    pub entries: Vec<JumpRecord>,
    pub position: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) closed: Vec<ClosedJump>,
}

/// One jumplist entry (0051 §7): the whole navigation/view record.
///
/// `view_top` is stored as the BYTE OFFSET of the first visible
/// line's start, not a line number: the edit journal remaps byte
/// offsets pointwise (`transact.rs`), so a recorded view survives edits
/// above it exactly the way the caret does. `jump_to` converts back
/// to a line and clamps against the live geometry.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JumpRecord {
    pub document: DocumentId,
    /// Primary caret (selection head), byte offset.
    pub offset: usize,
    /// First visible line, as the byte offset of its start.
    pub view_top: usize,
    /// Horizontal display-cell origin.
    pub hscroll: DisplayColumn,
    /// Selection anchor; equals `offset` for a bare caret.
    pub anchor: usize,
    pub extras: Vec<strop_core::selection::Selection>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ClosedJump {
    pub(crate) document: DocumentId,
    pub(crate) offset: usize,
    pub(crate) target: FileTarget,
    pub(crate) line: usize,
    pub(crate) column: usize,
    pub(crate) readonly: Option<ReadonlyReason>,
}

impl ClosedJump {
    pub(crate) fn position(&self, buf: &Buffer) -> usize {
        let line = self.line.min(buf.last_content_line());
        buf.clamp_boundary(
            buf.line_start(line)
                .saturating_add(self.column)
                .min(buf.line_end(line)),
        )
    }

    pub(crate) fn rebind(&self, record: &mut JumpRecord, id: DocumentId, buf: &Buffer) {
        let clamp = |pos: usize| buf.clamp_boundary(pos.min(buf.len_bytes()));
        record.document = id;
        record.offset = self.position(buf);
        record.anchor = if record.anchor == self.offset {
            record.offset
        } else {
            clamp(record.anchor)
        };
        record.view_top = clamp(record.view_top);
        for selection in &mut record.extras {
            selection.anchor = clamp(selection.anchor);
            selection.head = clamp(selection.head);
        }
    }
}

impl JumpList {
    pub(crate) fn closed_jump(&self, document: DocumentId, offset: usize) -> Option<&ClosedJump> {
        self.closed
            .iter()
            .find(|entry| (entry.document, entry.offset) == (document, offset))
    }

    pub(crate) fn prune_closed(&mut self) {
        self.closed.retain(|entry| {
            self.entries
                .iter()
                .any(|record| (record.document, record.offset) == (entry.document, entry.offset))
        });
    }
}

/// One traversal step along a pane's jumplist trail (`Ctrl-O` / `Ctrl-I`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct JumpStep {
    pub(crate) depth: usize,
    pub(crate) newer: usize,
    pub(crate) older: usize,
    pub(crate) forward: bool,
    pub(crate) count: usize,
    pub(crate) past_newest: bool,
}

/// A closed target's identity lives in the originating pane. The open ticket
/// already carries the path, origin document, revision and focus epoch.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JumpRequest {
    pub(crate) document: DocumentId,
    pub(crate) offset: usize,
    pub(crate) origin: usize,
    pub(crate) step: Option<JumpStep>,
}
