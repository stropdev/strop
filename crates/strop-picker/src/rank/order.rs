//! Orders that are not match scores (0093 §3.4, §4.2): what the user
//! reached for lately, and where a content hit sits in the tree.

use crate::{Item, Payload};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use strop_core::id::DocumentId;

#[derive(Debug, Default)]
struct Places {
    buffers: HashMap<DocumentId, u32>,
    paths: HashMap<PathBuf, u32>,
    current: Option<DocumentId>,
}

/// Paths the user reached for, best first. The empty query lists them
/// ahead of the walk; a typed query adds a small bonus, so among equal
/// matches the familiar file leads and a better match still wins.
#[derive(Debug, Clone, Default)]
pub struct Priors(Arc<Places>);

impl Priors {
    /// Open rows are already in display order. History only ranks inventory
    /// rows and can never promote a namesake over a live document.
    pub fn new(
        current: Option<DocumentId>,
        open: impl IntoIterator<Item = DocumentId>,
        history: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let mut places = Places {
            current,
            ..Places::default()
        };
        for id in open {
            let place = u32::try_from(places.buffers.len()).unwrap_or(u32::MAX);
            places.buffers.entry(id).or_insert(place);
        }
        for path in history {
            let place = places.buffers.len().saturating_add(places.paths.len());
            places
                .paths
                .entry(path)
                .or_insert(u32::try_from(place).unwrap_or(u32::MAX));
        }
        Self(Arc::new(places))
    }

    pub fn is_empty(&self) -> bool {
        self.0.buffers.is_empty() && self.0.paths.is_empty()
    }

    fn prior(&self, item: &Item) -> Option<u32> {
        match &item.payload {
            Payload::Buffer(id) => self.0.buffers.get(id).copied(),
            Payload::File(path) => self.0.paths.get(path).copied(),
            Payload::Grep { .. }
            | Payload::Symbol { .. }
            | Payload::Remote { .. }
            | Payload::WorkspaceRoot(_)
            | Payload::RemoteDirectory(_)
            | Payload::RemoteConnect(_)
            | Payload::Action(_)
            | Payload::Jump { .. }
            | Payload::IndentChoice(_)
            | Payload::ThemeChoice(_)
            | Payload::ProjectStatus(_)
            | Payload::Branch(_) => None,
        }
    }

    /// Reserve zero for the active file so even an unvisited alternative
    /// ranks above it, independent of the order the walk delivers them in.
    pub(super) fn standing(&self, item: &Item) -> u32 {
        if matches!(item.payload, Payload::Buffer(id) if Some(id) == self.0.current) {
            return 0;
        }
        match self.prior(item) {
            Some(place) => u32::MAX.saturating_sub(place).max(2),
            None => 1,
        }
    }

    /// A typed query's bonus: about three matched characters for the
    /// handful most reached for, tapering to one.
    pub(super) fn bonus(&self, item: &Item) -> u32 {
        match self.prior(item) {
            Some(0..8) => 48,
            Some(8..32) => 32,
            Some(_) => 16,
            None => 0,
        }
    }
}

/// Tree order for two paths: component by component, the way a sorted
/// directory walk visits them. Comparing bytes with the separator below
/// every other byte is that order without splitting either path.
pub fn tree_order(a: &[u8], b: &[u8]) -> Ordering {
    let rank = |byte: u8| if byte == b'/' { 0 } else { u16::from(byte) + 1 };
    for (left, right) in a.iter().zip(b) {
        if left != right {
            return rank(*left).cmp(&rank(*right));
        }
    }
    a.len().cmp(&b.len())
}

/// Content hits read in tree order, then by position in the file. Search
/// workers finish files in whatever order the disk answers; this is what
/// makes the list the same every time (0093 §4.2).
pub(super) fn hit_order(a: &Item, b: &Item) -> Ordering {
    match (&a.payload, &b.payload) {
        (
            Payload::Grep {
                location: left,
                line: left_line,
                col: left_col,
                ..
            },
            Payload::Grep {
                location: right,
                line: right_line,
                col: right_col,
                ..
            },
        ) => tree_order(
            left.path.as_os_str().as_encoded_bytes(),
            right.path.as_os_str().as_encoded_bytes(),
        )
        .then(left_line.cmp(right_line))
        .then(left_col.cmp(right_col)),
        _ => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_order_is_the_sorted_walk_not_the_byte_order() {
        // `a-b` sorts before `a/` as bytes, but a walk lists directory
        // `a`'s children under `a` before it reaches the sibling `a-b`.
        assert_eq!(tree_order(b"a/x", b"a-b/x"), Ordering::Less);
        assert_eq!(tree_order(b"a/x", b"a/x"), Ordering::Equal);
        assert_eq!(tree_order(b"a", b"a/x"), Ordering::Less);
        assert_eq!(tree_order(b"b/a", b"a/b"), Ordering::Greater);
        let mut paths = ["src/b.rs", "src-old/a.rs", "src/a/z.rs", "Makefile"];
        paths.sort_by(|a, b| tree_order(a.as_bytes(), b.as_bytes()));
        assert_eq!(
            paths,
            ["Makefile", "src/a/z.rs", "src/b.rs", "src-old/a.rs"]
        );
    }

    #[test]
    fn priors_rank_by_document_or_native_path_not_display_spelling() {
        let mut arena = strop_core::id::Arena::default();
        let here = arena.try_insert(()).unwrap();
        let previous = arena.try_insert(()).unwrap();
        let priors = Priors::new(Some(here), [previous, here], ["a".into(), "a".into()]);
        let [last, recent, unknown, current] = [
            Payload::Buffer(previous),
            Payload::File("a".into()),
            Payload::File("new/b".into()),
            Payload::Buffer(here),
        ]
        .map(|payload| Item {
            badge: None,
            text: "same display".into(),
            payload,
            facts: Default::default(),
        });
        assert!(priors.standing(&last) > priors.standing(&recent));
        assert!(priors.standing(&recent) > priors.standing(&unknown));
        assert!(priors.standing(&unknown) > priors.standing(&current));
        assert_eq!(priors.bonus(&unknown), 0);
        assert!(priors.bonus(&last) > 0);
        assert!(priors.bonus(&current) > 0);
    }
}
