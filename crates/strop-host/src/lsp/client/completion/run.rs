use super::registry::{stopped_outcome, Control, Disposition, Reservation};
use super::{CompletionClient, Environment};
use crate::lsp::client::outbound::Method;
use async_lsp::lsp_types as lt;
use serde_json::Value;
use std::future::{poll_fn, Future};
use std::pin::{pin, Pin};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use strop_core::worker::{CancelReason, FailureKind, Outcome};
use strop_lsp::completion::{
    CompletionCall, CompletionDecodeError, CompletionFilter, CompletionItem, CompletionResult,
    CompletionTrigger, PendingCompletion,
};
use strop_lsp::{RequestStamp, ServerColumn};
use tokio::sync::oneshot;
use tokio::time::Sleep;

const DEADLINE: Duration = Duration::from_secs(2);

enum QueryRequest {}
impl lt::request::Request for QueryRequest {
    type Params = lt::CompletionParams;
    type Result = Value;
    const METHOD: &'static str = "textDocument/completion";
}
enum ResolveRequest {}
impl lt::request::Request for ResolveRequest {
    type Params = Arc<CompletionItem>;
    type Result = Value;
    const METHOD: &'static str = "completionItem/resolve";
}

/// The one reply a completion request owes its registry slot. Every path
/// through [`request`] finishes it; the drop answers only for a task the
/// runtime aborted.
#[tauten::must_finish]
struct RequestOwner(Option<(Arc<CompletionClient>, RequestStamp)>);
impl RequestOwner {
    fn finish(mut self, outcome: Outcome<CompletionResult>) {
        self.settle(outcome);
        // Emptied by `settle`: forgetting it leaks nothing.
        core::mem::forget(self);
    }

    fn settle(&mut self, outcome: Outcome<CompletionResult>) {
        if let Some((client, stamp)) = self.0.take() {
            client.environment.queue.cancel_completion(stamp);
            client.environment.outbound.forget_request(stamp);
            client.registry.finish(stamp, outcome);
        }
    }
}
impl Drop for RequestOwner {
    fn drop(&mut self) {
        self.settle(Outcome::failed(
            FailureKind::Disconnected,
            "completion task stopped with its language-service connection",
        ));
    }
}

pub(super) async fn request(
    client: Arc<CompletionClient>,
    pending: PendingCompletion,
    reservation: Reservation,
) {
    let owner = RequestOwner(Some((client.clone(), pending.stamp)));
    let control = reservation.control;
    let mut deadline = pin!(tokio::time::sleep(DEADLINE));
    let outcome = if started(&control, reservation.start, deadline.as_mut()).await {
        let env = &client.environment;
        if env.caps.supports(pending.input.kind) {
            answer(&client, &pending, &control, deadline).await
        } else {
            Err(Outcome::failed(
                FailureKind::Unavailable,
                "completion method is not supported by this language server",
            ))
        }
    } else {
        Err(stopped_outcome(control.disposition()).unwrap_or_else(|| {
            Outcome::failed(FailureKind::Disconnected, "completion queue closed")
        }))
    };
    owner.finish(outcome.map_or_else(|stopped| stopped, Outcome::Success));
}

/// Wait for this request's turn; false once it was cancelled, expired or its queue closed.
async fn started(
    control: &Control,
    start: oneshot::Receiver<()>,
    mut deadline: Pin<&mut Sleep>,
) -> bool {
    let mut start = pin!(start);
    poll_fn(|context| {
        if control.poll(context) != Disposition::Active {
            return Poll::Ready(false);
        }
        if deadline.as_mut().poll(context).is_ready() {
            control.expire();
            return Poll::Ready(false);
        }
        match start.as_mut().poll(context) {
            Poll::Ready(Ok(())) => Poll::Ready(true),
            Poll::Ready(Err(_)) => {
                control.cancel(CancelReason::OwnerClosed);
                Poll::Ready(false)
            }
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

/// Ask the server and decode what it says; `Err` is how the request ended without an answer.
async fn answer(
    client: &CompletionClient,
    pending: &PendingCompletion,
    control: &Control,
    mut deadline: Pin<&mut Sleep>,
) -> Result<CompletionResult, Outcome<CompletionResult>> {
    let (trigger, prefix_start) = match &pending.call {
        CompletionCall::Query {
            trigger,
            prefix_start,
        } => (trigger, *prefix_start),
        CompletionCall::Resolve { item } => {
            let value = exchange::<ResolveRequest>(
                client,
                pending,
                control,
                deadline,
                Method::Resolve,
                item.clone(),
            )
            .await?;
            stopped_outcome(control.disposition()).map_or(Ok(()), Err)?;
            return strop_lsp::completion::decode_resolved(value, item)
                .map(CompletionResult::Resolved)
                .map_err(|error| Outcome::failed(FailureKind::Protocol, error.to_string()));
        }
    };
    let env = &client.environment;
    let encoding = env.caps.encoding();
    let position = super::super::api::request_position(&env.workspace, encoding, &pending.input)
        .map_err(|reason| Outcome::failed(FailureKind::InvalidInput, reason))?;
    let server_caret = ServerColumn::new(position.position.character as usize);
    let value = exchange::<QueryRequest>(
        client,
        pending,
        control,
        deadline.as_mut(),
        Method::Completion,
        query(position, trigger),
    )
    .await?;
    stopped_outcome(control.disposition()).map_or(Ok(()), Err)?;
    CompletionFilter::new(&pending.input, prefix_start, server_caret, encoding)
        .and_then(|filter| {
            strop_lsp::completion::decode_list(value, &filter, || {
                if tokio::time::Instant::now() >= deadline.deadline() {
                    control.expire();
                }
                control.disposition() != Disposition::Active
            })
        })
        .map(CompletionResult::List)
        .map_err(|error| match error {
            CompletionDecodeError::Cancelled => stopped_outcome(control.disposition())
                .unwrap_or(Outcome::Cancelled(CancelReason::Superseded)),
            error => Outcome::failed(FailureKind::Protocol, error.to_string()),
        })
}

fn query(
    position: lt::TextDocumentPositionParams,
    trigger: &CompletionTrigger,
) -> lt::CompletionParams {
    let (trigger_kind, trigger_character) = match trigger {
        CompletionTrigger::Invoked => (lt::CompletionTriggerKind::INVOKED, None),
        CompletionTrigger::Character(character) => (
            lt::CompletionTriggerKind::TRIGGER_CHARACTER,
            Some(character.to_string()),
        ),
        CompletionTrigger::Incomplete => (
            lt::CompletionTriggerKind::TRIGGER_FOR_INCOMPLETE_COMPLETIONS,
            None,
        ),
    };
    lt::CompletionParams {
        text_document_position: position,
        work_done_progress_params: Default::default(),
        partial_result_params: Default::default(),
        context: Some(lt::CompletionContext {
            trigger_kind,
            trigger_character,
        }),
    }
}

enum Transmission {
    Unsent,
    AwaitingIdentity(oneshot::Receiver<async_lsp::RequestId>),
    Identified(async_lsp::RequestId),
    CancellationSent,
}

impl Transmission {
    /// Learn the identity the transport gave the request, once it has one.
    fn identify(&mut self, context: &mut Context<'_>) -> Result<(), Outcome<CompletionResult>> {
        let Self::AwaitingIdentity(identity) = self else {
            return Ok(());
        };
        match Pin::new(identity).poll(context) {
            Poll::Ready(Ok(identity)) => *self = Self::Identified(identity),
            Poll::Ready(Err(_)) => {
                return Err(Outcome::failed(
                    FailureKind::Disconnected,
                    "completion frame identity closed with the transport",
                ))
            }
            Poll::Pending => {}
        }
        Ok(())
    }

    /// Tell the server, once, that nobody waits for the answer any more.
    fn cancel(&mut self, env: &Environment) -> Result<(), Outcome<CompletionResult>> {
        let Self::Identified(identity) = self else {
            return Ok(());
        };
        let id = match identity {
            async_lsp::RequestId::Number(number) => lt::NumberOrString::Number(*number),
            async_lsp::RequestId::String(text) => lt::NumberOrString::String(text.clone()),
        };
        *self = Self::CancellationSent;
        env.socket
            .notify::<lt::notification::Cancel>(lt::CancelParams { id })
            .map_err(|error| Outcome::failed(FailureKind::Disconnected, error_message(error)))
    }
}

/// Register the request as the one about to be written.
fn submit(
    env: &Environment,
    pending: &PendingCompletion,
    control: &Control,
    method: Method,
) -> Result<Transmission, Outcome<CompletionResult>> {
    // The wire worker keeps this barrier until submitted() or finish().
    // Later changes can be admitted without waiting for serialization,
    // but cannot enter async-lsp ahead of this request.
    let owns = env
        .sync
        .lock()
        .owns(env.server, &pending.stamp, &pending.input.path);
    if !owns {
        control.cancel(CancelReason::Superseded);
        return Err(Outcome::Cancelled(CancelReason::Superseded));
    }
    env.outbound
        .submitted(pending.stamp, method)
        .map(Transmission::AwaitingIdentity)
        .map_err(|error| Outcome::failed(FailureKind::Unavailable, error.to_string()))
}

async fn exchange<R: lt::request::Request<Result = Value>>(
    client: &CompletionClient,
    pending: &PendingCompletion,
    control: &Control,
    mut deadline: Pin<&mut Sleep>,
    method: Method,
    params: R::Params,
) -> Result<Value, Outcome<CompletionResult>> {
    let env = &client.environment;
    let mut response = pin!(env.socket.request::<R>(params));
    let mut transmission = Transmission::Unsent;
    poll_fn(|context| {
        let mut disposition = control.poll(context);
        if disposition == Disposition::Finished {
            return Poll::Ready(Err(Outcome::failed(
                FailureKind::Disconnected,
                "completion connection closed",
            )));
        }
        if disposition == Disposition::Active && deadline.as_mut().poll(context).is_ready() {
            control.expire();
            disposition = control.disposition();
        }
        let sending = matches!(transmission, Transmission::Unsent);
        if sending {
            if let Some(stopped) = stopped_outcome(disposition) {
                return Poll::Ready(Err(stopped));
            }
            transmission = submit(env, pending, control, method)?;
        }
        let polled = response.as_mut().poll(context);
        if sending {
            control.submitted();
        }
        if let Poll::Ready(result) = polled {
            return Poll::Ready(
                result
                    .map_err(|error| Outcome::failed(FailureKind::Protocol, error_message(error))),
            );
        }
        transmission.identify(context)?;
        if disposition != Disposition::Active {
            client.registry.stop_logical(pending.stamp, disposition);
            transmission.cancel(env)?;
        }
        // Advisory cancellation does not release this future or its physical
        // slot. An ignoring server can make completion busy, not unbounded.
        Poll::Pending
    })
    .await
}

fn error_message(error: impl std::fmt::Display) -> String {
    let mut message = format!("completion failed: {error}");
    if message.len() > 4096 {
        message.truncate(message.floor_char_boundary(4096));
        message.push_str(" … (message truncated)");
    }
    message
}

#[cfg(test)]
mod pure_tests;
