//! Transfer a current wire reply to a cancellable documentation read. The
//! server stamp stays live until the prepared content lands, not just until
//! the bytes arrive. Neither replay nor paint starts a highlighter.
use super::Editor;
use crate::editor::analysis::AnalysisEvent;
use crate::editor::documentation::{signature_end, DocumentationWorker, PreparedDocumentation};
use crate::editor::{trace, InputOwner};
use crate::effect::{Class, End, EngineJob, Scope};
use crate::view::{DocumentationView, UnderCard};
use std::sync::Arc;
use strop_core::worker::{Completion, Outcome, Ticket};
use strop_lsp::{protocol::HoverSource, ReplyContext};

pub(crate) struct HoverCard {
    pub page: String,
    pub under: Arc<UnderCard>,
}

pub(crate) type Pending = Ticket<ReplyContext>;
pub(crate) type Done = Completion<ReplyContext, Prepared>;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Prepared {
    page: String,
    content: PreparedDocumentation,
    signature_end: Option<usize>,
}

impl From<Prepared> for HoverCard {
    fn from(prepared: Prepared) -> Self {
        let PreparedDocumentation {
            text,
            spans,
            truncated,
        } = prepared.content;
        Self {
            page: prepared.page,
            under: Arc::new(UnderCard {
                content: DocumentationView {
                    text: text.to_string(),
                    spans,
                    truncated,
                },
                signature_end: prepared.signature_end.map(|end| end.min(text.len())),
            }),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fixture(queries: strop_syntax::Queries, page: String) -> Result<HoverCard, String> {
    let mut worker = DocumentationWorker::new(queries);
    let content = match worker.render(&page, true, strop_core::worker::WorkerId::new(1), || false) {
        Outcome::Success(content) => content,
        Outcome::Failed { failure, .. } => return Err(failure.message),
        Outcome::Cancelled(reason) => return Err(format!("hover fixture cancelled: {reason:?}")),
    };
    Ok(Prepared {
        signature_end: signature_end(&page),
        page,
        content,
    }
    .into())
}

pub(super) fn prepare(editor: &mut Editor, context: ReplyContext, source: HoverSource) {
    if !editor.lsp_reply_fresh(&context) || editor.lsp_state.preparing_hover.is_some() {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "lsp",
            "stale or duplicate hover reply",
        );
        return;
    }
    if source.page.is_empty() {
        editor.finish_lsp_reply(&context);
        return;
    }
    let scope = Scope::Revision(context.stamp.document, context.stamp.revision);
    let request = match editor.scheduler.issue(scope, Class::Read) {
        Ok(ticket) => ticket.id,
        Err(failure) => {
            editor.finish_lsp_reply(&context);
            editor.fail(failure.message);
            return;
        }
    };
    let ticket = Ticket {
        request,
        key: context,
    };
    editor.lsp_state.preparing_hover = Some(ticket.clone());
    let tx = editor.analysis.tx.clone();
    let queries = editor.analysis.queries.clone();
    let job = EngineJob::worker(
        "hover.prepare",
        &context,
        "strop-hover",
        move |outcome| {
            tx.deliver(AnalysisEvent::Hover(Box::new(Completion {
                ticket,
                outcome,
            })));
        },
        move |cancel| {
            let markup = source.markdown.as_deref();
            let mut worker = DocumentationWorker::new(queries);
            match worker.render(
                markup.unwrap_or(&source.page),
                markup.is_some(),
                request,
                || cancel.is_cancelled(),
            ) {
                Outcome::Success(content) => Outcome::Success(Prepared {
                    signature_end: markup.and_then(signature_end),
                    content,
                    page: source.page,
                }),
                Outcome::Cancelled(reason) => Outcome::Cancelled(reason),
                Outcome::Failed { failure, .. } => Outcome::Failed {
                    failure,
                    partial: None,
                },
            }
        },
    );
    editor.launch_engine_job(request, job);
}

pub(in crate::editor) fn deliver(editor: &mut Editor, done: Done) {
    let end = editor
        .scheduler
        .settle(done.ticket.request, &done.outcome, |scope| {
            scope.holds(|id| editor.world.docs.get(id).map(|d| d.buf().revision()))
        });
    if editor.lsp_state.preparing_hover.as_ref() != Some(&done.ticket) {
        return;
    }
    editor.lsp_state.preparing_hover = None;
    if !editor.finish_lsp_reply(&done.ticket.key)
        || end != Some(End::Finished)
        || !editor.view_is_live()
        || editor.input_owner() != InputOwner::Document
    {
        return;
    }
    match done.outcome {
        Outcome::Success(card) if !card.content.text.trim().is_empty() => {
            editor.lsp_state.hover_card = Some(card.into());
        }
        Outcome::Failed { failure, .. } => editor.fail(failure.message),
        Outcome::Success(_) | Outcome::Cancelled(_) => {}
    }
}
