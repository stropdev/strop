//! Orders that are not match scores (0093 §3.4, §4.2): what the user
//! reached for lately, and where a content hit sits in the tree.

use crate::{Item, Payload};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenFile {
    pub last: bool,
    pub dirty: bool,
}

#[derive(Debug)]
struct Prior {
    place: u32,
    current: bool,
    open: Option<OpenFile>,
}

/// Paths the user reached for, best first. The empty query lists them
/// ahead of the walk; a typed query adds a small bonus, so among equal
/// matches the familiar file leads and a better match still wins.
#[derive(Debug, Clone, Default)]
pub struct Priors(Arc<HashMap<PathBuf, Prior>>);

impl Priors {
    /// Paths are relative to one picker root. Visit history can repeat open
    /// files; inserting those first keeps their identity and MRU position.
    pub fn new(
        current: Option<(PathBuf, bool)>,
        others: impl IntoIterator<Item = (PathBuf, bool)>,
        history: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let mut places = HashMap::new();
        let mut insert = |path, current, open| {
            let place = u32::try_from(places.len()).unwrap_or(u32::MAX);
            places.entry(path).or_insert(Prior {
                place,
                current,
                open,
            });
        };
        for (i, (path, dirty)) in others.into_iter().enumerate() {
            insert(
                path,
                false,
                Some(OpenFile {
                    last: i == 0,
                    dirty,
                }),
            );
        }
        if let Some((path, dirty)) = current {
            insert(path, true, Some(OpenFile { last: false, dirty }));
        }
        for path in history {
            insert(path, false, None);
        }
        Self(Arc::new(places))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn prior(&self, item: &Item) -> Option<&Prior> {
        let Payload::File(path) = &item.payload else {
            return None;
        };
        self.0.get(path)
    }

    pub fn open_file(&self, item: &Item) -> Option<OpenFile> {
        self.prior(item)?.open
    }

    /// Reserve zero for the active file so even an unvisited alternative
    /// ranks above it, independent of the order the walk delivers them in.
    pub(super) fn standing(&self, item: &Item) -> u32 {
        match self.prior(item) {
            Some(prior) if prior.current => 0,
            Some(prior) => u32::MAX.saturating_sub(prior.place).max(2),
            None => 1,
        }
    }

    /// A typed query's bonus: about three matched characters for the
    /// handful most reached for, tapering to one.
    pub(super) fn bonus(&self, item: &Item) -> u32 {
        match self.prior(item).map(|p| p.place) {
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
    fn priors_keep_the_first_place_a_path_was_given() {
        let priors = Priors::new(
            Some(("here/b".into(), false)),
            [("other/b".into(), true)],
            ["a".into(), "other/b".into(), "here/b".into()],
        );
        let file = |path: &str| Item {
            badge: None,
            text: "same display".into(),
            payload: Payload::File(path.into()),
            facts: Default::default(),
        };
        let [last, recent, unknown, current] = ["other/b", "a", "new/b", "here/b"].map(file);
        assert!(priors.standing(&last) > priors.standing(&recent));
        assert!(priors.standing(&recent) > priors.standing(&unknown));
        assert!(priors.standing(&unknown) > priors.standing(&current));
        assert_eq!(priors.bonus(&unknown), 0);
        assert!(priors.bonus(&last) > 0);
        assert_eq!(
            priors.open_file(&last),
            Some(OpenFile {
                last: true,
                dirty: true
            })
        );
        assert_eq!(
            priors.open_file(&current),
            Some(OpenFile {
                last: false,
                dirty: false
            })
        );
        assert_eq!(priors.open_file(&recent), None);
        assert_eq!(priors.open_file(&unknown), None);
    }
}
