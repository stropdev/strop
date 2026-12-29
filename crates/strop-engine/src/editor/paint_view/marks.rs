//! The editor answering a row's per-line questions.

use crate::view::hunks::Sign;
use crate::view::marks::LineMarks;
use crate::view::rows::diagnostics::DiagnosticSeverity;
use strop_core::id::DocumentId;

use crate::editor::Editor;
use crate::world::CursorDiagnostic;

fn severity(severity: strop_lsp::Severity) -> DiagnosticSeverity {
    match severity {
        strop_lsp::Severity::Error => DiagnosticSeverity::Error,
        strop_lsp::Severity::Warning => DiagnosticSeverity::Warning,
        strop_lsp::Severity::Information => DiagnosticSeverity::Information,
        strop_lsp::Severity::Hint => DiagnosticSeverity::Hint,
    }
}

impl LineMarks for Editor {
    fn severity(&self, doc: DocumentId, line: usize) -> Option<DiagnosticSeverity> {
        self.diag_severity_at(doc, line).map(severity)
    }

    fn inline_diagnostic(
        &self,
        doc: DocumentId,
        line: usize,
    ) -> Option<(DiagnosticSeverity, &str)> {
        let CursorDiagnostic::Inline {
            line: row,
            severity: found,
            note,
        } = self.view.cursor_diagnostic.as_ref()?
        else {
            return None;
        };
        (doc == self.current() && line == row.saturating_add(1))
            .then_some((severity(*found), note.as_str()))
    }

    fn sign(&self, doc: DocumentId, line: usize) -> Option<Sign> {
        (doc == self.current())
            .then(|| self.sign_at(line))
            .flatten()
    }

    fn staged(&self, doc: DocumentId, line: usize) -> bool {
        doc == self.current() && self.sign_at_staged(line)
    }
}
