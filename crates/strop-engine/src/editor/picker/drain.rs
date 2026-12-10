//! Ticket-stamped picker deliveries. Live and headless drivers both
//! forward worker messages through the shared Event channel.

use std::sync::mpsc::Receiver;

use strop_core::worker::{FailureKind, Load, Outcome, Ticket};
use strop_picker::PickerMsg;

use crate::effect::{Ended, Reply, TicketId};

use super::super::events::Completion;
use super::super::trace;
use super::super::Editor;
use super::{PickerEvent, PickerKey, PreparedPreview, PreviewEntry};

/// Bridge one request's raw stream onto the app event channel, stamping
/// every message with the ticket that produced it. A disconnect before
/// the terminal event synthesizes one — streaming can never hang; after
/// the terminal event nothing else is forwarded. Delivery backpressures
/// on a full semantic lane (the Flow bound already caps the producer):
/// the terminal `Finished` is a one-shot fact that a refusal must never
/// strand (0057 VF19 — the same storm finding as `events::forward`).
pub(crate) fn forward_picker_stream(
    rx: Receiver<PickerMsg>,
    ticket: Ticket<PickerKey>,
    tx: super::super::events::EventSender,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("picker-bridge".into())
        .spawn(move || loop {
            match rx.recv() {
                Ok(msg) => {
                    let terminal = matches!(msg, PickerMsg::Finished(_));
                    if tx
                        .send_blocking(Completion::Stream(PickerEvent {
                            ticket: ticket.clone(),
                            msg,
                        }))
                        .is_err()
                    {
                        return; // event loop gone
                    }
                    if terminal {
                        return;
                    }
                }
                Err(_) => {
                    // the worker's channel died before any terminal
                    // event: synthesize one with the same ticket
                    let outcome =
                        Outcome::failed(FailureKind::Disconnected, "picker worker channel closed");
                    let _ = tx.send_blocking(Completion::Stream(PickerEvent {
                        ticket: ticket.clone(),
                        msg: PickerMsg::Finished(outcome),
                    }));
                    return;
                }
            }
        })
        .map(|_| ())
}

impl Editor {
    /// One picker stream event: the TUI's Event deliveries and the
    /// headless drain both land here. Only the owning ticket may touch
    /// the model; everything else is a trace-level rejection.
    pub(crate) fn handle_picker_event(&mut self, event: PickerEvent) {
        let mut event = event;
        // The table first: a stream's ticket ends on its `Finished` and only
        // there; a chunk for a ticket that is no longer open is dropped.
        let open = if let PickerMsg::Finished(outcome) = &event.msg {
            self.scheduler
                .table
                .end(event.ticket.request, outcome, |_| true)
                .is_some()
        } else {
            self.scheduler.table.chunk(event.ticket.request)
        };
        if !open {
            trace::services::rejected("picker", "stream message for a ticket that is not open");
            return;
        }
        let Some(glue) = self.picker.as_mut() else {
            return;
        };
        // RowsCurrent (0063 §6.6): the delivering ticket may touch the
        // model iff it IS the active request. The request id is the
        // stream's generation — decided by the verified kernel — and
        // the key pins the owning instance and directory; together they
        // are exactly the ticket equality this guard always was.
        let owns = glue.active.as_ref().is_some_and(|active| {
            strop_core::searchguard::generation_is_live(
                active.request.get(),
                event.ticket.request.get(),
            ) && active.key == event.ticket.key
        });
        if !owns {
            trace::services::rejected("picker", "picker request superseded or completed");
            return;
        }
        let current =
            match self
                .tape
                .observe_owned("picker.delivery_inventory", &event.ticket, || {
                    glue.inventory.is_current()
                }) {
                Ok(current) => current,
                Err(error) => {
                    self.message = error.to_string();
                    return;
                }
            };
        if !current {
            if !matches!(event.msg, PickerMsg::Finished(_)) {
                trace::services::rejected("picker", "project inventory retired");
                return;
            }
            event.msg = PickerMsg::Finished(Outcome::Cancelled(
                strop_core::worker::CancelReason::Superseded,
            ));
        }
        trace::services::picker(&event);
        let appended = matches!(&event.msg, PickerMsg::Items(_));
        let workspace_finished = glue.picker.kind == strop_picker::Kind::WorkspaceSymbols
            && matches!(&event.msg, PickerMsg::Finished(Outcome::Success(())));
        match event.msg {
            PickerMsg::Items(items) => {
                let items = items.into_items();
                self.observe_search_items(&items);
                if let Some(glue) = self.picker.as_mut() {
                    glue.picker.append(items);
                }
            }
            PickerMsg::PartialCoverage => glue.partial_coverage = true,
            PickerMsg::Warning(message) => glue.picker.warning = Some(message),
            PickerMsg::ScopeProjects(projects) => self.lsp_warm_scope_projects(projects),
            PickerMsg::QueryError(diagnostic) => {
                let range = match (&glue.query, &glue.file_scope) {
                    (Some(current), Some(previous)) => {
                        current.diagnostic_range_from(previous, &diagnostic)
                    }
                    _ => diagnostic.range.clone(),
                };
                glue.query_highlights
                    .push(strop_picker::query::HighlightSpan {
                        range,
                        role: strop_picker::query::Role::Error,
                    });
                glue.picker.error = Some(diagnostic.message);
                glue.deferred = None;
                glue.file_scope = None;
            }
            PickerMsg::Finished(outcome) => {
                // exactly-once terminal: settle streaming, drop the
                // worker (its Drop kills/reaps any live rg), keep
                // whatever items already streamed — a failure never
                // erases the useful partial results
                glue.active = None;
                glue.rx = None;
                glue.picker.streaming = false;
                glue.worker = None;
                match outcome {
                    Outcome::Success(()) => {}
                    Outcome::Failed { failure, .. } => {
                        glue.picker.error = Some(failure.message);
                        glue.deferred = None;
                        glue.file_scope = None;
                    }
                    Outcome::Cancelled(_) => {
                        glue.picker.error = Some("source cancelled; refresh to continue".into());
                        glue.deferred = None;
                        glue.file_scope = None;
                    }
                }
            }
        }
        if workspace_finished {
            self.finish_workspace_symbols();
        }
        if appended {
            self.request_picker_ranking();
        }
        self.finish_search_refresh();
        self.finish_pending_picker_accept();
    }

    /// A scheduler job's one outcome. The table ends the ticket first, so a
    /// ticket ends exactly once whatever the family does with the result;
    /// a result for a ticket nothing waits on any more is dropped.
    pub(crate) fn handle_ended(&mut self, ended: Ended) {
        let Ended { ticket, outcome } = ended;
        let end = self.scheduler.table.end(ticket, &outcome, |_| true);
        self.scheduler.handles.remove(&ticket);
        if end.is_none() {
            trace::services::rejected("scheduler", "outcome for a ticket not in the table");
            return;
        }
        let outcome = match outcome {
            Outcome::Success(Reply::Preview(prepared)) => Outcome::Success(prepared),
            Outcome::Failed { failure, .. } => Outcome::Failed {
                failure,
                partial: None,
            },
            Outcome::Cancelled(reason) => Outcome::Cancelled(reason),
        };
        self.handle_preview(ticket, outcome);
    }

    /// One preview outcome → cached entry. Only the exact registered
    /// ticket for a path may publish; failures render blank (as
    /// before) but stay owned — a reopen retries instead of caching
    /// the miss forever.
    fn handle_preview(&mut self, request: TicketId, outcome: Outcome<PreparedPreview>) {
        let Some((path, key)) = self.preview_loads.iter().find_map(|(path, load)| {
            let Load::Running(ticket) = load else {
                return None;
            };
            (ticket.request == request).then(|| (path.clone(), ticket.key.clone()))
        }) else {
            trace::services::rejected("preview", "preview request superseded");
            return;
        };
        self.preview_loads.remove(&path);
        if !self
            .picker
            .as_ref()
            .is_some_and(|glue| glue.id == key.picker)
        {
            trace::services::rejected("preview", "picker closed");
            return;
        }
        strop_trace::record_with(strop_trace::EventKind::JobFinished, || {
            let outcome = match &outcome {
                Outcome::Success(text) => {
                    serde_json::json!({"result":"success","bytes":text.rope.len_bytes()})
                }
                Outcome::Failed { failure, .. } => serde_json::json!({
                    "result":"failed","kind":format!("{:?}",failure.kind),
                    "message":failure.message}),
                Outcome::Cancelled(reason) => serde_json::json!({
                    "result":"cancelled","reason":format!("{reason:?}")}),
            };
            serde_json::json!({
                "service":"preview","request":request.get(),
                "location":path,"outcome":outcome,
            })
        });
        match outcome {
            Outcome::Success(prepared) => {
                const CACHED_PREVIEWS: usize = 32;
                let selected = self.selected_preview_path();
                self.preview_cache_order
                    .retain(|cached| self.previews.contains_key(cached));
                if self.previews.len() >= CACHED_PREVIEWS && !self.previews.contains_key(&path) {
                    let evict = self
                        .preview_cache_order
                        .iter()
                        .find(|cached| Some(*cached) != selected.as_ref() && *cached != &path)
                        .cloned();
                    if let Some(old) = evict {
                        self.preview_cache_order.retain(|cached| cached != &old);
                        self.previews.remove(&old);
                        self.preview_loads.remove(&old);
                        self.analysis
                            .forget(super::super::analysis::AnalysisTarget::Preview(old));
                    }
                }
                self.analysis
                    .forget(super::super::analysis::AnalysisTarget::Preview(
                        path.clone(),
                    ));
                self.preview_cache_order.retain(|cached| cached != &path);
                self.preview_cache_order.push_back(path.clone());
                let language = strop_syntax::languages::detect_id(&path.path, None)
                    .or_else(|| strop_syntax::languages::shebang_in(&prepared.rope));
                self.previews.insert(
                    path.clone(),
                    PreviewEntry {
                        rope: prepared.rope,
                        language,
                    },
                );
                self.preview_loads.insert(path, Load::Ready(key));
            }
            Outcome::Failed { failure, .. } => {
                self.message = format!("preview: {}", failure.message);
                self.preview_loads
                    .insert(path, Load::Failed { key, failure });
            }
            Outcome::Cancelled(reason) => {
                self.preview_loads
                    .insert(path, Load::Cancelled { key, reason });
            }
        }
    }
}
