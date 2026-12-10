//! The analysis a frame paints from: syntax spans, indent guides, search
//! hits and prepared line layouts for one viewport window, immutable and
//! revision-matched. The engine's analysis actor produces it; the
//! presentation reads it through the pane's analysis source.

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FrameAnalysis {
    pub spans: Vec<strop_syntax::Span>,
    pub guides: strop_syntax::GuideFrame,
    pub search: Option<Result<SearchSummary, String>>,
    pub layouts: Vec<strop_core::layout::PreparedLineLayout>,
    /// The tree the spans came from, published for structural indent
    /// (#309). Native state, never on the tape: lookups on it are recorded
    /// as their results.
    #[serde(skip)]
    pub tree: Option<strop_syntax::SyntaxTree>,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchSummary {
    pub count: usize,
    pub hits: Vec<strop_grammar::SearchMatch>,
    /// One-based global match numbers, aligned with `hits`.
    #[serde(default)]
    pub ordinals: Vec<usize>,
}
