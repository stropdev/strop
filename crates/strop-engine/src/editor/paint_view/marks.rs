//! The editor answering a row's per-line questions.

use strop_core::id::DocumentId;
use strop_paint::hunks::Sign;
use strop_paint::marks::LineMarks;
use strop_paint::rows::diagnostics::DiagnosticSeverity;

use crate::editor::Editor;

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

    fn message(&self, doc: DocumentId, line: usize) -> Option<(DiagnosticSeverity, &str)> {
        self.diag_message_at(doc, line)
            .map(|(found, message)| (severity(found), message))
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
