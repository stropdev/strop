//! The gutter's worker: one thread, started by the first hunk refresh,
//! that owns the kept bases (#315) and runs the hunk jobs in order. A
//! keystroke used to spawn an OS thread for its refresh; now it sends one
//! message. A job is the same prepared envelope `strop_core_io::worker::spawn` runs, so
//! the ticket, supersede and cancel rules are unchanged: a job cancelled
//! before its turn never runs and its `Cancelled` is emitted at once, and
//! the event loop never waits on the worker.

use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use strop_core::worker::{CancelToken, Outcome, PreparedWork};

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
    thread: Option<JoinHandle<()>>,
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
    pub(crate) fn start() -> std::io::Result<Self> {
        let (sender, messages) = mpsc::channel::<Message>();
        let (finished, done) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("git-gutter".into())
            .spawn(move || {
                let _finished = finished;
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
            })?;
        Ok(Self {
            sender: Some(sender),
            done,
            thread: Some(thread),
        })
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
        // other owned request by `Editor::drop`
        self.sender = None;
        if let Err(mpsc::RecvTimeoutError::Disconnected) = self.done.recv_timeout(JOIN) {
            if let Some(thread) = self.thread.take() {
                // a panic is recorded as a trace `Panic` event at the join
                strop_core_io::shutdown::join_reporting("git-gutter", thread).ok();
            }
        }
    }
}
