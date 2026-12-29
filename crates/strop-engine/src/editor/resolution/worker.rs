//! One CPU owner for expensive pure grammar resolution (indentation runs on
//! the syntax tree's owner instead, see `indentation.rs`). No thread per key and
//! no join on the editor thread; a frozen rope is the complete read input.
use super::{ResolutionData, ResolutionEvent, ResolutionKey};
use crate::editor::ex::substitute;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use strop_core::worker::{CancelReason, Completion, FailureKind, Outcome, Ticket};

/// What the worker computes. Indentation runs on the syntax tree's owner and
/// never reaches this worker.
pub(super) enum Task {
    Grammar(strop_grammar::Command),
    Substitute(crate::editor::ex::substitute::SubstituteSpec),
}
pub(super) struct Work {
    pub ticket: Ticket<ResolutionKey>,
    pub task: Task,
    pub rope: ropey::Rope,
    pub cancel: Arc<AtomicBool>,
}
#[derive(Clone)]
pub(super) struct ResolutionWorker {
    sender: mpsc::Sender<Box<Work>>,
}
impl ResolutionWorker {
    /// Start the actor. Its handle is the caller's to keep until `Stopped`
    /// arrives: dropping it earlier would report the actor stopped while it
    /// runs. A thread that cannot start is the `Err`.
    pub(crate) fn start(
        runtime: &dyn strop_core::worker::WorkerRuntime,
        events: super::ResolutionTx,
    ) -> Result<(Self, strop_core::worker::CancelHandle), strop_core::worker::Failure> {
        let (sender, receiver) = mpsc::channel::<Box<Work>>();
        let failed = Arc::new(parking_lot::Mutex::new(None::<strop_core::worker::Failure>));
        let report = failed.clone();
        let stopped = events.clone();
        let handle = strop_core::worker::spawn_with(
            runtime,
            "grammar-resolution",
            move |outcome: Outcome<()>| {
                if let Outcome::Failed { failure, .. } = outcome {
                    *report.lock() = Some(failure);
                }
                stopped.deliver(ResolutionEvent::Stopped);
            },
            move |_token| {
                let mut geometry = super::super::analysis::layouts::LayoutCache::default();
                while let Ok(work) = receiver.recv() {
                    let work = *work;
                    let outcome = if work.cancel.load(Ordering::Acquire) {
                        Outcome::Cancelled(CancelReason::Superseded)
                    } else {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let mut command = match work.task {
                                Task::Substitute(mut spec) => {
                                    spec.query = spec.query.cancellable(work.cancel.clone());
                                    let buffer = strop_core::Buffer::from_snapshot(work.rope);
                                    let substitution = substitute::plan(&buffer, &spec)?;
                                    return Ok(ResolutionData {
                                        resolved: Vec::new(),
                                        plan: None,
                                        layouts: Vec::new(),
                                        indentation: None,
                                        substitution: Some(substitution),
                                    });
                                }
                                Task::Grammar(command) => command,
                            };
                            let buffer = strop_core::Buffer::from_snapshot(work.rope);
                            bind_cancellation(&mut command.target, &work.cancel);
                            let resolved = strop_grammar::resolve_many_cancellable(
                                &buffer,
                                &work.ticket.key.cursors,
                                &command,
                                &work.cancel,
                            )
                            .map_err(|error| error.to_string())?;
                            let plan = if command.op.is_some() {
                                strop_grammar::ActionPlan::from_resolved(
                                    &work.ticket.key.cursors,
                                    &resolved,
                                )
                            } else {
                                None
                            };
                            let mut lines = std::collections::BTreeSet::new();
                            for cursor in &work.ticket.key.cursors {
                                lines.insert(strop_core::id::LineIndex::new(
                                    buffer.line_of(*cursor),
                                ));
                            }
                            for value in resolved.iter().flatten() {
                                for byte in [
                                    value.range.start.get(),
                                    value.range.end.get(),
                                    value.motion_target.unwrap_or(value.range.start.get()),
                                ] {
                                    lines.insert(strop_core::id::LineIndex::new(
                                        buffer.line_of(byte),
                                    ));
                                }
                            }
                            let layouts = geometry
                                .prepare(
                                    &buffer,
                                    &super::super::analysis::AnalysisTarget::Document(
                                        work.ticket.key.document,
                                    ),
                                    work.ticket.key.revision,
                                    work.ticket.key.tab,
                                    lines,
                                    || work.cancel.load(Ordering::Acquire),
                                )
                                .ok_or_else(|| "grammar resolution cancelled".to_string())?;
                            Ok::<_, String>(ResolutionData {
                                resolved,
                                plan,
                                layouts,
                                indentation: None,
                                substitution: None,
                            })
                        }));
                        match result {
                            _ if work.cancel.load(Ordering::Acquire) => {
                                Outcome::Cancelled(CancelReason::Superseded)
                            }
                            Ok(Ok(data)) => Outcome::Success(data),
                            Ok(Err(error)) => {
                                Outcome::failed(FailureKind::InvalidInput, error.to_string())
                            }
                            Err(_) => {
                                Outcome::failed(FailureKind::Panic, "grammar resolution failed")
                            }
                        }
                    };
                    if !events.deliver(ResolutionEvent::Completed(Box::new(Completion {
                        ticket: work.ticket,
                        outcome,
                    }))) {
                        break;
                    }
                }
                Outcome::Success(())
            },
        );
        let started = failed.lock().take();
        match started {
            Some(failure) => Err(failure),
            None => Ok((Self { sender }, handle)),
        }
    }
    pub(crate) fn resolve(&self, work: Work) -> Result<(), Box<Work>> {
        self.sender.send(Box::new(work)).map_err(|error| error.0)
    }
}
fn bind_cancellation(target: &mut strop_grammar::Target, flag: &Arc<AtomicBool>) {
    use strop_grammar::{Motion, Target};
    match target {
        Target::Motion(Motion::Search(query) | Motion::SearchBackward(query)) => {
            *query = query.cancellable(flag.clone());
        }
        Target::SurroundAdd { inner, .. } => bind_cancellation(inner, flag),
        _ => {}
    }
}
