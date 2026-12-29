//! The editor answering a pane's row and analysis questions.

use std::sync::Arc;

use crate::view::analysis::FrameAnalysis;
use crate::view::rows::collection::CollectionRowInfo;
use crate::view::rows::review::ReviewRow;
use crate::view::source::{AnalysisSource, RowFacts};
use strop_core::id::DocumentId;

use crate::editor::Editor;

impl RowFacts for Editor {
    fn collection_row(&self, doc: DocumentId, line: usize) -> Option<CollectionRowInfo> {
        self.collection_row_info(doc, line)
            .or_else(|| crate::editor::excerpt::row_info(self, doc, line))
    }

    fn collection_source_lineno(&self, doc: DocumentId, line: usize) -> Option<usize> {
        Editor::collection_source_lineno(self, doc, line)
            .or_else(|| crate::editor::excerpt::source_lineno(self, doc, line))
            .flatten()
    }

    fn collection_title(&self, doc: DocumentId) -> Option<&str> {
        Editor::collection_title(self, doc)
    }

    fn review_row(&self, doc: DocumentId, line: usize) -> Option<&ReviewRow> {
        Editor::review_row(self, doc, line)
    }

    fn named_lines(&self) -> Option<(usize, usize)> {
        self.cmdline_range().and_then(Result::ok)
    }
}

impl AnalysisSource for Editor {
    fn analysis(
        &self,
        doc: DocumentId,
        first: usize,
        last: usize,
        left: usize,
        width: usize,
    ) -> Option<Arc<FrameAnalysis>> {
        self.document_analysis_cached(doc, first, last, left, width)
    }

    fn tab_at(&self, doc: DocumentId, byte: usize) -> usize {
        self.indentation_at(doc, byte).tab
    }
}
