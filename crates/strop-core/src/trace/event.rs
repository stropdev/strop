//! Schema vocabulary shared by producers; payloads retain their domain's types.
//!
//! Schema 2 adds the closed forensic substream (`Replay` nodes, captured only
//! under the `Full` content policy) and the always-present terminal `TraceEnd`
//! marker that distinguishes a complete capture from a capped or failed one.
//! Schema 3 adds `ReplayChunk`: a forensic value over the per-record cap
//! travels as an ordered chunk run instead of refusing the capture. Readers
//! accept only the current schema.
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 3;

/// Hard upper bounds a capture may use. They exist so a runaway producer
/// cannot fill the disk; `start` refuses anything outside them, and the
/// reader applies the same totals, so writer and reader agree everywhere.
/// Embedded terminals made captures a multi-content-class artifact: one
/// sustained-output session re-records full frames per update, which stays
/// honest and bounded but no longer fits a text-editor-sized budget.
pub const MAX_CAPTURE_BYTES: usize = 512 * 1024 * 1024;
pub const MAX_CAPTURE_EVENTS: u64 = 100_000;
pub const MAX_RECORD_BYTES: usize = 256 * 1024;
/// The writer always reserves this much of the byte budget for the
/// terminal marker, so a capture that hits its cap still ends legibly.
pub const TERMINAL_RESERVE: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    SessionStart,
    SessionEnd,
    Input,
    Paste,
    State,
    Document,
    Mutation,
    History,
    Render,
    Resize,
    JobStarted,
    JobFinished,
    JobRejected,
    LspMessage,
    Replay,
    ReplayChunk,
    TraceEnd,
    Error,
    Panic,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ContentPolicy {
    /// Keys, paths and bounded previews are still sensitive; this is not redaction.
    #[default]
    Metadata,
    /// Include whole document/paste payloads for reproduction, explicitly opted in.
    Full,
}

/// Bounded capture: total bytes, total events, per-record bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub bytes: usize,
    pub events: u64,
    pub record_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: MAX_CAPTURE_BYTES,
            events: MAX_CAPTURE_EVENTS,
            record_bytes: MAX_RECORD_BYTES,
        }
    }
}

impl Limits {
    /// Hard bounds only — there is no CLI knob that lifts them.
    pub fn valid(&self) -> bool {
        self.bytes >= TERMINAL_RESERVE * 2
            && self.bytes <= MAX_CAPTURE_BYTES
            && self.events > 0
            && self.events <= MAX_CAPTURE_EVENTS
            && self.record_bytes > 0
            && self.record_bytes <= MAX_RECORD_BYTES
    }
}

/// Where a capture's timestamps come from.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    /// The host's clocks: elapsed microseconds, the monotonic and unix time of every action.
    #[default]
    Wall,
    /// A counter that advances by one per stamp and a fixed unix time, so two recordings of
    /// the same script are byte-identical (a headless script has no wall time to report).
    Logical,
}

/// The unix time a logical clock reports, in seconds.
pub const LOGICAL_UNIX_SECONDS: i64 = 1_700_000_000;

#[derive(Debug, Default, Clone, Copy)]
pub struct TraceOptions {
    pub content: ContentPolicy,
    pub limits: Limits,
    pub clock: Clock,
}

/// UTF-8-safe bounded preview. The byte length and full text are separate fields.
pub fn preview(text: &str) -> String {
    let mut chars = text.chars();
    let mut result: String = chars.by_ref().take(120).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(bytes: usize, events: u64, record_bytes: usize) -> Limits {
        Limits {
            bytes,
            events,
            record_bytes,
        }
    }

    #[test]
    fn the_defaults_are_valid_and_each_bound_is_checked_at_both_ends() {
        assert!(Limits::default().valid());
        let ok = |l: Limits| l.valid();
        // bytes: at least twice the terminal reserve, at most the cap
        assert!(ok(limits(TERMINAL_RESERVE * 2, 1, 1)));
        assert!(!ok(limits(TERMINAL_RESERVE * 2 - 1, 1, 1)));
        // The public cap is 512 MiB, independently of the default limits.
        let cap = 512 << 20;
        assert!(ok(limits(cap, 1, 1)));
        assert!(!ok(limits(cap + 1, 1, 1)));
        // events: positive, at most the cap
        assert!(!ok(limits(MAX_CAPTURE_BYTES, 0, 1)));
        assert!(ok(limits(MAX_CAPTURE_BYTES, MAX_CAPTURE_EVENTS, 1)));
        assert!(!ok(limits(MAX_CAPTURE_BYTES, MAX_CAPTURE_EVENTS + 1, 1)));
        // record bytes: positive, at most the cap
        assert!(!ok(limits(MAX_CAPTURE_BYTES, 1, 0)));
        assert!(ok(limits(MAX_CAPTURE_BYTES, 1, MAX_RECORD_BYTES)));
        assert!(!ok(limits(MAX_CAPTURE_BYTES, 1, MAX_RECORD_BYTES + 1)));
    }

    #[test]
    fn a_preview_keeps_120_characters_and_marks_a_cut() {
        let exact = "é".repeat(120);
        assert_eq!(preview(&exact), exact);
        let longer = "é".repeat(121);
        assert_eq!(preview(&longer), format!("{exact}…"));
        assert_eq!(preview(""), "");
    }
}
