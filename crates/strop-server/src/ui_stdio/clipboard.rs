//! One editor clipboard ticket is outstanding. Replies bypass the editor
//! queue: the existing worker turns the reply into the ordinary clipboard event.
use super::seam::{self, Arc, Condvar, Mutex, MutexGuard, Thread};
use crate::editor::ClipboardSource;
use std::{
    io,
    time::{Duration, Instant},
};
use strop_bridge::ClipboardError;
use strop_core::worker::{FailureKind, Outcome};

type Reply = Result<String, ClipboardError>;
struct Read {
    id: u64,
    announce: bool,
}
#[derive(Default)]
struct State {
    last: u64,
    read: Option<Read>,
    /// The reply to the ticket just answered, for its waiting worker.
    answer: Option<(u64, Reply)>,
    closed: bool,
}
#[derive(Clone)]
pub(super) struct Clipboard {
    state: Arc<Mutex<State>>,
    answered: Arc<Condvar>,
    owner: Thread,
}
impl Clipboard {
    pub fn new() -> Self {
        Self {
            state: Default::default(),
            answered: Arc::new(Condvar::new()),
            owner: seam::current(),
        }
    }
    fn state(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|poisoned| {
                io::Error::other(format!("bridge clipboard state poisoned: {poisoned}"))
            })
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
            state.read = None;
            state.answer = Some((id, result)); /* a timed-out worker never takes it */
            self.answered.notify_all();
        }
        Ok(())
    }
    pub fn close(&self) -> io::Result<()> {
        let mut state = self.state()?;
        state.closed = true;
        state.read = None;
        self.answered.notify_all();
        Ok(())
    }
    fn request(&self) -> io::Result<Reply> {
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
            state.answer = None;
            state.read = Some(Read { id, announce: true });
            id
        };
        // Never while holding the lock: a wake-up must not reach a thread that
        // is blocked on it (loom's unpark would run it without the lock).
        self.owner.unpark();
        let mut state = self.state()?;
        let deadline = Instant::now() + Duration::from_secs(2);
        let outcome = loop {
            match state.answer.take() {
                Some((answered, reply)) if answered == id => break Ok(reply),
                _ => {}
            }
            if state.closed {
                break Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "clipboard client disconnected",
                ));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "clipboard read timed out",
                ));
            }
            state = self
                .answered
                .wait_timeout(state, left)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        };
        if state.read.as_ref().is_some_and(|r| r.id == id) {
            state.read = None;
        }
        outcome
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

/// Loom campaigns (#516) over the real ticket: one outstanding, a reply for
/// any other id dropped, close waking the waiter, the owner woken by a request.
#[cfg(all(test, strop_loom))]
mod loom_tests {
    use super::*;

    fn model(body: impl Fn() + Sync + Send + 'static) {
        let mut builder = loom::model::Builder::new();
        builder.preemption_bound = Some(3);
        builder.check(body);
    }
    /// The editor loop's side: parked until a request is announced.
    fn announced(clip: &Clipboard) -> u64 {
        loop {
            if let Some(id) = clip.take_request().unwrap() {
                return id;
            }
            loom::thread::park();
        }
    }
    fn text(reply: io::Result<Reply>) -> String {
        reply.unwrap().unwrap()
    }

    #[test]
    fn loom_clipboard_reply_for_another_id_is_dropped() {
        model(|| {
            let clip = Clipboard::new();
            let worker = {
                let clip = clip.clone();
                loom::thread::spawn(move || clip.request())
            };
            let id = announced(&clip);
            clip.reply(id + 5, Ok("stale".into())).unwrap();
            clip.reply(id, Ok("fresh".into())).unwrap();
            assert_eq!(text(worker.join().unwrap()), "fresh");
        });
    }

    #[test]
    fn loom_clipboard_late_duplicate_never_answers_the_next_ticket() {
        model(|| {
            let clip = Clipboard::new();
            let worker = {
                let clip = clip.clone();
                loom::thread::spawn(move || (text(clip.request()), text(clip.request())))
            };
            let first = announced(&clip);
            clip.reply(first, Ok("a".into())).unwrap();
            clip.reply(first, Ok("duplicate".into())).unwrap();
            let second = announced(&clip);
            assert_eq!(second, first + 1, "one ticket at a time, ids in order");
            clip.reply(second, Ok("b".into())).unwrap();
            assert_eq!(worker.join().unwrap(), ("a".into(), "b".into()));
        });
    }

    #[test]
    fn loom_clipboard_close_wakes_the_waiter() {
        model(|| {
            let clip = Clipboard::new();
            let worker = {
                let clip = clip.clone();
                loom::thread::spawn(move || clip.request())
            };
            clip.close().unwrap();
            let error = worker.join().unwrap().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
            assert_eq!(
                clip.request().unwrap_err().kind(),
                io::ErrorKind::BrokenPipe,
                "a closed clipboard takes no new ticket"
            );
        });
    }
}
