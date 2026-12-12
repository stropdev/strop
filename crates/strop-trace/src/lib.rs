//! The diagnostic trace's model: events, bounds, the tape's reader and replay checks, and
//! the chunked-value codec. Nothing here owns a file, a thread or a global; the recorder
//! that writes a capture lives in `strop-trace-io` and reaches a `Tape` through [`TapeSink`].
//! Capture is bounded (total bytes, total events, per-record bytes) and every finished
//! file ends with an explicit terminal `TraceEnd` marker, so a capped or failed capture can
//! never be mistaken for a complete one. Forensic values over the per-record cap travel as
//! ordered `replay_chunk` runs (schema 3) that the reader reassembles strictly, or refuses.
#![deny(unreachable_pub)]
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

/// Where a pure producer (a buffer's mutations) reports diagnostic events without owning a
/// recorder. `strop-trace-io` supplies the sink backed by the process capture; a producer
/// with no sink records nothing.
pub trait EventSink: Send + Sync {
    /// Whether a capture is running (a producer skips building its payload when not).
    fn enabled(&self) -> bool;
    /// Whether full content may ride along.
    fn capture_content(&self) -> bool;
    /// Record one event.
    fn record(&self, kind: EventKind, fields: serde_json::Value);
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
    let mut end = MAX_EXCERPT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}
