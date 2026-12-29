//! The wire log (docs/specs/bridge.md, "The wire log"): one JSON line per
//! message sent or received, in order, with its kind and the fields that make
//! a session checkable (`seq`, `id`, sizes, counts). Never a symbol, a key, a
//! text or a `Bye` detail. `models/validate_trace.py` replays it against
//! `models/Bridge.tla`.
use crate::{input::Input, Client, Server};
use serde_json::{json, Map, Value};
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy)]
pub enum Dir {
    Send,
    Recv,
}

/// What a message shows in the log: its kind and nothing it carries.
pub trait Describe {
    fn describe(&self) -> Map<String, Value>;
}

struct Sink {
    out: Box<dyn Write + Send>,
    n: u64,
}

/// A handle that can be cloned across the reader and the writer. `off()` records nothing.
#[derive(Clone, Default)]
pub struct WireLog(Option<Arc<Mutex<Sink>>>);

impl WireLog {
    pub fn off() -> Self {
        Self(None)
    }
    pub fn to_writer(out: impl Write + Send + 'static) -> Self {
        Self(Some(Arc::new(Mutex::new(Sink {
            out: Box::new(out),
            n: 0,
        }))))
    }
    pub fn record(&self, dir: Dir, message: &impl Describe) -> io::Result<()> {
        self.line(Some(dir), message.describe())
    }
    /// Record an encoded message, attaching its wire byte length to `Frame` records (#1099).
    pub fn record_encoded(
        &self,
        dir: Dir,
        message: &impl Describe,
        wire_bytes: usize,
    ) -> io::Result<()> {
        let mut fields = message.describe();
        if fields.get("kind").and_then(Value::as_str) == Some("Frame") {
            fields.insert("bytes".into(), json!(wire_bytes));
        }
        self.line(Some(dir), fields)
    }
    /// The end of the peer's output.
    pub fn record_eof(&self) -> io::Result<()> {
        let mut fields = Map::new();
        fields.insert("kind".into(), json!("Eof"));
        self.line(None, fields)
    }
    fn line(&self, dir: Option<Dir>, mut fields: Map<String, Value>) -> io::Result<()> {
        let Some(sink) = &self.0 else {
            return Ok(());
        };
        let mut sink = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        sink.n = sink.n.saturating_add(1);
        fields.insert("n".into(), json!(sink.n));
        if let Some(dir) = dir {
            let dir = match dir {
                Dir::Send => "send",
                Dir::Recv => "recv",
            };
            fields.insert("dir".into(), json!(dir));
        }
        // One write per line: a server that is killed mid-record leaves whole lines only.
        let mut line = serde_json::to_vec(&fields)?;
        line.push(b'\n');
        sink.out.write_all(&line)?;
        sink.out.flush()
    }
}

fn kind(name: &str) -> Map<String, Value> {
    let mut fields = Map::new();
    fields.insert("kind".into(), json!(name));
    fields
}
fn with(name: &str, extra: Value) -> Map<String, Value> {
    let mut fields = kind(name);
    if let Value::Object(extra) = extra {
        fields.extend(extra);
    }
    fields
}

/// The ranges and the capability names; the version string is not logged.
fn hello_fields(hello: &crate::Hello) -> Map<String, Value> {
    with(
        "Hello",
        json!({ "protocol": hello.protocol, "lowest": hello.lowest,
                "capabilities": hello.capability_names() }),
    )
}
/// The kind of a `Bye`; its detail is shown, never logged.
fn bye_fields(bye: &crate::Bye) -> Map<String, Value> {
    with("Bye", json!({ "bye": format!("{:?}", bye.kind) }))
}

impl Describe for Server {
    fn describe(&self) -> Map<String, Value> {
        match self {
            Server::Hello(hello) => hello_fields(hello),
            Server::Frame(frame) => with(
                "Frame",
                json!({ "seq": frame.seq, "size": [frame.size.0, frame.size.1],
                        "rows": frame.rows.len(),
                        "facts": frame.facts.is_some() }),
            ),
            Server::SetClipboard { text } => with("SetClipboard", json!({ "bytes": text.len() })),
            Server::ClipboardRead { id } => with("ClipboardRead", json!({ "id": id })),
            Server::SetClipboardBegin { transfer, total } => with(
                "SetClipboardBegin",
                json!({ "transfer": transfer, "total": total }),
            ),
            Server::SetClipboardChunk { transfer, text } => with(
                "SetClipboardChunk",
                json!({ "transfer": transfer, "bytes": text.len() }),
            ),
            Server::SetClipboardCancel { transfer } => {
                with("SetClipboardCancel", json!({ "transfer": transfer }))
            }
            Server::ClipboardReadCancel { id } => with("ClipboardReadCancel", json!({ "id": id })),
            Server::Bye(bye) => bye_fields(bye),
        }
    }
}

impl Describe for Client {
    fn describe(&self) -> Map<String, Value> {
        match self {
            Client::Hello(hello) => hello_fields(hello),
            Client::Bye(bye) => bye_fields(bye),
            Client::Input(Input::Paste(text)) => with("Input", json!({ "bytes": text.len() })),
            Client::Input(_) => kind("Input"),
            Client::Resize { cols, rows } => with("Resize", json!({ "size": [cols, rows] })),
            Client::Focus(_) => kind("Focus"),
            Client::FrameAck { seq } => with("FrameAck", json!({ "seq": seq })),
            Client::ClipboardReply { id, result } => {
                with("ClipboardReply", json!({ "id": id, "ok": result.is_ok() }))
            }
            Client::ClipboardReplyBegin { id, total } => {
                with("ClipboardReplyBegin", json!({ "id": id, "total": total }))
            }
            Client::ClipboardReplyChunk { id, text } => with(
                "ClipboardReplyChunk",
                json!({ "id": id, "bytes": text.len() }),
            ),
            Client::SetClipboardCancel { transfer } => {
                with("SetClipboardCancel", json!({ "transfer": transfer }))
            }
            Client::Close => kind("Close"),
            Client::Detach => kind("Detach"),
            // The path is a detail: never logged.
            Client::Open { .. } => kind("Open"),
        }
    }
}
