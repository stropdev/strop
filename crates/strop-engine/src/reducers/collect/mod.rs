//! Collection & review reducer state and pure action types (`#501`, RFC D3, `#1180`).

pub(crate) mod excerpt_set;

/// Who produced a multi-edit change plan — provenance for the receipt and message.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ChangeProducer {
    Format,
    Rename,
    /// `workspace/willRenameFiles` preparation edits (0054 §12).
    FileRename,
    CodeAction,
    /// A global replace accepted from the picker review (0051 §6 R04).
    Replace,
}

impl ChangeProducer {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Format => "format",
            Self::Rename => "rename",
            Self::FileRename => "file rename",
            Self::CodeAction => "code action",
            Self::Replace => "replace",
        }
    }
}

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
