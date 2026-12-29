//! Pure snippet tabstop session state (`#501`, 0069 D05).

/// One snippet tabstop occurrence (repeated indexes are linked stops).
/// `offsets` are (start, end) byte offsets, one per mirrored target,
/// primary first; a zero-length offset is a caret-only stop (e.g. `$0`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SnippetStop {
    pub index: u32,
    pub offsets: Vec<(usize, usize)>,
}

/// The renderer's view of the active tabstop: primary range plus linked
/// stops and mirrored targets.
pub(crate) struct SnippetRanges(pub Option<(usize, usize)>, pub Vec<(usize, usize)>);

/// The live tabstop session: every stop of the snippet, the unique
/// indexes in visit order, and the active position in that order.
pub(crate) struct SnippetSession {
    pub(crate) stops: Vec<SnippetStop>,
    /// Unique indexes ascending, with `$0` (index 0) always last.
    pub(crate) order: Vec<u32>,
    pub(crate) active: usize,
}

/// What one key did to the session.
pub(crate) enum SnippetKeyOutcome {
    /// The session consumed the key.
    Consumed,
    /// The session ended; the key belongs to normal insert handling.
    EndAndForward,
    /// Not a session key — insert normally (placeholder replaced first,
    /// if any was still selected).
    PassThrough,
}

impl SnippetSession {
    /// The active index's ranges, primary first — every occurrence of the
    /// active tabstop (linked stops and mirrored targets).
    pub(crate) fn active_ranges(&self) -> Vec<(usize, usize)> {
        let Some(index) = self.order.get(self.active) else {
            return Vec::new();
        };
        self.stops
            .iter()
            .filter(|stop| stop.index == *index)
            .flat_map(|stop| stop.offsets.iter().copied())
            .collect()
    }
}
