//! One document's published diagnostics (0009), resolved to byte columns.

use strop_lsp::ResolvedDiag;

pub struct DocumentDiagnostics {
    pub revision: strop_core::id::BufferRevision,
    pub items: Vec<ResolvedDiag>,
}
