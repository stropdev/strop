//! One editor clipboard ticket is outstanding. Replies bypass the editor
//! queue: the existing worker turns the reply into the ordinary clipboard event.
use crate::editor::ClipboardSource;
use std::{
    io,
    sync::{mpsc, Arc, Mutex, MutexGuard},
    thread::Thread,
    time::Duration,
};
use strop_bridge::ClipboardError;
use strop_core::worker::{FailureKind, Outcome};

type Reply = Result<String, ClipboardError>;
struct Read {
    id: u64,
    announce: bool,
    reply: mpsc::Sender<Reply>,
}
#[derive(Default)]
struct State {
    last: u64,
    read: Option<Read>,
    closed: bool,
}
#[derive(Clone)]
pub(super) struct Clipboard {
    state: Arc<Mutex<State>>,
    owner: Thread,
}
impl Clipboard {
    pub fn new() -> Self {
        Self {
            state: Default::default(),
            owner: std::thread::current(),
        }
    }
    fn state(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("bridge clipboard state poisoned"))
    }
    pub fn take_request(&self) -> io::Result<Option<u64>> {
        Ok(self
            .state()?
            .read
            .as_mut()
            .and_then(|r| std::mem::take(&mut r.announce).then_some(r.id)))
    }
    pub fn reply(&self, id: u64, result: Reply) -> io::Result<()> {
        let mut state = self.state()?;
        if state.read.as_ref().is_some_and(|r| r.id == id) {
            if let Some(r) = state.read.take() {
                let _ = r.reply.send(result); /* timed-out worker no longer needs it */
            }
        }
        Ok(())
    }
    pub fn close(&self) -> io::Result<()> {
        let mut state = self.state()?;
        state.closed = true;
        state.read = None;
        Ok(())
    }
    fn request(&self) -> io::Result<Reply> {
        let (tx, rx) = mpsc::channel();
        let id = {
            let mut state = self.state()?;
            if state.closed {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "clipboard client disconnected",
                ));
            }
            if state.read.is_some() {
                return Err(io::Error::other("clipboard read already pending"));
            }
            let id = state
                .last
                .checked_add(1)
                .ok_or_else(|| io::Error::other("clipboard IDs exhausted"))?;
            state.last = id;
            state.read = Some(Read {
                id,
                announce: true,
                reply: tx,
            });
            id
        };
        self.owner.unpark();
        let result = rx.recv_timeout(Duration::from_secs(2));
        let mut state = self.state()?;
        if state.read.as_ref().is_some_and(|r| r.id == id) {
            state.read = None;
        }
        result.map_err(|err| match err {
            mpsc::RecvTimeoutError::Timeout => {
                io::Error::new(io::ErrorKind::TimedOut, "clipboard read timed out")
            }
            mpsc::RecvTimeoutError::Disconnected => {
                io::Error::new(io::ErrorKind::BrokenPipe, "clipboard client disconnected")
            }
        })
    }
}
impl ClipboardSource for Clipboard {
    fn read(&self) -> Outcome<String> {
        match self.request() {
            Ok(Ok(text)) => Outcome::Success(text),
            Ok(Err(ClipboardError::Failed(msg))) => Outcome::failed(FailureKind::Io, msg),
            Ok(Err(ClipboardError::Unavailable)) => {
                Outcome::failed(FailureKind::Unavailable, "client clipboard unavailable")
            }
            Ok(Err(ClipboardError::TooLarge)) => Outcome::failed(
                FailureKind::InvalidInput,
                "clipboard reply exceeds bridge limit",
            ),
            Err(e) => Outcome::failed(
                match e.kind() {
                    io::ErrorKind::TimedOut => FailureKind::Wait,
                    io::ErrorKind::BrokenPipe => FailureKind::Disconnected,
                    _ => FailureKind::Io,
                },
                e.to_string(),
            ),
        }
    }
}
