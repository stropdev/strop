use super::mailbox::CompletionMailbox;
use super::session::{end_work, InsertPrefix, RequestIntent, WorkerLifecycle};
use super::worker::{WorkRefusal, Worker};
use crate::editor::Editor;
use std::sync::Arc;
use strop_core::frontend_input::Key;
use strop_core::worker::{CancelReason, Failure, FailureKind, Outcome, WorkerId};

impl Editor {
    pub(super) fn completion_worker(&mut self) -> Result<(), Failure> {
        match &self.completion.worker {
            WorkerLifecycle::Running { .. } => return Ok(()),
            WorkerLifecycle::Stopping { .. } => {
                return Err(Failure::new(
                    FailureKind::Unavailable,
                    "completion worker is retiring; the newest request remains pending",
                ))
            }
            WorkerLifecycle::Idle => {}
            WorkerLifecycle::Failed(failure) => return Err(failure.clone()),
        }
        let mailbox = Arc::new(CompletionMailbox::default());
        if let Some(lane) = &self.lane {
            mailbox.connect(Arc::clone(lane));
        }
        let native = match self.start_completion_worker(&mailbox) {
            Ok(native) => native,
            Err(failure) => {
                self.completion.worker = WorkerLifecycle::Failed(failure.clone());
                return Err(failure);
            }
        };
        let weak = Arc::downgrade(&mailbox);
        let wake = Arc::new(move || {
            if let Some(mailbox) = weak.upgrade() {
                mailbox.capacity();
            }
        });
        self.completion.worker = WorkerLifecycle::Running {
            native,
            mailbox,
            wake,
        };
        Ok(())
    }

    /// Start the worker as a launched job. The ticket is the start: it ends once the thread is up
    /// or has failed to come up. A replay starts nothing (no job runs in one), so it has no
    /// native worker: the recorded events carry on.
    fn start_completion_worker(
        &mut self,
        mailbox: &Arc<CompletionMailbox>,
    ) -> Result<Option<Worker>, Failure> {
        enum Started {
            Replayed,
            Up(Box<Worker>),
            Failed(Failure),
        }
        let id = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| Failure::new(FailureKind::Protocol, error.message))?
            .id;
        let started = std::sync::Arc::new(parking_lot::Mutex::new(Started::Replayed));
        let state = started.clone();
        let mailbox = mailbox.clone();
        let queries = self.analysis.queries.clone();
        let runtime = self.scheduler.runtime();
        let job = crate::effect::EngineJob::new("completion.start", &(), move |failure| {
            *state.lock() = match failure {
                Some(failure) => {
                    Started::Failed(Failure::new(FailureKind::ThreadStart, failure.message))
                }
                None => match Worker::start(&*runtime, mailbox, queries) {
                    Ok(worker) => Started::Up(Box::new(worker)),
                    Err(failure) => Started::Failed(failure),
                },
            };
        })
        .key_only();
        self.launch_engine_job(id, job);
        let started = std::mem::replace(&mut *started.lock(), Started::Replayed);
        let ended: Outcome<()> = match &started {
            Started::Failed(failure) => Outcome::failed(failure.kind, failure.message.clone()),
            Started::Replayed | Started::Up(_) => Outcome::Success(()),
        };
        self.end_engine_ticket(id, &ended);
        match started {
            Started::Failed(failure) => Err(failure),
            Started::Replayed => Ok(None),
            Started::Up(worker) => Ok(Some(*worker)),
        }
    }

    /// The stop is a ticket of its own, ended when the worker has been retired.
    pub(super) fn completion_stop_ticket(&mut self) -> Result<WorkerId, Failure> {
        let id = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| Failure::new(FailureKind::Protocol, error.message))?
            .id;
        let job = crate::effect::EngineJob::new("completion.stop", &(), |_| {}).key_only();
        self.launch_engine_job(id, job);
        Ok(id)
    }

    pub(super) fn completion_cancel_request(
        &mut self,
        stamp: strop_lsp::RequestStamp,
        reason: CancelReason,
    ) {
        match self.calls().request("completion.cancel", &(stamp, reason)) {
            Ok(true) => {
                if let Some(client) = self.lsp_live_client(stamp.server) {
                    client.cancel_completion(stamp, reason);
                }
            }
            Ok(false) => {}
            Err(error) => self.world.message = format!("completion cancellation diverged: {error}"),
        }
    }

    pub(in crate::editor) fn completion_close(&mut self, reason: CancelReason) {
        let commit_character = self.completion.commit_character.take();
        // Speculative edits never outlive their session (0059 §6.1).
        self.completion_revert_preview();
        if let Some(mailbox) = self.completion.worker.mailbox() {
            mailbox.query(None);
        }
        let mut session = self.completion.session.take();
        if let Some(session) = &mut session {
            let cancelled = strop_core::worker::Outcome::Cancelled(reason);
            end_work(&mut self.scheduler, session.words_ticket.take(), &cancelled);
            end_work(&mut self.scheduler, session.preparation.take(), &cancelled);
        }
        if let Some(session) = &session {
            for stamp in [session.request, session.resolve.request()]
                .into_iter()
                .flatten()
            {
                self.completion_cancel_request(stamp, reason);
            }
        }
        self.completion.intent = None;
        self.completion.prefix = InsertPrefix::None;
        self.completion.prefix_growth = None;
        drop(session);
        if let Some(character) = commit_character {
            self.dispatch_owned(Key::Char(character));
        }
        self.completion.released();
    }

    pub(crate) fn stop_completion(&mut self) {
        self.completion_close(CancelReason::Shutdown);
        self.completion.source = None;
        let lifecycle = std::mem::replace(&mut self.completion.worker, WorkerLifecycle::Idle);
        self.completion.worker = match lifecycle {
            WorkerLifecycle::Running {
                native, mailbox, ..
            } => {
                // A replay has no native worker: the stop ticket is the recorded request.
                if let Some(worker) = &native {
                    worker.stop();
                }
                match self.completion_stop_ticket() {
                    Ok(ticket) => WorkerLifecycle::Stopping {
                        native,
                        mailbox,
                        stage: super::session::RetirementStage::Record,
                        ticket,
                    },
                    Err(failure) => {
                        self.world.message = failure.message;
                        WorkerLifecycle::Idle
                    }
                }
            }
            WorkerLifecycle::Failed(_) => WorkerLifecycle::Idle,
            other => other,
        };
    }

    /// The completion worker was woken and has not finished acting on it: it may still
    /// drop a source, free a snapshot and wake the editor about either. A script driver
    /// waits for this to clear before it issues its next step, so those wakes land in a
    /// fixed place in the recording (#863).
    pub fn completion_worker_busy(&self) -> bool {
        self.completion
            .worker
            .native()
            .is_some_and(|worker| worker.is_busy())
    }

    /// An LSP completion query or `completionItem/resolve` request is in flight for the active
    /// completion session. Headless `settle`/`quiesce` waits for it alongside `async_pending`
    /// so completion popups and resolved documentation do not race under load.
    pub fn completion_lsp_pending(&self) -> bool {
        self.completion
            .session
            .as_ref()
            .is_some_and(|session| session.request.is_some() || session.resolve.request().is_some())
    }

    /// The analysis worker was told to stop and has not yet reported it.
    pub fn analysis_stopping(&self) -> bool {
        self.analysis.stopping()
    }

    /// Ordered shutdown can receive the stop wake before the native worker finishes
    /// releasing snapshots. Replay has no native worker to wait for.
    pub fn completion_exit_pending(&self) -> bool {
        matches!(
            &self.completion.worker,
            WorkerLifecycle::Stopping { native: Some(worker), .. } if !worker.is_finished()
        )
    }

    /// Drivers include a retirement wake while this is true. A stopped record
    /// can precede the final native thread epilogue; no input path joins it.
    pub fn completion_retiring(&self) -> bool {
        matches!(self.completion.worker, WorkerLifecycle::Stopping { .. })
    }

    pub(super) fn completion_collect_retired(&mut self) {
        let WorkerLifecycle::Stopping {
            native,
            stage: super::session::RetirementStage::ThreadExit,
            ticket,
            ..
        } = &self.completion.worker
        else {
            return;
        };
        match self.calls().call("completion.retired", &(), || {
            native.as_ref().is_none_or(Worker::is_finished)
        }) {
            Ok(true) => {
                let ticket = *ticket;
                self.completion.worker = WorkerLifecycle::Idle;
                self.end_engine_ticket(ticket, &Outcome::Success(()));
            }
            Ok(false) => {}
            Err(error) => self.world.message = format!("completion retirement diverged: {error}"),
        }
    }

    pub(crate) fn completion_settings_changed(
        &mut self,
        before: crate::config::CompletionSettings,
    ) {
        if before == self.world.config.completion {
            return;
        }
        if matches!(self.completion.worker, WorkerLifecycle::Failed(_)) {
            self.completion.worker = WorkerLifecycle::Idle;
        }
        self.completion.prefix = InsertPrefix::None;
        if matches!(self.completion.worker, WorkerLifecycle::Idle)
            && self.completion.session.is_none()
        {
            // Startup configuration has no callbacks to revoke and consumes no
            // pre-seed worker identity in a forensic recording.
            self.completion.intent = None;
            return;
        }
        let manual = self
            .completion
            .session
            .as_ref()
            .map(|session| session.query.context.invocation)
            .filter(|invocation| invocation.manual());
        match self.scheduler.ids.allocate() {
            Ok(generation) => self.completion.settings_generation = generation.get(),
            Err(error) => {
                self.stop_completion();
                self.world.message = error.message;
                return;
            }
        }
        self.completion_close(CancelReason::Superseded);
        if let Some(invocation) = manual {
            self.completion.intent = Some(RequestIntent {
                invocation,
                direction: None,
                trigger: strop_lsp::completion::CompletionTrigger::Invoked,
                cached_language: None,
                selection: None,
            });
        }
    }

    pub(super) fn completion_offer_source(&mut self) -> Result<(), WorkRefusal> {
        let Some(session) = &self.completion.session else {
            return Err(WorkRefusal::WrongSource);
        };
        let Some(binding) = session.query.context.primary_binding() else {
            return Err(WorkRefusal::WrongSource);
        };
        if self
            .completion
            .source
            .as_ref()
            .is_none_or(|source| source.binding != *binding)
        {
            let generation = self.scheduler.ids.allocate().map_err(|error| {
                self.world.message = error.message;
                WorkRefusal::Closed
            })?;
            let revision = session
                .query
                .context
                .primary()
                .map(|target| target.revision)
                .ok_or(WorkRefusal::WrongSource)?;
            self.completion.source = Some(super::session::SourceLease {
                generation,
                binding: binding.clone(),
                revision,
                snapshot_waiting: true,
                language_attachment_requested: false,
                language_context: None,
            });
        }
        let calls: &dyn crate::effect::Calls = &*self.world.tape;
        let Some(source) = &mut self.completion.source else {
            return Err(WorkRefusal::WrongSource);
        };
        let Some(document) = self.world.docs.get(source.binding.document) else {
            return Err(WorkRefusal::WrongSource);
        };
        let words = session.query.context.invocation.words();
        let args = (
            source.generation,
            source.binding.document,
            document.buf().revision(),
            document.buf().len_bytes(),
            words,
        );
        let admitted = calls
            .call("completion.source", &args, || {
                self.completion
                    .worker
                    .native()
                    .ok_or(WorkRefusal::Closed)?
                    .source(
                        source.generation,
                        source.binding.document,
                        document.buf().revision(),
                        document.buf().text(),
                        words,
                    )
            })
            .map_err(|error| {
                self.world.message = format!("completion source admission diverged: {error}");
                WorkRefusal::Closed
            })?;
        source.revision = document.buf().revision();
        source.snapshot_waiting = admitted == Err(WorkRefusal::Busy);
        admitted
    }
}

/// A ticket for work the completion worker owes the session: it ends with the delivery, or when
/// the session stops waiting for it. Free so a caller holding the session can issue one.
pub(super) fn work_ticket(
    scheduler: &mut crate::effect::Scheduler<crate::editor::events::EngineEvent>,
    tape: &strop_core::trace::replay::Tape,
    operation: &'static str,
) -> Result<WorkerId, String> {
    let issued = scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        .map_err(|error| error.message)?;
    let id = issued.id;
    let job = crate::effect::EngineJob::new(operation, &(), |_| {}).key_only();
    let effect = crate::effect::Effect::Launch {
        ticket: issued,
        job: crate::effect::Job::Engine(job),
    };
    scheduler.launch(effect, tape);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{events, test_support::PATIENCE};
    use std::time::Instant;

    #[test]
    fn native_exit_does_not_settle_the_stop_ticket_before_delivery() {
        let mut editor = Editor::new_in(strop_core::Buffer::from_text(""), "/completion".into());
        let mailbox = Arc::new(CompletionMailbox::default());
        let (tx, rx) = events::channel();
        mailbox.connect(events::TestLane::arc(tx));
        let (release, wait) = std::sync::mpsc::channel();
        let worker = Worker::start_running(
            &strop_host::worker::HostRuntime,
            mailbox.clone(),
            editor.analysis.queries.clone(),
            move |_| {
                wait.recv().unwrap();
            },
        )
        .unwrap();
        editor.completion.worker = WorkerLifecycle::Running {
            native: Some(worker),
            mailbox,
            wake: Arc::new(|| {}),
        };
        assert!(!editor.completion_exit_pending());
        editor.stop_completion();
        assert!(editor.completion_exit_pending());

        release.send(()).unwrap();
        let wake = rx.recv_timeout(PATIENCE).unwrap();
        let deadline = Instant::now() + PATIENCE;
        while !editor.completion.worker.native().unwrap().is_finished() {
            assert!(Instant::now() < deadline, "completion worker did not exit");
            std::thread::yield_now();
        }
        assert!(!editor.completion_exit_pending());
        assert!(editor.completion_retiring());
        assert!(editor.async_pending());
        editor.handle_app_event(wake);
        assert!(!editor.completion_retiring());
        assert!(!editor.async_pending());
    }
}
