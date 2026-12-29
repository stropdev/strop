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
    /// Start a tabstop session on `world` (collapsing to `$0` when there are no placeholders).
    pub(crate) fn enter(world: &mut super::World, stops: Vec<SnippetStop>) -> Option<Self> {
        let mut order: Vec<u32> = stops.iter().map(|stop| stop.index).collect();
        order.sort_unstable();
        order.dedup();
        order.retain(|index| *index != 0);
        order.push(0);
        let session = Self {
            stops,
            order,
            active: 0,
        };
        if session.order.len() == 1 && session.order[0] == 0 {
            if let Some((start, _)) = session.active_ranges().first() {
                world.sels_mut().collapse_primary(*start);
            }
            return None;
        }
        session.select(world);
        Some(session)
    }

    pub(crate) fn select(&self, world: &mut super::World) {
        let ranges = self.active_ranges();
        if let Some(&(start, end)) = ranges.first() {
            world.sels_mut().stretch_primary(start, end);
            world.sels_mut().set_extra_selections(
                ranges
                    .iter()
                    .skip(1)
                    .map(|&(anchor, head)| strop_core::selection::Selection { anchor, head })
                    .collect::<Vec<strop_core::selection::Selection>>(),
            );
        }
    }

    pub(crate) fn selection_ranges(&self) -> SnippetRanges {
        let mut ranges = self.active_ranges();
        let primary = (!ranges.is_empty()).then(|| ranges.remove(0));
        SnippetRanges(primary, ranges)
    }

    pub(crate) fn remap_stops(&mut self, map: impl Fn(usize) -> usize) {
        for stop in &mut self.stops {
            for offset in &mut stop.offsets {
                *offset = (map(offset.0), map(offset.1));
            }
        }
    }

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
