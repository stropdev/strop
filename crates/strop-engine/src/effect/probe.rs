//! The scheduler's count of the jobs the reducer admitted.

/// Worker-ticket admissions since startup (AR01 evidence): a repaint
/// without an engine/view change moves none of these counters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AdmissionProbe {
    /// Hunk diff jobs admitted by [`Editor::refresh_hunks`].
    pub hunks: usize,
    /// Viewport/preview analysis tickets (syntax, guides, search).
    pub analysis: usize,
    /// Picker preview bounded reads.
    pub previews: usize,
    /// Matching-delimiter scans.
    pub pairs: usize,
    /// Grammar-resolution jobs: work too large for the input path.
    pub resolutions: usize,
}
