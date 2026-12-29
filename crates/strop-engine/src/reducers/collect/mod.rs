//! Collection & review reducer state and pure action types (`#501`, RFC D3).

/// What a review in view offers; the keys do the same (`Enter`, `u`, `q`).
#[derive(Clone, Copy)]
pub(crate) enum ReviewAction {
    Apply,
    Revert,
    Cancel,
}

impl ReviewAction {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Apply => "Apply and write the files",
            Self::Revert => "Revert the buffers and the files",
            Self::Cancel => "Cancel this review",
        }
    }
}
