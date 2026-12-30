//! One CPU owner for expensive pure grammar resolution (indentation runs on
//! the syntax tree's owner instead, see `indentation.rs`). No thread per key and
//! no join on the editor thread; a frozen rope is the complete read input.
use super::{ResolutionData, ResolutionEvent, ResolutionKey};
use crate::world::analysis::LayoutCache;
use crate::world::substitute;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use strop_core::worker::{CancelReason, Completion, FailureKind, Outcome, Ticket};

/// What the worker computes. Indentation runs on the syntax tree's owner and
/// never reaches this worker.
pub(super) enum Task {
    Grammar(strop_grammar::Command),
    Substitute(crate::world::substitute::SubstituteSpec),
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
                let mut geometry = LayoutCache::default();
                while let Ok(work) = receiver.recv() {
                    let work = *work;
                    let outcome = run(
                        work.task,
                        work.rope,
                        &work.ticket.key,
                        &work.cancel,
                        &mut geometry,
                    );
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
/// One request's outcome: cancellation wins over whatever was computed,
/// and a panic in the resolver fails this request only.
fn run(
    task: Task,
    rope: ropey::Rope,
    key: &ResolutionKey,
    cancel: &Arc<AtomicBool>,
    geometry: &mut LayoutCache,
) -> Outcome<ResolutionData> {
    if cancel.load(Ordering::Acquire) {
        return Outcome::Cancelled(CancelReason::Superseded);
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match task {
        Task::Substitute(spec) => plan_substitution(rope, spec, cancel),
        Task::Grammar(command) => resolve_grammar(rope, command, key, cancel, geometry),
    }));
    match result {
        _ if cancel.load(Ordering::Acquire) => Outcome::Cancelled(CancelReason::Superseded),
        Ok(Ok(data)) => Outcome::Success(data),
        Ok(Err(error)) => Outcome::failed(FailureKind::InvalidInput, error),
        Err(_) => Outcome::failed(FailureKind::Panic, "grammar resolution failed"),
    }
}

fn plan_substitution(
    rope: ropey::Rope,
    mut spec: crate::world::substitute::SubstituteSpec,
    cancel: &Arc<AtomicBool>,
) -> Result<ResolutionData, String> {
    spec.query = spec.query.cancellable(cancel.clone());
    let buffer = strop_core::Buffer::from_snapshot(rope);
    let substitution = substitute::plan(&buffer, &spec)?;
    Ok(ResolutionData {
        resolved: Vec::new(),
        plan: None,
        layouts: Vec::new(),
        indentation: None,
        substitution: Some(substitution),
    })
}

fn resolve_grammar(
    rope: ropey::Rope,
    mut command: strop_grammar::Command,
    key: &ResolutionKey,
    cancel: &Arc<AtomicBool>,
    geometry: &mut LayoutCache,
) -> Result<ResolutionData, String> {
    let buffer = strop_core::Buffer::from_snapshot(rope);
    bind_cancellation(&mut command.target, cancel);
    let resolved = strop_grammar::resolve_many_cancellable(&buffer, &key.cursors, &command, cancel)
        .map_err(|error| error.to_string())?;
    let plan = if command.op.is_some() {
        strop_grammar::ActionPlan::from_resolved(&key.cursors, &resolved)
    } else {
        None
    };
    let layouts = geometry
        .prepare(
            &buffer,
            &super::super::analysis::AnalysisTarget::Document(key.document),
            key.revision,
            key.tab,
            shown_lines(&buffer, &key.cursors, &resolved),
            || cancel.load(Ordering::Acquire),
        )
        .ok_or_else(|| "grammar resolution cancelled".to_string())?;
    Ok(ResolutionData {
        resolved,
        plan,
        layouts,
        indentation: None,
        substitution: None,
    })
}

/// The lines whose layout presentation needs: each cursor's and each
/// resolved range's ends and motion target.
fn shown_lines(
    buffer: &strop_core::Buffer,
    cursors: &[usize],
    resolved: &[Option<strop_grammar::Resolved>],
) -> std::collections::BTreeSet<strop_core::id::LineIndex> {
    let line = |byte: usize| strop_core::id::LineIndex::new(buffer.line_of(byte));
    let mut lines: std::collections::BTreeSet<_> =
        cursors.iter().map(|cursor| line(*cursor)).collect();
    for value in resolved.iter().flatten() {
        lines.extend(
            [
                value.range.start.get(),
                value.range.end.get(),
                value.motion_target.unwrap_or(value.range.start.get()),
            ]
            .map(line),
        );
    }
    lines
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
