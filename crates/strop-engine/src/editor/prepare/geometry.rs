//! The engine's side of cell geometry: the picker layout it commits and the
//! gutter and caret-cell queries that need an `Editor`. The pure arithmetic
//! lives in `strop_paint::geometry`.

use strop_core::id::{DisplayColumn, DocumentId};
use strop_paint::geometry::{number_gutter, Gutter, BLAME_GUTTER_WIDTH, LIST_GUTTER};
use strop_paint::ViewGeometry;

use super::{Editor, PreparedPicker, Surface};

impl Editor {
    /// Commit the picker's layout at the admitted view boundary.
    pub(super) fn prepare_picker(&self, geometry: ViewGeometry) -> Option<PreparedPicker> {
        let glue = self.picker.as_ref()?;
        Some(strop_paint::geometry::prepare_picker(
            glue.id.0,
            &glue.picker,
            self.prepared.picker.as_ref(),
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
        match buffer.surface_payload() {
            Some(Surface::Diff { hunks, .. }) => (Gutter::Pair, hunks.gutter_width()),
            Some(
                Surface::Status { .. } | Surface::CommitLog { .. } | Surface::ChangedFiles { .. },
            ) => (Gutter::List, LIST_GUTTER),
            None => match self.collection_largest_source_line(doc) {
                Some(largest) => (Gutter::Source, number_gutter(largest)),
                None => (
                    Gutter::Lines,
                    number_gutter(buffer.buf.last_content_line() + 1),
                ),
            },
        }
    }

    /// The number gutter's width for a pane's buffer (see [`Self::gutter`]).
    pub fn number_gutter_width(&self, doc: DocumentId) -> usize {
        self.gutter(doc).1
    }

    /// Total left inset before a pane's content: file sidebar + blame
    /// column + the surface's number gutter. Cursor placement and the
    /// inactive-pane caret both derive from here — one composition, no
    /// per-surface drift. The sidebar contributes exactly what its
    /// emission draws (`Sidebar::outer_width`), so the caret and the tree
    /// can never disagree (0032 §3).
    pub fn left_inset(&self, buffer: DocumentId) -> usize {
        let surface = self.document(buffer).and_then(|d| d.surface_payload());
        let mut inset = self.number_gutter_width(buffer);
        if self.blame_gutter_for(buffer).is_some() {
            inset += BLAME_GUTTER_WIDTH;
        }
        if let Some(Surface::Diff {
            commit: Some(cf), ..
        }) = surface
        {
            inset += cf.files.sidebar().outer_width();
        }
        inset
    }

    /// The text cell `byte` shows on, with its document's tab width: the
    /// one byte-to-cell step the caret, a pane's cursor cell and the
    /// horizontal reveal share. `None` while its line's layout is cold.
    pub fn text_cell(&self, doc: DocumentId, byte: usize) -> Option<DisplayColumn> {
        self.docs
            .get(doc)?
            .buf
            .try_cell_col_with_tab(byte, self.indentation_at(doc, byte).tab)
    }

    /// The single byte-to-screen conversion (mouse RFC): the byte's text
    /// cell projected through the horizontal `origin` by the proved `clip`
    /// and moved right past the gutter, as a column of the pane. `None`
    /// outside the pane's `columns` text columns or while the layout is
    /// cold. A click on that column lands back on the byte's glyph
    /// (`cell_at_clip`).
    pub fn screen_column(
        &self,
        doc: DocumentId,
        byte: usize,
        origin: DisplayColumn,
        columns: usize,
    ) -> Option<usize> {
        let cell = self.text_cell(doc, byte)?;
        let visible = strop_kernel::viewport::clip(cell.get(), 1, origin.get(), columns)?;
        Some(self.left_inset(doc) + visible.x)
    }
}
