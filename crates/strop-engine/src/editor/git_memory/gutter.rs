//! The gutter's worker: one thread, started by the first hunk refresh,
//! that owns the kept bases (#315) and runs the hunk jobs in order. A
//! keystroke used to spawn an OS thread for its refresh; now it sends one
//! message. A job is the same prepared envelope `strop_core_io::worker::spawn` runs, so
//! the ticket, supersede and cancel rules are unchanged: a job cancelled
//! before its turn never runs and its `Cancelled` is emitted at once, and
//! the event loop never waits on the worker.

use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use strop_core::worker::{CancelHandle, CancelToken, FailureKind, Outcome, PreparedWork};

use super::{GutterBases, HunkData};

/// What shutdown waits for a job to notice its cancellation and the
/// thread to end; past it the thread is left to finish on its own.
const JOIN: Duration = Duration::from_secs(2);

/// A hunk job's native half: the worker's bases and the job's token.
pub(crate) type Work = Box<dyn FnOnce(&mut GutterBases, CancelToken) -> Outcome<HunkData> + Send>;

type Job = (PreparedWork<HunkData>, Work);

enum Message {
    Job(Job),
    /// What the kept bases had to read so far.
    #[cfg(test)]
    Reads(mpsc::Sender<super::bases::Reads>),
}

pub(crate) struct GutterWorker {
    sender: Option<mpsc::Sender<Message>>,
    /// Closed when the thread ends.
    done: mpsc::Receiver<()>,
    /// Held for the thread's life: dropping it first would cancel the work before it began.
    _actor: CancelHandle,
}

/// The gutter's worker as the editor holds it: running, or a replay's stand-in (no job runs in
/// a replay, so no thread does, but the start was still a ticket and is not issued again).
pub(crate) enum Gutter {
    Replayed,
    Running(GutterWorker),
}

impl Gutter {
    /// Whether the worker's thread still runs; a replay's stand-in always does.
    pub(crate) fn is_alive(&self) -> bool {
        match self {
            Self::Replayed => true,
            Self::Running(worker) => worker.is_alive(),
        }
    }

    pub(crate) fn queue(&self) -> Option<GutterQueue> {
        match self {
            Self::Replayed => None,
            Self::Running(worker) => Some(worker.queue()),
        }
    }

    #[cfg(test)]
    pub(crate) fn reads(&self) -> super::bases::Reads {
        match self {
            Self::Replayed => super::bases::Reads::default(),
            Self::Running(worker) => worker.reads(),
        }
    }
}

/// A handle for queueing jobs on the gutter worker.
pub(crate) struct GutterQueue(Option<mpsc::Sender<Message>>);

impl GutterQueue {
    pub(crate) fn send(
        &self,
        prepared: PreparedWork<HunkData>,
        work: Work,
    ) -> Result<(), (PreparedWork<HunkData>, Work)> {
        match &self.0 {
            Some(sender) => {
                sender
                    .send(Message::Job((prepared, work)))
                    .map_err(|mpsc::SendError(message)| match message {
                        Message::Job(job) => job,
                        #[cfg(test)]
                        Message::Reads(_) => unreachable!("a job was sent"),
                    })
            }
            None => Err((prepared, work)),
        }
    }
}

impl GutterWorker {
    pub(crate) fn start() -> Result<Self, strop_core::worker::Failure> {
        let (sender, messages) = mpsc::channel::<Message>();
        let (finished, done) = mpsc::channel::<()>();
        let failed = Arc::new(parking_lot::Mutex::new(None::<strop_core::worker::Failure>));
        let report = failed.clone();
        let actor = strop_core_io::worker::spawn(
            "git-gutter",
            move |outcome: Outcome<()>| {
                if let Outcome::Failed { failure, .. } = outcome {
                    *report.lock() = Some(failure);
                }
            },
            move |_token| {
                let _finished = finished;
                // a panic is recorded as a trace `Panic` event, as the join used to
                let ran = strop_core_io::shutdown::catch_reporting(
                    "git-gutter",
                    std::panic::AssertUnwindSafe(|| {
                        let mut bases = GutterBases::default();
                        while let Ok(message) = messages.recv() {
                            match message {
                                Message::Job((prepared, work)) => {
                                    prepared.run(|cancel| work(&mut bases, cancel));
                                }
                                #[cfg(test)]
                                Message::Reads(reply) => {
                                    strop_core::shutdown::send_or_shutdown(&reply, bases.reads());
                                }
                            }
                        }
                    }),
                );
                match ran {
                    Ok(()) => Outcome::Success(()),
                    Err(panic) => Outcome::failed(FailureKind::Panic, panic.message),
                }
            },
        );
        let started = failed.lock().take();
        match started {
            Some(failure) => Err(failure),
            None => Ok(Self {
                sender: Some(sender),
                done,
                _actor: actor,
            }),
        }
    }

    /// The way to queue a job from a launch closure. A worker whose thread
    /// is gone hands the job back.
    pub(crate) fn queue(&self) -> GutterQueue {
        GutterQueue(self.sender.clone())
    }

    /// Whether the worker's thread still runs.
    pub(crate) fn is_alive(&self) -> bool {
        !matches!(self.done.try_recv(), Err(mpsc::TryRecvError::Disconnected))
    }

    /// What the kept bases have read, after every job queued before.
    #[cfg(test)]
    pub(crate) fn reads(&self) -> super::bases::Reads {
        let (reply, answer) = mpsc::channel();
        self.sender
            .as_ref()
            .expect("a running worker")
            .send(Message::Reads(reply))
            .expect("the worker is alive");
        answer.recv().expect("the worker answers")
    }
}

impl Drop for GutterWorker {
    fn drop(&mut self) {
        // the queue closes; the running job was cancelled with every
        // other owned request by `Editor::drop`. The thread ends with its queue; a panic was
        // reported by the thread itself.
        self.sender = None;
        let _ended = self.done.recv_timeout(JOIN);
    }
}
