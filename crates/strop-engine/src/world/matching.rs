//! Pure passive delimiter matching types, cache state, and scanner (`#501`).

use std::collections::HashMap;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::Buffer;
use strop_grammar::{delimiter_pair, matching_delimiter_at, MatchCancelled};

/// A document or preview buffer targeted by background analysis and delimiter matching.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum AnalysisTarget {
    Document(DocumentId),
    Preview(strop_core::workspace::ResourceLocation),
}

/// The cheap UI-side gate: the caret (or, in Insert, the just-typed
/// byte) must sit on a delimiter byte before any job is worth owning.
/// The lexical check is the worker's; this only keeps non-delimiter
/// carets from allocating work — it never scans.
pub(crate) fn near_delimiter(buf: &Buffer, caret: usize, insert: bool) -> bool {
    let on = buf
        .byte_at(caret)
        .is_some_and(|byte| delimiter_pair(byte).is_some());
    let typed = insert
        && caret
            .checked_sub(1)
            .and_then(|before| buf.byte_at(before))
            .is_some_and(|byte| delimiter_pair(byte).is_some());
    on || typed
}

/// A match job's identity: the source document at one revision, the
/// probe caret in SOURCE bytes and the Insert-mode just-typed probe.
/// The overlay paints exact-key cache hits only.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchKey {
    pub target: AnalysisTarget,
    pub revision: BufferRevision,
    pub caret: usize,
    pub insert: bool,
}

/// Both delimiter byte offsets of a pair, in the target source document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PairMatch {
    pub first: usize,
    pub second: usize,
}

/// Per-source match jobs and their exact-key results. Owned by
/// `AnalysisState` so the edit/forget/stop lifecycle covers it.
#[derive(Default)]
pub(crate) struct PairState {
    pub(crate) pending: crate::effect::Admission<AnalysisTarget, MatchKey>,
    pub(crate) cache: HashMap<AnalysisTarget, Vec<(MatchKey, Option<PairMatch>)>>,
}

impl PairState {
    pub(crate) fn pending_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// The owned job already computes this frame's key: a cache miss
    /// while the worker is busy must not resubmit per frame.
    pub(crate) fn pending_covers(&self, key: &MatchKey) -> bool {
        self.pending
            .get(&key.target)
            .is_some_and(|pending| pending.ticket.key == *key)
    }

    /// A queued scan for a buffer that just changed is unwanted work;
    /// its delivery would fail the revision recheck anyway.
    pub(crate) fn cancel_target(&mut self, target: &AnalysisTarget) {
        self.pending.remove(target);
    }

    pub(crate) fn cancel_all(&mut self) {
        self.pending.drain_cancel();
    }

    pub(crate) fn forget(&mut self, target: &AnalysisTarget) {
        self.cancel_target(target);
        self.cache.remove(target);
    }

    pub(crate) fn lookup(&self, key: &MatchKey) -> Option<Option<PairMatch>> {
        self.cache
            .get(&key.target)?
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| *value)
    }

    pub(crate) fn store(&mut self, key: MatchKey, value: Option<PairMatch>) {
        let entries = self.cache.entry(key.target.clone()).or_default();
        entries.retain(|(k, _)| *k != key);
        // a small ring: walking the caret across a line's delimiters
        // revisits recent keys; old revisions age out unused
        const CACHED_MATCHES: usize = 8;
        while entries.len() >= CACHED_MATCHES {
            entries.remove(0);
        }
        entries.push((key, value));
    }
}

/// Unlike `%`, the passive overlay never searches ahead from a plain byte.
pub(crate) fn match_delimiters(
    buf: &Buffer,
    caret: usize,
    insert: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Option<(usize, usize)>, MatchCancelled> {
    if cancelled() {
        return Err(MatchCancelled);
    }
    let probe = if buf.byte_at(caret).and_then(delimiter_pair).is_some() {
        Some(caret)
    } else {
        caret
            .checked_sub(1)
            .filter(|_| insert)
            .filter(|&at| buf.byte_at(at).and_then(delimiter_pair).is_some())
    };
    let Some(probe) = probe else { return Ok(None) };
    matching_delimiter_at(buf, probe, cancelled)
        .map(|mate| mate.map(|mate| (probe.min(mate), probe.max(mate))))
}
