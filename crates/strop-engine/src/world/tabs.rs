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

/// Every window there is: the current tab page's panes and focus, and
/// `tabs` with its tree and the parked pages. The current page is leaving
/// or arriving as one piece.
#[derive(Debug)]
pub(crate) struct Windows {
    /// The current tab page's panes, in reading order.
    pub panes: Vec<Pane>,
    pub active_pane: usize,
    pub tabs: Tabs,
}

impl Windows {
    pub(crate) fn new(pane: Pane) -> Self {
        Self {
            panes: vec![pane],
            active_pane: 0,
            tabs: Tabs::default(),
        }
    }

    pub(crate) fn focused(&self) -> &Pane {
        &self.panes[self.active_pane]
    }

    pub(crate) fn focused_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.active_pane]
    }

    /// Every page's tree matches its panes and focuses one of them.
    pub(crate) fn well_formed(&self) -> bool {
        self.tabs.well_formed()
            && self.tabs.layout.well_formed()
            && self.tabs.layout.leaves() == self.panes.len()
            && self.active_pane < self.panes.len()
    }

    /// The current tab page leaves the screen, stamped `left`.
    pub(crate) fn park(&mut self, left: u64) -> TabPage {
        TabPage {
            layout: std::mem::take(&mut self.tabs.layout),
            panes: std::mem::take(&mut self.panes),
            active_pane: std::mem::take(&mut self.active_pane),
            left,
        }
    }

    /// A parked page becomes the current one.
    pub(crate) fn show(&mut self, page: TabPage) {
        self.tabs.layout = page.layout;
        self.panes = page.panes;
        self.active_pane = page.active_pane;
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
