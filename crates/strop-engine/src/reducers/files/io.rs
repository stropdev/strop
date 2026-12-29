//! Pure file-open intent & destination types owned by the files reducer (`#501`).

use strop_core::id::{BufferRevision, ByteColumn, DocumentId, LineIndex};
use strop_core::worker::WorkerId;

use crate::world::jumps::JumpRequest;
use crate::world::search::ReplacementHit;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenIntent {
    Switch {
        readonly: bool,
    },
    Split {
        vertical: bool,
    },
    /// A new tab page after the current one (`:tabnew file`, plan 0113).
    Tab,
    AtLine {
        line: LineIndex,
        #[serde(default)]
        readonly: bool,
    },
    Refresh,
    Browse,
    DirectoryParent {
        child: strop_core::workspace::ResourceLocation,
    },
    RemoteDestination,
    Grep {
        line: LineIndex,
        column: ByteColumn,
    },
    /// Coordinates remain in the original producer's units until the actual
    /// target buffer is available. An unversioned semantic row is never
    /// reusable declaration evidence.
    Symbol {
        query: Option<u64>,
        buffer: Option<(DocumentId, BufferRevision)>,
        name: String,
        location: strop_core::workspace::ResourceLocation,
        line: LineIndex,
        column: strop_picker::SymbolColumn,
    },
    SearchHit(ReplacementHit),
    Jump(JumpRequest),
    LspLocation {
        context: strop_lsp::ReplyContext,
        position: strop_lsp::ServerPosition,
    },
    /// Open without focus (0044 v2): collection builds load sources in
    /// the background; the picker keeps focus and focus never moves.
    CollectionSource {
        owner: WorkerId,
    },
}

impl OpenIntent {
    pub(crate) fn requires_file(&self) -> bool {
        matches!(
            self,
            Self::AtLine { .. }
                | Self::Grep { .. }
                | Self::SearchHit(_)
                | Self::Jump(_)
                | Self::LspLocation { .. }
                | Self::Symbol { .. }
        )
    }
}

/// Where a picker result lands, independent of its source coordinate system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenDestination {
    Current,
    Right,
    Below,
}
