//! What a pane's rows ask of the document beyond its text: collection and
//! review rows, the cmdline's named lines, the analysis a window paints
//! from, and the tab width a byte is laid out with. Every method is a pure
//! read of state the engine settled in preparation.

use std::sync::Arc;

use strop_core::id::DocumentId;

use crate::view::analysis::FrameAnalysis;
use crate::view::rows::collection::CollectionRowInfo;
use crate::view::rows::review::ReviewRow;
use crate::view::rows::status::StatusRail;

/// Collection rows, review rows and named lines.
pub trait RowFacts {
    /// What a collection's row `line` is; `None` off a collection.
    fn collection_row(&self, doc: DocumentId, line: usize) -> Option<CollectionRowInfo>;
    /// The source file's line number shown on a collection body row.
    fn collection_source_lineno(&self, doc: DocumentId, line: usize) -> Option<usize>;
    /// The collection's title.
    fn collection_title(&self, doc: DocumentId) -> Option<&str>;
    /// What row `line` of the review buffer is.
    fn review_row(&self, doc: DocumentId, line: usize) -> Option<&ReviewRow>;
    /// The same inset for caret, mouse and paint, including after a report
    /// has replaced the initial heading.
    fn review_rail(&self, doc: DocumentId, line: usize, available: usize) -> StatusRail {
        if let Some(ReviewRow::SearchLine(_)) = self.review_row(doc, line) {
            if let Some(ReviewRow::SearchHeading { rail, .. }) = self.review_row(doc, 0) {
                return rail.fit(available);
            }
        }
        StatusRail::default()
    }
    /// The lines (first, last) a range being typed on the command line
    /// names, when it parses.
    fn named_lines(&self) -> Option<(usize, usize)>;
}

/// Analysis and indentation.
pub trait AnalysisSource {
    /// The cached analysis of `doc`'s bytes `first..last`, for a window
    /// scrolled `left` cells and `width` cells wide.
    fn analysis(
        &self,
        doc: DocumentId,
        first: usize,
        last: usize,
        left: usize,
        width: usize,
    ) -> Option<Arc<FrameAnalysis>>;
    /// The tab width `byte` of `doc` is laid out with.
    fn tab_at(&self, doc: DocumentId, byte: usize) -> usize;
}

/// Answers nothing: a plain file's pane, or a hand-built one in a test.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRows;

impl RowFacts for NoRows {
    fn collection_row(&self, _: DocumentId, _: usize) -> Option<CollectionRowInfo> {
        None
    }
    fn collection_source_lineno(&self, _: DocumentId, _: usize) -> Option<usize> {
        None
    }
    fn collection_title(&self, _: DocumentId) -> Option<&str> {
        None
    }
    fn review_row(&self, _: DocumentId, _: usize) -> Option<&ReviewRow> {
        None
    }
    fn named_lines(&self) -> Option<(usize, usize)> {
        None
    }
}

impl AnalysisSource for NoRows {
    fn analysis(
        &self,
        _: DocumentId,
        _: usize,
        _: usize,
        _: usize,
        _: usize,
    ) -> Option<Arc<FrameAnalysis>> {
        None
    }
    fn tab_at(&self, _: DocumentId, _: usize) -> usize {
        4
    }
}
