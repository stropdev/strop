//! Only trail entries survive a file close. Keep the resolved namespace and
//! coordinates, never a lease, a buffer or text from discarded edits.
use super::{trail::Step, Editor, JumpList, JumpRecord};
use crate::editor::{
    io::{OpenDestination, OpenIntent},
    DocumentSource,
};
use crate::files::FileTarget;
use strop_core::{id::DocumentId, Buffer, ReadonlyReason};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ClosedJump {
    document: DocumentId,
    offset: usize,
    pub(in crate::editor) target: FileTarget,
    pub(in crate::editor) line: usize,
    column: usize,
    readonly: Option<ReadonlyReason>,
}

impl ClosedJump {
    fn position(&self, buf: &Buffer) -> usize {
        let line = self.line.min(buf.last_content_line());
        buf.clamp_boundary(
            buf.line_start(line)
                .saturating_add(self.column)
                .min(buf.line_end(line)),
        )
    }

    fn rebind(&self, record: &mut JumpRecord, id: DocumentId, buf: &Buffer) {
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
    pub(in crate::editor) fn closed_jump(
        &self,
        document: DocumentId,
        offset: usize,
    ) -> Option<&ClosedJump> {
        self.closed
            .iter()
            .find(|entry| (entry.document, entry.offset) == (document, offset))
    }

    pub(super) fn prune_closed(&mut self) {
        self.closed.retain(|entry| {
            self.entries
                .iter()
                .any(|record| (record.document, record.offset) == (entry.document, entry.offset))
        });
    }
}

pub(super) fn retain(editor: &mut Editor, closed: DocumentId) {
    let Some(doc) = editor.docs.get(closed) else {
        return;
    };
    if !matches!(doc.source, DocumentSource::File | DocumentSource::Remote(_)) {
        return;
    }
    let Some(target) = doc
        .file_target(&editor.cwd)
        .filter(|t| t.resource_location().is_some())
    else {
        return;
    };
    let buf = doc.buf();
    for pane in editor.panes.iter_mut().chain(editor.tabs.panes_mut()) {
        let jumps = &mut pane.jumps;
        for record in jumps.entries.iter().filter(|r| r.document == closed) {
            if jumps.closed_jump(closed, record.offset).is_some() {
                continue;
            }
            jumps.closed.push(ClosedJump {
                document: closed,
                offset: record.offset,
                target: target.clone(),
                line: buf.line_of(record.offset),
                column: buf.col_of(record.offset),
                readonly: buf.readonly_reason,
            });
        }
        debug_assert!(jumps.closed.len() <= jumps.entries.len());
    }
}

/// An ordinary `:e` of this file must also put its jumps back under
/// edit remapping, even in a parked tab.
pub(super) fn rebind(editor: &mut Editor, id: DocumentId) {
    let Some(doc) = editor.docs.get(id) else {
        return;
    };
    if !matches!(doc.source, DocumentSource::File | DocumentSource::Remote(_)) {
        return;
    }
    for pane in editor.panes.iter_mut().chain(editor.tabs.panes_mut()) {
        let JumpList {
            entries, closed, ..
        } = &mut pane.jumps;
        closed.retain(|entry| {
            if !doc.matches_target(&entry.target) {
                return true;
            }
            for record in entries
                .iter_mut()
                .filter(|r| (r.document, r.offset) == (entry.document, entry.offset))
            {
                entry.rebind(record, id, doc.buf());
            }
            false
        });
    }
}

pub(super) fn reopen(
    editor: &mut Editor,
    document: DocumentId,
    offset: usize,
    step: Option<Step>,
    destination: OpenDestination,
) {
    let Some(entry) = editor.view().jumps.closed_jump(document, offset) else {
        return;
    };
    let request = JumpRequest {
        document,
        offset,
        origin: editor.head(),
        step,
    };
    editor.request_target_in(entry.target.clone(), OpenIntent::Jump(request), destination);
}

pub(super) fn accept(
    editor: &mut Editor,
    document: DocumentId,
    offset: usize,
    destination: OpenDestination,
) {
    if editor.docs.get(document).is_some() {
        editor.begin_jump_in(destination);
        editor.jump_land(document, offset);
    } else {
        reopen(editor, document, offset, None, destination);
    }
}

/// A closed target's identity lives in the originating pane. The open ticket
/// already carries the path, origin document, revision and focus epoch.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JumpRequest {
    document: DocumentId,
    offset: usize,
    origin: usize,
    step: Option<Step>,
}

impl JumpRequest {
    pub(in crate::editor) fn fresh(&self, editor: &Editor, target: &FileTarget) -> bool {
        editor.head() == self.origin
            && editor.docs.get(self.document).is_none()
            && target
                .resource_location()
                .is_some_and(|location| !editor.filesystem.blocks(&location))
            && editor
                .view()
                .jumps
                .closed_jump(self.document, self.offset)
                .is_some_and(|entry| &entry.target == target)
            && self
                .step
                .is_none_or(|step| step.matches(editor, self.document, self.offset))
    }

    pub(in crate::editor) fn finish(
        self,
        editor: &mut Editor,
        id: DocumentId,
        destination: OpenDestination,
    ) {
        let Some(entry) = editor.view().jumps.closed_jump(self.document, self.offset) else {
            return;
        };
        let at = entry.position(editor.doc(id).buf());
        let readonly = entry.readonly;
        editor.rebind_file_jumps(id);
        if let Some(step) = self.step {
            step.land(editor);
        } else {
            editor.accept_jump(id, at, destination);
        }
        if let Some(reason) = readonly {
            editor.set_readonly(reason);
        }
        editor.lsp_attach_document(id);
        editor.recovery_offer_for(id);
    }
}
