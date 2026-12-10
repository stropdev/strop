//! Mutation diagnostics at the mechanics boundary, including open undo groups.
use crate::Buffer;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use strop_trace::{capture_content, enabled, record, EventKind};

static NEXT_BUFFER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct BufferTraceId(u64);
impl BufferTraceId {
    pub(crate) fn next() -> Self {
        Self(NEXT_BUFFER.fetch_add(1, Ordering::Relaxed))
    }
}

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

    pub(crate) fn trace_edit(
        &self,
        source: crate::ChangeOrigin,
        start_byte: usize,
        removed_bytes: usize,
        inserted: &str,
    ) {
        if !enabled() {
            return;
        }
        // True size always recorded; the text itself rides as a bounded
        // excerpt so no edit can outgrow the per-record cap.
        let (text, text_truncated) = strop_trace::excerpt(inserted);
        record(
            EventKind::Mutation,
            &Mutation {
                buffer: self.trace_id(),
                source,
                revision: self.revision().get(),
                start_byte,
                removed_bytes,
                inserted_bytes: inserted.len(),
                inserted_text: capture_content().then(|| text.to_owned()),
                text_truncated: text_truncated && capture_content(),
            },
        );
    }

    pub(crate) fn trace_snapshot(&self, removed_bytes: usize) {
        if !enabled() {
            return;
        }
        let (text, text_truncated) = capture_content()
            .then(|| self.text_excerpt())
            .map_or((None, false), |(text, truncated)| (Some(text), truncated));
        record(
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
        if !enabled() {
            return;
        }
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
        #[derive(Serialize)]
        struct AppliedHistory<'a> {
            buffer: BufferTraceId,
            revision: u64,
            edits: Vec<HistoryEdit<'a>>,
        }
        record(
            EventKind::History,
            &AppliedHistory {
                buffer: self.trace_id(),
                revision: self.revision().get(),
                edits: edits
                    .iter()
                    .map(|edit| {
                        let (text, text_truncated) = strop_trace::excerpt(&edit.text);
                        HistoryEdit {
                            start_byte: edit.at,
                            bytes: edit.text.len(),
                            kind: edit.kind,
                            text: capture_content().then_some(text),
                            text_truncated: text_truncated && capture_content(),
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
    use serde_json::Value;
    use strop_trace::{start, ContentPolicy, TraceOptions, MAX_EXCERPT_BYTES};

    /// `start` is process-global: tests that open a session take turns.
    static SESSION: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    /// Run `body` under a capture; the events recorded for its buffer.
    fn traced(content: ContentPolicy, body: impl FnOnce(&mut Buffer)) -> Vec<Value> {
        let _turn = SESSION.lock();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trace.jsonl");
        let options = TraceOptions {
            content,
            ..TraceOptions::default()
        };
        let session = start(&path, options).unwrap();
        let mut buffer = Buffer::from_text("hello");
        let id = serde_json::to_value(buffer.trace_id()).unwrap();
        body(&mut buffer);
        session.finish().unwrap();
        std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|event| event["fields"]["buffer"] == id)
            .collect()
    }

    fn big() -> String {
        "x".repeat(MAX_EXCERPT_BYTES + 10)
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

    #[test]
    fn edits_snapshots_and_history_are_recorded_with_their_bytes_and_text() {
        let events = traced(ContentPolicy::Full, |buffer| {
            buffer.edit().insert(5usize, " world").unwrap();
            buffer
                .system_edit()
                .replace_rope(ropey::Rope::from_str("xyz"))
                .unwrap();
            let step = buffer.open_step();
            buffer.edit().insert(0usize, "Z").unwrap();
            let _ = buffer.close_step(step);
            buffer.undo().unwrap();
        });
        let kinds: Vec<_> = events
            .iter()
            .map(|e| e["event"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["mutation", "mutation", "mutation", "mutation", "history"]
        );
        let fields = |n: usize| &events[n]["fields"];
        assert_eq!(fields(0)["source"], "User");
        assert_eq!(
            (
                &fields(0)["start_byte"],
                &fields(0)["removed_bytes"],
                &fields(0)["inserted_bytes"]
            ),
            (&Value::from(5), &Value::from(0), &Value::from(6))
        );
        assert_eq!(fields(0)["inserted_text"], " world");
        assert!(fields(0).get("text_truncated").is_none());
        // the snapshot: the whole old text out, the whole new text in
        assert_eq!(fields(1)["source"], "System");
        assert_eq!(fields(1)["start_byte"], 0);
        assert_eq!(fields(1)["removed_bytes"], 11);
        assert_eq!(fields(1)["inserted_bytes"], 3);
        assert_eq!(fields(1)["inserted_text"], "xyz");
        assert!(fields(1).get("text_truncated").is_none());
        assert_eq!(fields(3)["source"], "History");
        assert_eq!(fields(4)["edits"][0]["start_byte"], 0);
        assert_eq!(fields(4)["edits"][0]["bytes"], 1);
        assert_eq!(fields(4)["edits"][0]["kind"], "Delete");
        assert_eq!(fields(4)["edits"][0]["text"], "Z");
        assert!(fields(4)["edits"][0].get("text_truncated").is_none());
        assert_eq!(fields(4)["revision"], fields(3)["revision"]);
    }

    #[test]
    fn without_content_capture_only_sizes_are_recorded() {
        let events = traced(ContentPolicy::default(), |buffer| {
            buffer.edit().insert(0usize, &big()).unwrap();
            buffer
                .system_edit()
                .replace_rope(ropey::Rope::from_str(&big()))
                .unwrap();
            let step = buffer.open_step();
            buffer.edit().insert(0usize, &big()).unwrap();
            let _ = buffer.close_step(step);
            buffer.undo().unwrap();
        });
        assert_eq!(events.len(), 5);
        for event in &events {
            let fields = &event["fields"];
            if event["event"] == "history" {
                let edit = &fields["edits"][0];
                assert_eq!(edit["bytes"], MAX_EXCERPT_BYTES + 10);
                assert!(edit.get("text").is_none() && edit.get("text_truncated").is_none());
            } else {
                assert!(fields.get("inserted_text").is_none(), "{fields}");
                assert!(fields.get("text_truncated").is_none(), "{fields}");
            }
        }
    }

    #[test]
    fn with_content_capture_a_long_text_is_cut_and_marked() {
        let events = traced(ContentPolicy::Full, |buffer| {
            buffer.edit().insert(0usize, &big()).unwrap();
            buffer
                .system_edit()
                .replace_rope(ropey::Rope::from_str(&big()))
                .unwrap();
            let step = buffer.open_step();
            buffer.edit().insert(0usize, &big()).unwrap();
            let _ = buffer.close_step(step);
            buffer.undo().unwrap();
        });
        assert_eq!(events.len(), 5);
        for event in &events {
            let fields = &event["fields"];
            if event["event"] == "history" {
                let edit = &fields["edits"][0];
                assert_eq!(edit["text"].as_str().unwrap().len(), MAX_EXCERPT_BYTES);
                assert_eq!(edit["text_truncated"], true);
            } else if fields["source"] != "History" {
                assert_eq!(
                    fields["inserted_text"].as_str().unwrap().len(),
                    MAX_EXCERPT_BYTES
                );
                assert_eq!(fields["text_truncated"], true);
            }
        }
    }
}
