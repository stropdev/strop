//! Mutation diagnostics at the mechanics boundary, including open undo groups.
use crate::trace::EventKind;
use crate::Buffer;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_BUFFER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct BufferTraceId(u64);
impl BufferTraceId {
    pub(crate) fn next() -> Self {
        Self(NEXT_BUFFER.fetch_add(1, Ordering::Relaxed))
    }
}

#[tauten::persisted]
#[derive(Serialize)]
struct Mutation {
    buffer: BufferTraceId,
    source: crate::ChangeOrigin,
    revision: u64,
    start_byte: usize,
    removed_bytes: usize,
    inserted_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    inserted_text: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    text_truncated: bool,
}

impl Buffer {
    pub fn trace_id(&self) -> BufferTraceId {
        self.trace_identity
    }

    /// Report this buffer's mutations to `sink` (the engine sets it when the document is
    /// admitted); a buffer without one records nothing.
    pub fn set_trace_sink(&mut self, sink: std::sync::Arc<dyn crate::trace::EventSink>) {
        self.trace_sink = Some(sink);
    }

    /// The sink, when a capture is running.
    fn tracing(&self) -> Option<&dyn crate::trace::EventSink> {
        self.trace_sink.as_deref().filter(|sink| sink.enabled())
    }

    fn trace_record<T: Serialize>(
        &self,
        sink: &dyn crate::trace::EventSink,
        kind: EventKind,
        fields: &T,
    ) {
        if let Ok(value) = serde_json::to_value(fields) {
            sink.record(kind, value);
        }
    }

    pub(crate) fn trace_edit(
        &self,
        source: crate::ChangeOrigin,
        start_byte: usize,
        removed_bytes: usize,
        inserted: &str,
    ) {
        let Some(sink) = self.tracing() else {
            return;
        };
        // True size always recorded; the text itself rides as a bounded
        // excerpt so no edit can outgrow the per-record cap.
        let (text, text_truncated) = crate::trace::excerpt(inserted);
        self.trace_record(
            sink,
            EventKind::Mutation,
            &Mutation {
                buffer: self.trace_id(),
                source,
                revision: self.revision().get(),
                start_byte,
                removed_bytes,
                inserted_bytes: inserted.len(),
                inserted_text: sink.capture_content().then(|| text.to_owned()),
                text_truncated: text_truncated && sink.capture_content(),
            },
        );
    }

    pub(crate) fn trace_snapshot(&self, removed_bytes: usize) {
        let Some(sink) = self.tracing() else {
            return;
        };
        let (text, text_truncated) = sink
            .capture_content()
            .then(|| self.text_excerpt())
            .map_or((None, false), |(text, truncated)| (Some(text), truncated));
        self.trace_record(
            sink,
            EventKind::Mutation,
            &Mutation {
                buffer: self.trace_id(),
                source: crate::ChangeOrigin::System,
                revision: self.revision().get(),
                start_byte: 0,
                removed_bytes,
                inserted_bytes: self.len_bytes(),
                inserted_text: text,
                text_truncated,
            },
        );
    }

    pub(crate) fn trace_history(&self, edits: &[crate::history::Edit]) {
        let Some(sink) = self.tracing() else {
            return;
        };
        #[derive(Serialize)]
        struct HistoryEdit<'a> {
            start_byte: usize,
            bytes: usize,
            kind: crate::history::EditKind,
            #[serde(skip_serializing_if = "Option::is_none")]
            text: Option<&'a str>,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            text_truncated: bool,
        }
        #[tauten::persisted]
        #[derive(Serialize)]
        struct AppliedHistory<'a> {
            buffer: BufferTraceId,
            revision: u64,
            edits: Vec<HistoryEdit<'a>>,
        }
        self.trace_record(
            sink,
            EventKind::History,
            &AppliedHistory {
                buffer: self.trace_id(),
                revision: self.revision().get(),
                edits: edits
                    .iter()
                    .map(|edit| {
                        let (text, text_truncated) = crate::trace::excerpt(&edit.text);
                        HistoryEdit {
                            start_byte: edit.at,
                            bytes: edit.text.len(),
                            kind: edit.kind,
                            text: sink.capture_content().then_some(text),
                            text_truncated: text_truncated && sink.capture_content(),
                        }
                    })
                    .collect(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::{EventSink, MAX_EXCERPT_BYTES};
    use parking_lot::Mutex;
    use serde_json::{json, Value};
    use std::sync::Arc;

    /// A sink that keeps what it is given.
    struct Capture {
        enabled: bool,
        content: bool,
        seen: Mutex<Vec<(EventKind, Value)>>,
    }

    impl Capture {
        fn new(enabled: bool, content: bool) -> Arc<Self> {
            Arc::new(Self {
                enabled,
                content,
                seen: Mutex::new(Vec::new()),
            })
        }

        fn events(&self) -> Vec<(EventKind, Value)> {
            self.seen.lock().clone()
        }
    }

    impl EventSink for Capture {
        fn enabled(&self) -> bool {
            self.enabled
        }
        fn capture_content(&self) -> bool {
            self.content
        }
        fn record(&self, kind: EventKind, fields: Value) {
            self.seen.lock().push((kind, fields));
        }
    }

    fn traced(text: &str, sink: &Arc<Capture>) -> Buffer {
        let mut buffer = Buffer::from_text(text);
        buffer.set_trace_sink(sink.clone());
        buffer
    }

    fn big() -> String {
        "x".repeat(MAX_EXCERPT_BYTES + 10)
    }

    #[test]
    fn an_edit_reports_its_geometry_and_its_text_when_content_is_captured() {
        let sink = Capture::new(true, true);
        let mut buffer = traced("hello", &sink);
        buffer.edit().insert(5usize, " world").unwrap();
        let events = sink.events();
        assert_eq!(events.len(), 1, "{events:?}");
        let (kind, fields) = &events[0];
        assert_eq!(*kind, EventKind::Mutation);
        assert_eq!(fields["buffer"], json!(buffer.trace_id()));
        assert_eq!(fields["start_byte"], 5);
        assert_eq!(fields["removed_bytes"], 0);
        assert_eq!(fields["inserted_bytes"], 6);
        assert_eq!(fields["inserted_text"], " world");
        assert_eq!(fields["revision"], buffer.revision().get());
        assert!(fields.get("text_truncated").is_none(), "{fields}");
    }

    #[test]
    fn an_edit_without_content_capture_carries_no_text() {
        let sink = Capture::new(true, false);
        let mut buffer = traced("hello", &sink);
        buffer.edit().insert(5usize, " world").unwrap();
        let events = sink.events();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].1["inserted_bytes"], 6);
        assert!(events[0].1.get("inserted_text").is_none());
    }

    #[test]
    fn a_long_edit_is_cut_only_when_its_text_is_captured() {
        let on = Capture::new(true, true);
        traced("", &on).edit().insert(0usize, &big()).unwrap();
        let fields = &on.events()[0].1;
        assert_eq!(fields["inserted_bytes"], MAX_EXCERPT_BYTES + 10);
        assert_eq!(
            fields["inserted_text"].as_str().unwrap().len(),
            MAX_EXCERPT_BYTES
        );
        assert_eq!(fields["text_truncated"], true);
        // the size is true, the text is not kept: nothing is cut that was not captured
        let off = Capture::new(true, false);
        traced("", &off).edit().insert(0usize, &big()).unwrap();
        let fields = &off.events()[0].1;
        assert_eq!(fields["inserted_bytes"], MAX_EXCERPT_BYTES + 10);
        assert!(fields.get("inserted_text").is_none());
        assert!(fields.get("text_truncated").is_none(), "{fields}");
    }

    #[test]
    fn a_buffer_with_no_sink_or_a_disabled_one_records_nothing() {
        let mut bare = Buffer::from_text("a");
        bare.edit().insert(1usize, "b").unwrap();
        bare.replace_all("c").unwrap();
        bare.replace_rope(ropey::Rope::from_str("d")).unwrap();
        bare.undo().unwrap();
        let idle = Capture::new(false, true);
        let mut buffer = traced("a", &idle);
        buffer.edit().insert(1usize, "b").unwrap();
        buffer.replace_all("c").unwrap();
        buffer.replace_rope(ropey::Rope::from_str("d")).unwrap();
        buffer.undo().unwrap();
        assert!(idle.events().is_empty(), "{:?}", idle.events());
    }

    #[test]
    fn a_whole_text_replacement_reports_a_system_snapshot() {
        let sink = Capture::new(true, true);
        let mut buffer = traced("old text", &sink);
        buffer.replace_rope(ropey::Rope::from_str("new")).unwrap();
        let events = sink.events();
        assert_eq!(events.len(), 1, "{events:?}");
        let (kind, fields) = &events[0];
        assert_eq!(*kind, EventKind::Mutation);
        assert_eq!(fields["buffer"], json!(buffer.trace_id()));
        assert_eq!(fields["source"], json!(crate::ChangeOrigin::System));
        assert_eq!(fields["start_byte"], 0);
        assert_eq!(fields["removed_bytes"], 8);
        assert_eq!(fields["inserted_bytes"], 3);
        assert_eq!(fields["inserted_text"], "new");
        assert!(fields.get("text_truncated").is_none(), "{fields}");
        let plain = Capture::new(true, false);
        traced("old text", &plain)
            .replace_rope(ropey::Rope::from_str("new"))
            .unwrap();
        assert!(plain.events()[0].1.get("inserted_text").is_none());
    }

    #[test]
    fn a_history_step_reports_the_edits_it_applied() {
        let sink = Capture::new(true, true);
        let mut buffer = traced("hello", &sink);
        buffer.edit().insert(5usize, "!").unwrap();
        buffer.undo().unwrap();
        let events = sink.events();
        let history: Vec<_> = events
            .iter()
            .filter(|(kind, _)| *kind == EventKind::History)
            .collect();
        assert_eq!(history.len(), 1, "{events:?}");
        let fields = &history[0].1;
        assert_eq!(fields["buffer"], json!(buffer.trace_id()));
        assert_eq!(fields["revision"], buffer.revision().get());
        let edit = &fields["edits"][0];
        assert_eq!(edit["start_byte"], 5);
        assert_eq!(edit["bytes"], 1);
        assert_eq!(edit["text"], "!");
        assert!(edit.get("text_truncated").is_none(), "{edit}");
        let plain = Capture::new(true, false);
        let mut buffer = traced("hello", &plain);
        buffer.edit().insert(5usize, "!").unwrap();
        buffer.undo().unwrap();
        let seen = plain.events();
        let edit = &seen.last().unwrap().1["edits"][0];
        assert_eq!(edit["bytes"], 1);
        assert!(edit.get("text").is_none());
    }

    #[test]
    fn a_long_history_edit_is_cut_only_when_its_text_is_captured() {
        let on = Capture::new(true, true);
        let mut buffer = traced("", &on);
        buffer.edit().insert(0usize, &big()).unwrap();
        buffer.undo().unwrap();
        let seen = on.events();
        let edit = &seen.last().unwrap().1["edits"][0];
        assert_eq!(edit["bytes"], MAX_EXCERPT_BYTES + 10);
        assert_eq!(edit["text"].as_str().unwrap().len(), MAX_EXCERPT_BYTES);
        assert_eq!(edit["text_truncated"], true);
        let off = Capture::new(true, false);
        let mut buffer = traced("", &off);
        buffer.edit().insert(0usize, &big()).unwrap();
        buffer.undo().unwrap();
        let seen = off.events();
        let edit = &seen.last().unwrap().1["edits"][0];
        assert_eq!(edit["bytes"], MAX_EXCERPT_BYTES + 10);
        assert!(edit.get("text").is_none());
        assert!(edit.get("text_truncated").is_none(), "{edit}");
    }

    #[test]
    fn buffer_ids_count_up_and_serialize_as_numbers() {
        let first = BufferTraceId::next();
        let second = BufferTraceId::next();
        let (a, b) = (
            serde_json::to_value(first).unwrap().as_u64().unwrap(),
            serde_json::to_value(second).unwrap().as_u64().unwrap(),
        );
        assert!(b > a);
        assert_ne!(
            Buffer::from_text("a").trace_id(),
            Buffer::from_text("b").trace_id()
        );
    }
}
