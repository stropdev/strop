//! Tab page data model (`#501`, RFC D3 `World`, plans/0113).

use strop_core::id::DocumentId;

use crate::world::panes::{Layout, Pane};

/// A tab page that is not on screen: its window tree, its panes in
/// reading order, and the pane that has the focus when it comes back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct TabPage {
    pub layout: Layout,
    pub panes: Vec<Pane>,
    pub active_pane: usize,
    /// The focus epoch when it was left; `g<Tab>` looks for one stamp.
    #[serde(skip)]
    pub left: u64,
}

impl TabPage {
    pub(crate) fn well_formed(&self) -> bool {
        self.layout.well_formed()
            && self.layout.leaves() == self.panes.len()
            && self.active_pane < self.panes.len()
    }
}

/// The window trees: the current tab page's, and the tab pages other than
/// the current one. In tab order the current one stands at `current`,
/// between `parked[current - 1]` and `parked[current]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Tabs {
    /// The current tab page's window tree: leaf `k` is `Editor.panes[k]`
    /// (plans/0104).
    pub layout: Layout,
    pub(crate) parked: Vec<TabPage>,
    pub(crate) current: usize,
    /// The stamp of the tab page left most recently; `None` once it closed.
    #[serde(skip)]
    pub(crate) previous: Option<u64>,
}

impl Tabs {
    /// Tab pages, the current one included.
    pub(crate) fn count(&self) -> usize {
        self.parked.len() + 1
    }

    /// Every parked pane, for the sites that follow a document.
    pub(crate) fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.parked.iter().flat_map(|page| page.panes.iter())
    }

    /// Every parked pane, mutably: the only way to a parked pane.
    pub(crate) fn panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.parked
            .iter_mut()
            .flat_map(|page| page.panes.iter_mut())
    }

    /// The parked page at tab-order `index` (never the current one).
    pub(crate) fn parked_at(&self, index: usize) -> Option<&TabPage> {
        match index {
            index if index < self.current => self.parked.get(index),
            index if index > self.current => self.parked.get(index - 1),
            _ => None,
        }
    }

    /// Each tab page's window tree, in tab order.
    pub(crate) fn layouts(&self) -> impl Iterator<Item = &Layout> {
        let (before, after) = self.parked.split_at(self.current);
        before
            .iter()
            .map(|page| &page.layout)
            .chain(std::iter::once(&self.layout))
            .chain(after.iter().map(|page| &page.layout))
    }

    /// Invariants 1 and 2 of plans/0113 §4.
    pub(crate) fn well_formed(&self) -> bool {
        self.current <= self.parked.len() && self.parked.iter().all(TabPage::well_formed)
    }
}

/// What the tab line says about one tab page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TabSummary {
    /// What its current pane shows.
    pub document: DocumentId,
    /// How many panes it holds.
    pub panes: usize,
    /// A pane in it shows a buffer with unsaved changes.
    pub unsaved: bool,
}
