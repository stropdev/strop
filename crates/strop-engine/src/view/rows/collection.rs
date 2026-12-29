//! The typed rows of a collection buffer (0049 §6) and what the renderer
//! needs per row.

/// What a collection view row IS (0049 §6): the renderer styles chrome
/// from this — never by parsing row text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionRow {
    /// What was collected and how much.
    Title,
    /// The one empty row under the title and between two files' blocks.
    Blank,
    /// A file's heading (its text is the path); carries the excerpt index
    /// it precedes.
    Heading(usize),
    /// A unified `ExcerptSet` file seam header (`[x] path  · N hunks` / `[ ] path  · skipped`, `#1194`).
    ExcerptSeam {
        included: bool,
    },
    /// An omitted-lines gap between two excerpts of one file.
    Gap,
    Body,
}

/// What the renderer needs per collection row (0049 §6).
pub struct CollectionRowInfo {
    pub kind: CollectionRow,
    /// Body rows: (source document, source byte start, source byte end).
    pub source: Option<(strop_core::id::DocumentId, usize, usize)>,
    /// Query hit spans within the row, in SOURCE bytes (0050 §7).
    pub source_matches: Vec<(usize, usize)>,
    /// The caret sits inside this row's block (the heading's focus).
    pub block_active: bool,
    /// Heading rows: the hits in that file.
    pub hits: usize,
    pub source_dirty: bool,
    pub source_readonly: bool,
}
