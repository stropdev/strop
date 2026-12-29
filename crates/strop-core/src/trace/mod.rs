//! The diagnostic trace's model: events, bounds, the tape's reader and replay checks, and
//! the chunked-value codec. Nothing here owns a file, a thread or a global; the recorder
//! that writes a capture lives in `strop-trace-io` and reaches a `Tape` through [`TapeSink`].
//! Capture is bounded (total bytes, total events, per-record bytes) and every finished
//! file ends with an explicit terminal `TraceEnd` marker, so a capped or failed capture can
//! never be mistaken for a complete one. Forensic values over the per-record cap travel as
//! ordered `replay_chunk` runs (schema 3) that the reader reassembles strictly, or refuses.
pub mod bounded;
pub mod chunk;
mod event;
pub mod export;
pub mod replay;

pub use event::{
    preview, Clock, ContentPolicy, EventKind, Limits, TraceOptions, LOGICAL_UNIX_SECONDS,
    MAX_CAPTURE_BYTES, MAX_CAPTURE_EVENTS, MAX_RECORD_BYTES, SCHEMA_VERSION, TERMINAL_RESERVE,
};
pub use replay::TapeSink;

/// Where a pure producer (a buffer's mutations, engine job logs) reports diagnostic events
/// without owning a recorder. `strop-host::trace` supplies the sink backed by the process
/// capture; a producer with [`NullEventSink`] records nothing.
pub trait EventSink: Send + Sync {
    /// Whether a capture is running (a producer skips building its payload when not).
    fn enabled(&self) -> bool;
    /// Whether full content may ride along.
    fn capture_content(&self) -> bool;
    /// Record one event.
    fn record(&self, kind: EventKind, fields: serde_json::Value);
    /// The active capture's own output file, if any (for watch self-suppression).
    fn active_path(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// No-op event sink used by a pure engine when no host recorder is installed.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullEventSink;

impl EventSink for NullEventSink {
    fn enabled(&self) -> bool {
        false
    }
    fn capture_content(&self) -> bool {
        false
    }
    fn record(&self, _kind: EventKind, _fields: serde_json::Value) {}
}

/// Lazy diagnostic producer over an [`EventSink`]: skips payload construction when disabled.
pub fn record_with<T: serde::Serialize>(
    sink: &dyn EventSink,
    kind: EventKind,
    fields: impl FnOnce() -> T,
) {
    if !sink.enabled() {
        return;
    }
    if let Ok(value) = serde_json::to_value(fields()) {
        sink.record(kind, value);
    }
}

/// Record one serializable diagnostic event through an [`EventSink`].
pub fn record<T: serde::Serialize>(sink: &dyn EventSink, kind: EventKind, fields: &T) {
    if !sink.enabled() {
        return;
    }
    if let Ok(value) = serde_json::to_value(fields) {
        sink.record(kind, value);
    }
}

/// Diagnostic text excerpts stay well below the per-record cap even under
/// the worst-case six-fold JSON escaping of control scalars, so an honest
/// record of any edit still fits one line; the true byte size always
/// travels in a sibling field and the excerpt says when it was cut.
pub const MAX_EXCERPT_BYTES: usize = 32 * 1024;

/// Bound a diagnostic payload to [`MAX_EXCERPT_BYTES`] on a char boundary.
/// Replay values never take excerpts — they chunk instead, because replay
/// equality is byte-exact; this is for diagnostic streams only.
pub fn excerpt(text: &str) -> (&str, bool) {
    if text.len() <= MAX_EXCERPT_BYTES {
        return (text, false);
    }
    let (prefix, _) = text.split_at(text.floor_char_boundary(MAX_EXCERPT_BYTES));
    (prefix, true)
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn diagnostic_excerpt_keeps_whole_characters_within_32_kib() {
        let prefix = "a".repeat((32 << 10) - 1);
        let exact = format!("{prefix}b");
        assert_eq!(excerpt(&exact), (exact.as_str(), false));
        assert_eq!(excerpt(&format!("{exact}c")), (exact.as_str(), true));
        assert_eq!(excerpt(&format!("{prefix}日")), (prefix.as_str(), true));
    }
}
