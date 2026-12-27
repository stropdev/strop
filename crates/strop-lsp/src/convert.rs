//! LSP-type → strop-type conversions (hover source, diagnostics):
//! pure functions over async_lsp::lsp_types.

use async_lsp::lsp_types::{
    Diagnostic, Hover, HoverContents, LanguageString, MarkedString, MarkupKind,
};
use strop_core::id::LineIndex;

use crate::protocol::{Diag, HoverSource, ServerColumn, Severity};

impl From<Hover> for HoverSource {
    fn from(hover: Hover) -> Self {
        let source = match hover.contents {
            HoverContents::Markup(markup) => Self {
                markdown: (markup.kind == MarkupKind::Markdown).then(|| markup.value.clone()),
                page: markup.value,
            },
            HoverContents::Scalar(part) => marked_source(std::slice::from_ref(&part)),
            HoverContents::Array(parts) => marked_source(&parts),
        };
        if source.page.trim().is_empty() {
            Self::default()
        } else {
            source
        }
    }
}

/// A legacy MarkedString is Markdown unless it explicitly carries code.
fn marked_source(parts: &[MarkedString]) -> HoverSource {
    let mut page = String::new();
    let mut markdown = String::new();
    for (index, part) in parts.iter().enumerate() {
        if index != 0 {
            page.push('\n');
            markdown.push('\n');
        }
        match part {
            MarkedString::String(text) => {
                page.push_str(text);
                markdown.push_str(text);
            }
            MarkedString::LanguageString(code) => {
                page.push_str(&code.value);
                push_fenced(&mut markdown, code);
            }
        }
    }
    HoverSource {
        page,
        markdown: Some(markdown),
    }
}

fn push_fenced(markdown: &mut String, code: &LanguageString) {
    // A fence longer than any run in the value cannot be closed by the code.
    let longest = code
        .value
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.saturating_add(1).max(3));
    markdown.push_str(&fence);
    // Keep language IDs, not arbitrary server-provided Markdown info strings.
    if code
        .language
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '.' | '-' | '_'))
    {
        markdown.push_str(&code.language);
    }
    markdown.push('\n');
    markdown.push_str(&code.value);
    if !code.value.ends_with('\n') {
        markdown.push('\n');
    }
    markdown.push_str(&fence);
}

/// LSP diagnostic → wire-domain `Diag` (server columns; the editor
/// resolves them through the rope at receipt).
pub fn diag_from_lsp(d: &Diagnostic) -> Diag {
    Diag {
        line: LineIndex::new(d.range.start.line as usize),
        col: ServerColumn::new(d.range.start.character as usize),
        end_line: LineIndex::new(d.range.end.line as usize),
        end_col: ServerColumn::new(d.range.end.character as usize),
        severity: d
            .severity
            .map(|s| match s {
                async_lsp::lsp_types::DiagnosticSeverity::ERROR => Severity::Error,
                async_lsp::lsp_types::DiagnosticSeverity::WARNING => Severity::Warning,
                async_lsp::lsp_types::DiagnosticSeverity::INFORMATION => Severity::Information,
                _ => Severity::Hint,
            })
            .unwrap_or(Severity::Information),
        message: d.message.clone(),
    }
}
