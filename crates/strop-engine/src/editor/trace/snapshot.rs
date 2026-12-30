//! State snapshots retain native paths and complete prompt ownership.
use crate::editor::Editor;
use serde_json::json;
use strop_core::id::DocumentId;
use strop_core::trace::{record, EventKind};

pub(super) fn document_id(id: DocumentId) -> serde_json::Value {
    json!(id)
}

fn pending_state(editor: &Editor) -> serde_json::Value {
    let Some(prompt) = editor.cmdline.line() else {
        return serde_json::Value::Null;
    };
    let origin = prompt.origin();
    let context = match prompt.context() {
        crate::world::cmdline::Context::Ex(_) => json!({"kind":"ex"}),
        crate::world::cmdline::Context::Pipe { range, visual, .. } => {
            json!({"kind":"pipe","range":range,"visual":visual})
        }
        crate::world::cmdline::Context::Search { backward, .. } => {
            json!({"kind":"search","backward":backward})
        }
    };
    json!({"text":editor.scheduler.trace_sink.capture_content().then(||prompt.text()),"cursor_byte":prompt.cursor(),
        "context":context,"pane_index":origin.pane_index,
        "origin":origin.pane,"revision":origin.revision})
}

impl Editor {
    pub fn trace_state(&mut self) {
        if !self.scheduler.trace_sink.enabled() {
            return;
        }
        let capture_content = self.scheduler.trace_sink.capture_content();
        self.files
            .io
            .trace_documents
            .retain(|id, _| self.world.docs.get(*id).is_some());
        for (id, document) in self.world.docs.iter() {
            if self
                .files
                .io
                .trace_documents
                .insert(id, document.buf().trace_id())
                != Some(document.buf().trace_id())
            {
                #[tauten::persisted]
                #[derive(serde::Serialize)]
                struct DocumentRecord<'a> {
                    document: DocumentId,
                    buffer: strop_core::diagnostics::BufferTraceId,
                    #[serde(with = "strop_core::path_serde::option")]
                    path: &'a Option<std::path::PathBuf>,
                    name: &'a Option<String>,
                    revision: strop_core::id::BufferRevision,
                    bytes: usize,
                    readonly: bool,
                    text: Option<String>,
                    #[serde(skip_serializing_if = "std::ops::Not::not")]
                    text_truncated: bool,
                }
                let excerpt = capture_content
                    .then(|| document.buf().text_excerpt())
                    .map_or((None, false), |(text, truncated)| (Some(text), truncated));
                record(
                    &*self.scheduler.trace_sink,
                    EventKind::Document,
                    &DocumentRecord {
                        document: id,
                        buffer: document.buf().trace_id(),
                        path: &document.buf().path,
                        name: &document.buf().name,
                        revision: document.buf().revision(),
                        bytes: document.buf().len_bytes(),
                        readonly: document.buf().readonly,
                        text: excerpt.0,
                        text_truncated: excerpt.1,
                    },
                );
            }
        }
        let documents: Vec<_> = self.world.docs.iter().map(|(id, document)| json!({
            "document":id,"buffer":document.buf().trace_id(),"revision":document.buf().revision(),
            "bytes":document.buf().len_bytes(),"dirty":document.buf().is_dirty(),"history_nodes":document.buf().history().depth(),
        })).collect();
        let cursor = self.world.windows.panes.get(self.world.windows.active_pane).and_then(|pane| {
            let document = self.world.docs.get(pane.doc)?;
            let selection = pane.sels.primary();
            Some(json!({"document":pane.doc,"head_byte":selection.head,"anchor_byte":selection.anchor,
                "line":document.buf().line_of(selection.head),"byte_column":document.buf().col_of(selection.head)}))
        });
        record(
            &*self.scheduler.trace_sink,
            EventKind::State,
            &json!({
                "mode":self.world.mode.chip(),"pending":pending_state(self),"walker":self.editing.walker.display(),
                "last_search":self.editing.repeat.last_search.as_ref().map(|search|json!({
                    "pattern":capture_content.then(||search.query.source()),"backward":search.backward,
                    "whole_word":search.query.whole_word(),
                    "project":search.query.is_project()})),
                "cursor":cursor,"documents":documents,"panes":self.world.windows.panes,"layout":self.world.windows.tabs.layout,"active_pane":self.world.windows.active_pane,"tabs":self.world.windows.tabs,
                "view_rows":self.world.view_rows,"message":Some(self.world.message.as_str()),"should_quit":self.world.should_quit,
                "picker":self.picker.active.as_ref().map(|glue|json!({"id":glue.id.0.get(),
                    "request":glue.active.as_ref().map(|ticket|ticket.request.get()),"query":Some(glue.picker.inputs.search.text()),
                    "items":glue.picker.items.len(),"streaming":glue.picker.streaming})),
                "config":self.world.config,
                "completion":self.completion_snapshot(capture_content),
            }),
        );
    }
}
