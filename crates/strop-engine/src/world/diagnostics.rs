//! Per-document diagnostic store (0009, #501): gutter signs, modeline
//! counts, and insert-mode freeze state, independent of `Editor`.

use std::collections::HashMap;

use strop_core::id::{BufferRevision, DocumentId};
use strop_lsp::{ResolvedDiag, Severity};

use super::Mode;

/// Only the fitted note needs storage. The echo borrows the original
/// message from the diagnostic set that preparation just selected from.
pub(crate) enum CursorDiagnostic {
    Inline {
        line: usize,
        severity: Severity,
        note: String,
    },
    Echo {
        index: usize,
    },
}

pub struct DocumentDiagnostics {
    pub revision: BufferRevision,
    pub items: Vec<ResolvedDiag>,
}

/// Per-document live and insert-frozen diagnostics.
#[derive(Default)]
pub(crate) struct DiagnosticsState {
    live: HashMap<DocumentId, DocumentDiagnostics>,
    pending: HashMap<DocumentId, DocumentDiagnostics>,
}

impl DiagnosticsState {
    /// Publish one diagnostic set for a document (0009 insert-mode freeze).
    pub(crate) fn record(
        &mut self,
        mode: Mode,
        current: DocumentId,
        document: DocumentId,
        set: DocumentDiagnostics,
    ) {
        if matches!(mode, Mode::Insert) && document == current {
            self.pending.insert(document, set);
        } else {
            self.pending.remove(&document);
            self.live.insert(document, set);
        }
    }

    /// InsertLeave: apply the stashed publish if it still matches `revision`.
    pub(crate) fn apply_pending(&mut self, current: DocumentId, revision: Option<BufferRevision>) {
        let Some(set) = self.pending.remove(&current) else {
            return;
        };
        if revision == Some(set.revision) {
            self.live.insert(current, set);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert(&mut self, document: DocumentId, set: DocumentDiagnostics) {
        self.live.insert(document, set);
    }

    pub(crate) fn remove(&mut self, document: DocumentId) {
        self.live.remove(&document);
        self.pending.remove(&document);
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &DocumentId> {
        self.live.keys()
    }

    #[cfg(test)]
    pub(crate) fn has_live(&self, document: DocumentId) -> bool {
        self.live.contains_key(&document)
    }

    #[cfg(test)]
    pub(crate) fn has_pending(&self, document: DocumentId) -> bool {
        self.pending.contains_key(&document)
    }

    /// Cached diagnostics matching the document's current revision.
    pub(crate) fn for_doc(
        &self,
        document: DocumentId,
        revision: Option<BufferRevision>,
    ) -> Option<&[ResolvedDiag]> {
        let cached = self.live.get(&document)?;
        (revision == Some(cached.revision)).then_some(cached.items.as_slice())
    }

    /// (errors, warnings) on the buffer — the modeline's diag chips.
    pub(crate) fn counts(
        &self,
        document: DocumentId,
        revision: Option<BufferRevision>,
    ) -> (usize, usize) {
        let mut errors = 0;
        let mut warnings = 0;
        for diag in self.for_doc(document, revision).into_iter().flatten() {
            match diag.severity {
                Severity::Error => errors += 1,
                Severity::Warning => warnings += 1,
                _ => {}
            }
        }
        (errors, warnings)
    }

    /// Worst diagnostic severity for a 1-based line of `document`.
    pub(crate) fn severity_at(
        &self,
        document: DocumentId,
        revision: Option<BufferRevision>,
        line_1based: usize,
    ) -> Option<Severity> {
        let diags = self.for_doc(document, revision)?;
        let mut best: Option<Severity> = None;
        for diag in diags {
            if diag.line.get() + 1 == line_1based {
                best = Some(best.map_or(diag.severity, |b: Severity| b.min(diag.severity)));
            }
        }
        best
    }

    /// Paint-model diagnostics for `document` at `revision`.
    pub(crate) fn paint(
        &self,
        document: DocumentId,
        revision: Option<BufferRevision>,
    ) -> Vec<crate::view::rows::diagnostics::Diagnostic> {
        self.for_doc(document, revision)
            .map_or_else(Vec::new, |items| {
                items.iter().map(paint_diagnostic).collect()
            })
    }
}

/// One LSP diagnostic as the paint model spells it.
fn paint_diagnostic(diag: &ResolvedDiag) -> crate::view::rows::diagnostics::Diagnostic {
    use crate::view::rows::diagnostics::{Diagnostic, DiagnosticSeverity};
    Diagnostic {
        line: diag.line,
        col: diag.col,
        end_line: diag.end_line,
        end_col: diag.end_col,
        severity: match diag.severity {
            Severity::Error => DiagnosticSeverity::Error,
            Severity::Warning => DiagnosticSeverity::Warning,
            Severity::Information => DiagnosticSeverity::Information,
            Severity::Hint => DiagnosticSeverity::Hint,
        },
        message: diag.message.clone(),
    }
}
