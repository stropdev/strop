//! A persistent catalog: snapshots share structure instead of cloning a workspace
//! on every query. Leaf copies contain Arc handles, never filename/line strings.
use crate::Item;
use imbl::Vector;
use std::ops::Index;
use std::sync::Arc;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Catalog {
    items: Vector<Arc<Item>>,
    /// Local presentation revision: detects same-length result replacement
    /// without rescanning labels on every prepared frame.
    #[serde(skip)]
    revision: u64,
}
impl Catalog {
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn get(&self, index: usize) -> Option<&Item> {
        self.items.get(index).map(Arc::as_ref)
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Item> + DoubleEndedIterator {
        self.items.iter().map(Arc::as_ref)
    }
    /// The items in `range`, in order; each step is O(1) amortised.
    pub(crate) fn range(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = &Item> {
        self.items
            .focus()
            .narrow(range)
            .into_iter()
            .map(Arc::as_ref)
    }
    pub fn append(&mut self, items: Vec<Item>) {
        self.items.extend(items.into_iter().map(Arc::new));
        self.revision = self.revision.saturating_add(1);
    }
    pub(crate) fn push_front(&mut self, item: Item) {
        self.items.push_front(Arc::new(item));
        self.revision = self.revision.saturating_add(1);
    }
    pub(crate) fn pop_front(&mut self) -> Option<Arc<Item>> {
        let removed = self.items.pop_front();
        if removed.is_some() {
            self.revision = self.revision.saturating_add(1);
        }
        removed
    }
    /// Drop trailing items (0063 §2): the pinned tail re-seats by
    /// truncating itself off before source rows append behind it.
    pub(crate) fn truncate(&mut self, len: usize) {
        self.items.truncate(len);
        self.revision = self.revision.saturating_add(1);
    }

    /// Split at `index`, returning the tail; this catalog keeps the head.
    pub(crate) fn split_off(&mut self, index: usize) -> Self {
        self.revision = self.revision.saturating_add(1);
        Self {
            items: self.items.split_off(index),
            revision: self.revision,
        }
    }
}
impl From<Vec<Item>> for Catalog {
    fn from(items: Vec<Item>) -> Self {
        Self {
            items: items.into_iter().map(Arc::new).collect(),
            revision: 1,
        }
    }
}
impl Index<usize> for Catalog {
    type Output = Item;
    fn index(&self, index: usize) -> &Item {
        &self.items[index]
    }
}
