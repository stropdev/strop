//! The engine's side of cell geometry: the picker layout it commits and the
//! gutter and caret-cell queries that need an `Editor`. The pure arithmetic
//! lives in `crate::view::geometry`.

use crate::view::geometry::{number_gutter, Gutter, BLAME_GUTTER_WIDTH, LIST_GUTTER};
use crate::view::source::RowFacts;
use crate::view::ViewGeometry;
use strop_core::id::{DisplayColumn, DocumentId};

use super::{Editor, PreparedPicker, Surface};

impl Editor {
    /// Commit the picker's layout at the admitted view boundary.
    pub(super) fn prepare_picker(&self, geometry: ViewGeometry) -> Option<PreparedPicker> {
        let glue = self.picker.active.as_ref()?;
        Some(crate::view::geometry::prepare_picker(
            &glue.picker,
            geometry,
        ))
    }
}

impl Editor {
    /// A buffer's gutter kind and its width in cells. Ordinary buffers
    /// size to the largest line number (a fixed 5-cell gutter misaligned
    /// the caret past line 999); a diff keeps its two-sided gutter.
    pub fn gutter(&self, doc: DocumentId) -> (Gutter, usize) {
        let buffer = self.doc(doc);
        // help has no line numbers (0112 decision 9)
        if buffer.help_page().is_some() {
            return (Gutter::List, LIST_GUTTER);
        }
        if matches!(
            self.review_row(doc, 0),
            Some(crate::editor::ReviewRow::SearchHeading { .. })
        ) {
            return (Gutter::Review, LIST_GUTTER);
        }
        match buffer.surface_payload() {
            Some(Surface::Diff { hunks, .. }) => (Gutter::Pair, hunks.gutter_width()),
            Some(
                Surface::Status { .. } | Surface::CommitLog { .. } | Surface::ChangedFiles { .. },
            ) => (Gutter::List, LIST_GUTTER),
            None => match self.collection_largest_source_line(doc) {
                Some(largest) => (Gutter::Source, number_gutter(largest)),
                None => (
                    Gutter::Lines,
                    number_gutter(buffer.buf().last_content_line() + 1),
                ),
            },
        }
    }

    /// The number gutter's width for a pane's buffer (see [`Self::gutter`]).
    pub(crate) fn number_gutter_width(&self, doc: DocumentId) -> usize {
        self.gutter(doc).1
    }

    /// Fixed inset on every row: blame column + the surface's gutter.
    pub fn left_inset(&self, buffer: DocumentId) -> usize {
        let mut inset = self.number_gutter_width(buffer);
        if self.blame_gutter_for(buffer).is_some() {
            inset += BLAME_GUTTER_WIDTH;
        }
        inset
    }

    /// The inset for one row of the pane's text budget (no scrollbar).
    /// Expanded status and replacement diff lines share the two-sided rail.
    pub fn row_inset(&self, doc: DocumentId, line: usize, budget: usize) -> usize {
        let fixed = self.left_inset(doc);
        match self.doc(doc).surface_payload() {
            Some(Surface::Status { view, .. }) => {
                fixed.saturating_add(view.rail(line, budget.saturating_sub(fixed)).width())
            }
            None => fixed.saturating_add(
                self.review_rail(doc, line, budget.saturating_sub(fixed))
                    .width(),
            ),
            _ => fixed,
        }
    }

    /// The text cell `byte` shows on, with its document's tab width: the
    /// one byte-to-cell step the caret, a pane's cursor cell and the
    /// horizontal reveal share. `None` while its line's layout is cold.
    pub(crate) fn text_cell(&self, doc: DocumentId, byte: usize) -> Option<DisplayColumn> {
        self.world
            .docs
            .get(doc)?
            .buf()
            .try_cell_col_with_tab(byte, self.indentation_at(doc, byte).tab)
    }

    /// The single byte-to-screen conversion (mouse RFC): the byte's text
    /// cell projected through the horizontal `origin` by the proved `clip`
    /// and moved right past the gutter, as a column of the pane. `None`
    /// outside the pane's text budget or while the layout is
    /// cold. A click on that column lands back on the byte's glyph
    /// (`cell_at_clip`).
    pub(crate) fn screen_column(
        &self,
        doc: DocumentId,
        byte: usize,
        origin: DisplayColumn,
        line: usize,
        budget: usize,
    ) -> Option<usize> {
        let inset = self.row_inset(doc, line, budget);
        let columns = budget.checked_sub(inset)?;
        let cell = self.text_cell(doc, byte)?;
        let visible = strop_kernel::viewport::clip(cell.get(), 1, origin.get(), columns)?;
        Some(inset + visible.x)
    }
}
