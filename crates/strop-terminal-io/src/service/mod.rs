//! Bounded frontend handle. The PTY runs in this process — a local shell
//! or `ssh -tt` to a remote one (see [`Target`]); the VT and session state
//! stay on this crate's service thread. Callers only enqueue intents or
//! take immutable updates.
mod actor;
mod mailbox;
#[cfg(test)]
mod tests;
use mailbox::Mailbox;
use std::{
    io,
    os::unix::net::UnixDatagram,
    sync::{
        atomic::{AtomicU8, AtomicUsize, Ordering},
        mpsc::{self, SyncSender, TrySendError},
        Arc,
    },
};
use strop_core::{
    frontend_input::Input,
    worker::{CancelHandle, CancelReason, Outcome},
};
use strop_terminal::port::{Session, Target};
use strop_terminal::{
    launch::Launch,
    model::{Geometry, Phase, SessionId, Update, MAX_INPUT_BYTES},
    Error,
};

const MAX_COMMANDS: usize = 64;
const STARTING: u8 = 0;
const RUNNING: u8 = 1;
const CLOSING: u8 = 2;
const FINISHED: u8 = 3;
#[derive(Default)]
struct Budget {
    bytes: AtomicUsize,
    count: AtomicUsize,
    lifecycle: AtomicU8,
    /// One latest-value appearance request. Independent of retained PTY input:
    /// a child that stops reading must not prevent an idle repaint.
    theme: AtomicU8,
}
struct Permit {
    budget: Arc<Budget>,
    bytes: usize,
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.budget.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
        self.budget.count.fetch_sub(1, Ordering::AcqRel);
    }
}
impl Budget {
    fn reserve(self: &Arc<Self>, bytes: usize) -> Result<Permit, Error> {
        if self
            .count
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_COMMANDS).then_some(count + 1)
            })
            .is_err()
        {
            return Err(Error::InputFull);
        }
        if self
            .bytes
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                held.checked_add(bytes)
                    .filter(|sum| *sum <= MAX_INPUT_BYTES)
            })
            .is_err()
        {
            self.count.fetch_sub(1, Ordering::AcqRel);
            return Err(Error::InputFull);
        }
        Ok(Permit {
            budget: self.clone(),
            bytes,
        })
    }
}
enum Intent {
    Input(Input),
    Resize(Geometry),
    Focus(bool),
}
struct Request {
    intent: Intent,
    permit: Permit,
}

pub struct Service {
    sender: SyncSender<Request>,
    wake: UnixDatagram,
    budget: Arc<Budget>,
    mailbox: Arc<Mailbox>,
    cancel: Option<CancelHandle>,
    stopped: bool,
}
impl Service {
    /// Start one session running `launch` on `target` (0090 §4): a local
    /// shell, or a remote one over the endpoint's multiplexed ssh
    /// connection. The PTY's output nudges this service's wake. The caller
    /// (the engine) chose the target; nothing here falls back from a
    /// remote target to a local launch.
    pub fn start(
        session: SessionId,
        target: Target,
        launch: Launch,
        geometry: Geometry,
        keyboard: u8,
        palette: Option<strop_terminal::model::Palette>,
        notify: impl Fn(SessionId) + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        launch.validate()?;
        if !geometry.valid() {
            return Err(Error::Capacity("terminal geometry"));
        }
        if keyboard & !strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS != 0 {
            return Err(Error::Unavailable(
                "unsupported frontend keyboard capabilities".into(),
            ));
        }
        let (sender, receiver) = mpsc::sync_channel(MAX_COMMANDS);
        let (wake, listening) =
            UnixDatagram::pair().map_err(|error| io_error("create terminal wake", error))?;
        wake.set_nonblocking(true)
            .map_err(|error| io_error("configure terminal wake", error))?;
        listening
            .set_nonblocking(true)
            .map_err(|error| io_error("configure terminal wake", error))?;
        let nudge = wake
            .try_clone()
            .map_err(|error| io_error("retain terminal output wake", error))?;
        let mailbox = Arc::new(Mailbox::new(session, notify));
        let budget = Arc::new(Budget::default());
        let outcome_mailbox = mailbox.clone();
        let outcome_budget = budget.clone();
        let work = actor::Start {
            session,
            target,
            launch,
            geometry,
            keyboard,
            palette,
            receiver,
            wake: listening,
            nudge,
            mailbox: mailbox.clone(),
            budget: budget.clone(),
        };
        let cancel = strop_core_io::worker::spawn_effect(
            "terminal",
            move |outcome: Outcome<Update>| {
                let update = match outcome {
                    Outcome::Success(update) => update,
                    Outcome::Failed { failure, partial } => {
                        let mut update = partial.unwrap_or_else(|| {
                            empty_update(session, Phase::Failed(failure.message.clone()), None)
                        });
                        update.phase = Phase::Failed(failure.message);
                        update
                    }
                    Outcome::Cancelled(_) => empty_update(
                        session,
                        Phase::Exited {
                            code: None,
                            signal: None,
                        },
                        None,
                    ),
                };
                outcome_mailbox.publish_with(update, || {
                    outcome_budget.lifecycle.store(FINISHED, Ordering::Release);
                    outcome_budget.theme.store(0, Ordering::Release);
                });
            },
            move |token| Outcome::Success(work.run(token)),
        );
        Ok(Self {
            sender,
            wake,
            budget,
            mailbox,
            cancel: Some(cancel),
            stopped: false,
        })
    }

    pub fn input(&self, value: Input) -> Result<(), Error> {
        let bytes = match &value {
            Input::Key(_) | Input::Mouse(_) => 0,
            Input::Text(text) | Input::Paste(text) => text.capacity(),
        };
        if bytes > MAX_INPUT_BYTES {
            return Err(Error::Capacity("terminal input"));
        }
        self.send(Intent::Input(value), bytes)
    }
    pub fn resize(&self, geometry: Geometry) -> Result<(), Error> {
        if !geometry.valid() {
            return Err(Error::Capacity("terminal geometry"));
        }
        self.send(Intent::Resize(geometry), 0)
    }
    pub fn focus(&self, focused: bool) -> Result<(), Error> {
        self.send(Intent::Focus(focused), 0)
    }
    /// Queue an owned selection for the VT actor. Repeated selections coalesce;
    /// no palette allocation, native call or wait happens on the caller.
    pub fn set_theme(&self, theme: strop_core::theme::ThemeId) -> Result<(), Error> {
        if self.stopped || self.budget.lifecycle.load(Ordering::Acquire) >= CLOSING {
            return Err(Error::Closed);
        }
        let index = strop_core::theme::ThemeId::ALL
            .iter()
            .position(|candidate| *candidate == theme)
            .ok_or(Error::State("unregistered terminal theme"))?;
        self.budget.theme.store(index as u8 + 1, Ordering::Release);
        if self.budget.lifecycle.load(Ordering::Acquire) >= CLOSING {
            self.budget.theme.store(0, Ordering::Release);
            return Err(Error::Closed);
        }
        self.nudge()
    }
    pub fn stop(&mut self) {
        self.stopped = true;
        self.budget.lifecycle.fetch_max(CLOSING, Ordering::AcqRel);
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel(CancelReason::OwnerClosed);
        }
    }
    pub fn pending(&self) -> bool {
        matches!(
            self.budget.lifecycle.load(Ordering::Acquire),
            STARTING | CLOSING
        ) || self.budget.count.load(Ordering::Acquire) != 0
            || self.mailbox.pending()
            || self.budget.theme.load(Ordering::Acquire) != 0
    }
    /// What the session owes the frontend once started: queued input, an update not yet taken, a
    /// theme not yet applied. Starting and closing are the caller's tickets, not part of it.
    pub fn owed(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let budget = self.budget.clone();
        let mailbox = self.mailbox.clone();
        Arc::new(move || {
            budget.count.load(Ordering::Acquire) != 0
                || mailbox.pending()
                || budget.theme.load(Ordering::Acquire) != 0
        })
    }
    /// Consume only after the corresponding notification; a contended slot
    /// requeues that notification so the frontend never waits on publication.
    pub fn take_update(&self) -> Option<Update> {
        self.mailbox.take()
    }

    fn send(&self, intent: Intent, bytes: usize) -> Result<(), Error> {
        if self.stopped {
            return Err(Error::Closed);
        }
        let permit = self.budget.reserve(bytes)?;
        match self.sender.try_send(Request { intent, permit }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(Error::InputFull),
            Err(TrySendError::Disconnected(_)) => return Err(Error::Closed),
        }
        self.nudge()
    }

    fn nudge(&self) -> Result<(), Error> {
        match self.wake.send(&[1]) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Err(error) => Err(io_error("wake terminal after input", error)),
        }
    }
}
fn empty_update(session: SessionId, phase: Phase, warning: Option<String>) -> Update {
    Update {
        session,
        phase,
        frame: None,
        effects: Vec::new(),
        acknowledged_input: 0,
        warning,
    }
}
fn io_error(operation: &'static str, error: io::Error) -> Error {
    Error::Io {
        operation,
        detail: error.to_string(),
    }
}

impl Session for Service {
    fn input(&self, value: Input) -> Result<(), Error> {
        Service::input(self, value)
    }
    fn resize(&self, geometry: Geometry) -> Result<(), Error> {
        Service::resize(self, geometry)
    }
    fn focus(&self, focused: bool) -> Result<(), Error> {
        Service::focus(self, focused)
    }
    fn set_theme(&self, theme: strop_core::theme::ThemeId) -> Result<(), Error> {
        Service::set_theme(self, theme)
    }
    fn stop(&mut self) {
        Service::stop(self);
    }
    fn pending(&self) -> bool {
        Service::pending(self)
    }
    fn owed(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        Service::owed(self)
    }
    fn take_update(&self) -> Option<Update> {
        Service::take_update(self)
    }
}
