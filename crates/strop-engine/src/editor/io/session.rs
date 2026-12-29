//! Session persistence glue: serialized captures, one in-flight
//! write, newest queued capture replacing an unwritten one.

use super::{Editor, IoEvent};
use strop_core::worker::{FailureKind, Outcome, WorkerId};

impl Editor {
    pub(crate) fn request_session_save(&mut self) {
        let Some(work) = crate::session::capture_save(self) else {
            return;
        };
        if self.files.io.session.is_some() {
            // Serialized writes; newest queued capture replaces an unwritten one.
            self.files.io.queued_session = Some(work);
        } else {
            self.start_session_save(work);
        }
    }

    fn start_session_save(&mut self, work: crate::session::SaveRequest) {
        let request = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Write)
        {
            Ok(issued) => issued.id,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        self.files.io.session = Some(request);
        let tx = self.files.io.tx.clone();
        let local = self.files.filesystem.local().clone();
        let job = crate::effect::EngineJob::worker(
            "io.session",
            &request,
            "strop-session",
            move |outcome| {
                strop_core::shutdown::ShutdownSender::deliver(
                    &tx,
                    IoEvent::Session { request, outcome },
                );
            },
            move |_| match work.persist(local.as_port()) {
                Ok(()) => Outcome::Success(()),
                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
            },
        )
        .key_only();
        self.launch_engine_job(request, job);
    }

    pub(super) fn handle_session(&mut self, request: WorkerId, outcome: Outcome<()>) {
        if !self.end_engine_ticket(request, &outcome) {
            return;
        }
        if self.files.io.session != Some(request) {
            return;
        }
        self.files.io.session = None;
        if let Outcome::Failed { failure, .. } = outcome {
            self.world.message = format!("session save failed: {}", failure.message);
            self.files.io.session_error = Some(self.world.message.clone());
        }
        if let Some(work) = self.files.io.queued_session.take() {
            self.start_session_save(work);
        }
    }
}
