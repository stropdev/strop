//! Bounded documentation preparation for completion and hover workers.
use ropey::Rope;
use std::sync::Arc;
use strop_core::id::BufferRevision;
use strop_core::worker::{CancelReason, FailureKind, Outcome, WorkerId};
use strop_syntax::{languages::LanguageId, Highlighter, Queries, Span};

mod markdown;
pub(crate) use markdown::signature_end;

const MAX_DOCUMENTATION_BYTES: usize = 8 * 1024;
const MAX_DOCUMENTATION_SPANS: usize = 4096;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PreparedDocumentation {
    pub text: Arc<str>,
    pub spans: Vec<Span>,
    pub truncated: bool,
}

pub(crate) struct DocumentationWorker {
    markdown: Option<Highlighter>,
    queries: Queries,
}

impl DocumentationWorker {
    pub(crate) fn new(queries: Queries) -> Self {
        Self {
            markdown: None,
            queries,
        }
    }

    pub(crate) fn render(
        &mut self,
        source: &str,
        markdown: bool,
        work: WorkerId,
        cancelled: impl Fn() -> bool,
    ) -> Outcome<PreparedDocumentation> {
        let (source, excess) = bounded(source);
        let mut truncated = !excess.is_empty();
        let mut spans = if markdown && !source.is_empty() {
            if self.markdown.is_none() {
                self.markdown = Highlighter::for_language(LanguageId::Markdown, &self.queries);
            }
            let Some(highlighter) = &mut self.markdown else {
                return Outcome::failed(
                    FailureKind::Unavailable,
                    "Markdown documentation grammar is unavailable",
                );
            };
            match highlighter.highlight_while(
                &Rope::from_str(source),
                BufferRevision::new(work.get()),
                0,
                source.len(),
                &cancelled,
            ) {
                Ok(spans) => spans,
                Err(strop_syntax::HighlightError::Cancelled) => {
                    return Outcome::Cancelled(CancelReason::Superseded)
                }
                Err(error) => {
                    return Outcome::failed(
                        FailureKind::Protocol,
                        format!("documentation highlighting failed: {error}"),
                    )
                }
            }
        } else {
            Vec::new()
        };
        if cancelled() {
            return Outcome::Cancelled(CancelReason::Superseded);
        }
        let source = if spans.len() > MAX_DOCUMENTATION_SPANS {
            spans.truncate(MAX_DOCUMENTATION_SPANS);
            truncated = true;
            let end = spans.last().map_or(0, |span| span.end);
            source.split_at(source.floor_char_boundary(end)).0
        } else {
            source
        };
        let text = if markdown {
            let projected = markdown::project(source, &mut spans);
            // A bullet can take more bytes than the list marker it replaces.
            let (text, excess) = bounded(&projected);
            if !excess.is_empty() {
                truncated = true;
                spans.retain_mut(|span| {
                    span.end = span.end.min(text.len());
                    span.start < span.end
                });
            }
            Arc::from(text)
        } else {
            Arc::from(source)
        };
        Outcome::Success(PreparedDocumentation {
            text,
            spans,
            truncated,
        })
    }
}

fn bounded(source: &str) -> (&str, &str) {
    source.split_at(source.floor_char_boundary(MAX_DOCUMENTATION_BYTES))
}

#[cfg(test)]
mod tests;
