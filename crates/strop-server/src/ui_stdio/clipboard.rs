//! One editor clipboard ticket is outstanding. Replies bypass the editor
//! queue: the existing worker turns the reply into the ordinary clipboard event.
//! With `clipboard_chunks` a reply may arrive in pieces, which the reader thread appends
//! to the ticket (`strop_bridge::clipboard::Assembly`); nothing is answered before the
//! last one, and a transfer that stops for 2 s fails the read.
use super::{
    copy::Copier,
    seam::{self, Arc, Condvar, Mutex, MutexGuard, Thread},
    transport::Writer,
};
use crate::editor::ClipboardSource;
use std::{
    io,
    time::{Duration, Instant},
};
use strop_bridge::{
    clipboard::{Assembly, Refusal, Ticket},
    ClipboardError, Server,
};
use strop_core::worker::{FailureKind, Outcome};
use tauten::cap::MonotonicClock;

type Reply = Result<String, ClipboardError>;
/// How long a read waits for its reply, and then for each next chunk of it.
const PATIENCE: Duration = Duration::from_secs(2);
struct Read {
    id: u64,
    announce: bool,
    /// The chunks of its reply so far, once it began.
    incoming: Option<Assembly>,
    /// The last sign of life: the ask, then the reply's `Begin` and each chunk.
    touched: Instant,
}
struct State {
    ticket: Ticket,
    read: Option<Read>,
    /// `clipboard_chunks` was agreed with the attached client.
    chunks: bool,
    /// Whether the attached client can answer `Server::ClipboardRead` (#1148).
    can_read: bool,
    /// A read the editor gave up on, for `ClipboardReadCancel`.
    cancel: Option<u64>,
    /// A copy the client refused (`SetClipboardCancel`), for the copier.
    refused: Option<u64>,
    /// The reply to the ticket just answered, for its waiting worker.
    answer: Option<(u64, Reply)>,
    closed: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            ticket: Ticket::default(),
            read: None,
            chunks: false,
            can_read: true,
            cancel: None,
            refused: None,
            answer: None,
            closed: false,
        }
    }
}
#[derive(Clone)]
pub(super) struct Clipboard {
    state: Arc<Mutex<State>>,
    answered: Arc<Condvar>,
    owner: Thread,
    clock: MonotonicClock,
}
impl Clipboard {
    pub(crate) fn new(clock: MonotonicClock) -> Self {
        Self {
            state: Default::default(),
            answered: Arc::new(Condvar::new()),
            owner: seam::current(),
            clock,
        }
    }
    fn state(&self) -> io::Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|poisoned| {
            io::Error::other(format!("bridge clipboard state poisoned: {poisoned}"))
        })
    }
    pub(crate) fn take_request(&self) -> io::Result<Option<u64>> {
        Ok(self
            .state()?
            .read
            .as_mut()
            .and_then(|r| std::mem::take(&mut r.announce).then_some(r.id)))
    }
    /// What the clipboard owes the client before the editor takes more turns: the read it
    /// asks, the read it gave up on, and a copy the client refused (`true` when it was the
    /// copier's current one, which the user is to be told).
    pub(crate) fn service(&self, writer: &mut Writer, copier: &mut Copier) -> io::Result<bool> {
        let ask = self.take_request()?;
        let (cancel, refused) = {
            let mut state = self.state()?;
            (state.cancel.take(), state.refused.take())
        };
        if let Some(id) = ask {
            writer.queue(&Server::ClipboardRead { id })?;
        }
        if let Some(id) = cancel {
            writer.queue(&Server::ClipboardReadCancel { id })?;
        }
        Ok(refused.is_some_and(|transfer| copier.refused(transfer)))
    }
    fn wake(&self) {
        self.owner.unpark();
    }
    /// A reply that arrives in pieces begins (`ClipboardReplyBegin`). One for another read
    /// is stale and ignored; one with a total the editor refuses fails this read.
    pub(crate) fn reply_begin(&self, id: u64, total: u64) -> io::Result<()> {
        let mut state = self.state()?;
        agreed(&state)?;
        let Some(read) = state.read.as_mut().filter(|r| r.id == id) else {
            return Ok(());
        };
        let refused = match Assembly::begin(total) {
            Ok(assembly) => {
                // A second Begin supersedes: what the first had is dropped.
                read.incoming = Some(assembly);
                read.touched = self.clock.now();
                return Ok(());
            }
            Err(refusal) => refusal,
        };
        self.give_up(state, id, refused);
        Ok(())
    }
    /// The next chunk of the reply to read `id`; the last one answers the read.
    pub(crate) fn reply_chunk(&self, id: u64, text: &str) -> io::Result<()> {
        let mut state = self.state()?;
        agreed(&state)?;
        let Some(read) = state.read.as_mut().filter(|r| r.id == id) else {
            return Ok(());
        };
        let Some(assembly) = read.incoming.as_mut() else {
            return Ok(()); // a chunk of nothing that began
        };
        match assembly.push(text) {
            Ok(None) => read.touched = self.clock.now(),
            Ok(Some(whole)) => {
                if state.ticket.accept_reply(id) {
                    state.read = None;
                    state.answer = Some((id, Ok(whole)));
                    self.answered.notify_all();
                }
            }
            Err(refusal) => self.give_up(state, id, refusal),
        }
        Ok(())
    }
    /// The reply to read `id` is refused: that read fails with a message, and the client is
    /// told to stop sending. The partial text goes with the ticket.
    fn give_up(&self, mut state: MutexGuard<'_, State>, id: u64, refusal: Refusal) {
        let _ = state.ticket.abort_read();
        state.read = None;
        state.cancel = Some(id);
        state.answer = Some((
            id,
            Err(match refusal {
                Refusal::Total => ClipboardError::TooLarge,
                Refusal::Chunk | Refusal::Overrun => {
                    ClipboardError::Failed(refusal.message().into())
                }
            }),
        ));
        self.answered.notify_all();
        drop(state);
        // The owner learns of the cancel at its next turn, which this wake brings on. Never
        // with the lock held (see `request`).
        self.wake();
    }
    /// The client refuses the copy `transfer` (`SetClipboardCancel`).
    pub(crate) fn refuse_copy(&self, transfer: u64) -> io::Result<()> {
        let mut state = self.state()?;
        agreed(&state)?;
        state.refused = Some(transfer);
        drop(state);
        self.wake();
        Ok(())
    }
    pub(crate) fn reply(&self, id: u64, result: Reply) -> io::Result<()> {
        let mut state = self.state()?;
        if state.ticket.accept_reply(id) {
            state.read = None;
            state.answer = Some((id, result)); /* a timed-out worker never takes it */
            self.answered.notify_all();
        }
        Ok(())
    }
    pub(crate) fn close(&self) -> io::Result<()> {
        let mut state = self.state()?;
        state.closed = true;
        let _ = state.ticket.abort_read();
        state.read = None;
        state.cancel = None;
        state.refused = None;
        self.answered.notify_all();
        Ok(())
    }
    /// A new client is attached: reads are asked of it again. The ids go on from where they
    /// were, so an answer of an earlier client never fits a new ticket.
    /// `chunks`: `clipboard_chunks` was agreed with it.
    /// `can_read`: false for write-only OSC-52 TUI clients (#1148).
    pub(crate) fn reopen(&self, chunks: bool, can_read: bool) -> io::Result<()> {
        let mut state = self.state()?;
        state.closed = false;
        state.chunks = chunks;
        state.can_read = can_read;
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
            if !state.can_read {
                return Ok(Err(ClipboardError::Unavailable));
            }
            if state.ticket.pending().is_some() {
                return Err(io::Error::other("clipboard read already pending"));
            }
            let id = state
                .ticket
                .begin_read()
                .ok_or_else(|| io::Error::other("clipboard IDs exhausted"))?;
            state.answer = None;
            state.read = Some(Read {
                id,
                announce: true,
                incoming: None,
                touched: self.clock.now(),
            });
            id
        };
        // Never while holding the lock: a wake-up must not reach a thread that
        // is blocked on it (loom's unpark would run it without the lock).
        self.owner.unpark();
        let mut state = self.state()?;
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
            // From the last sign of life, so a transfer that goes on is not cut at 2 s.
            let deadline = state
                .read
                .as_ref()
                .filter(|r| r.id == id)
                .map_or_else(|| self.clock.now(), |r| r.touched + PATIENCE);
            let left = deadline.saturating_duration_since(self.clock.now());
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
        let mut stopped = false;
        if state.read.as_ref().is_some_and(|r| r.id == id) {
            let _ = state.ticket.abort_read();
            state.read = None;
            // Still unanswered: a client that is sending the reply is told to stop.
            if state.chunks && !state.closed && outcome.is_err() {
                state.cancel = Some(id);
                stopped = true;
            }
        }
        drop(state);
        if stopped {
            self.wake();
        }
        outcome
    }
}
/// A chunk message from a client that did not agree `clipboard_chunks` ends the connection,
/// as `Detach` does (BRIDGE-4).
fn agreed(state: &State) -> io::Result<()> {
    if state.chunks {
        Ok(())
    } else {
        Err(super::transport::invalid("clipboard_chunks was not agreed"))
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
                "clipboard reply is too large for the bridge",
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
            let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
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
            let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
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
            let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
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

#[cfg(all(test, not(strop_loom)))]
mod tests {
    use super::*;
    use std::thread;

    fn kind_of(outcome: Outcome<String>) -> FailureKind {
        match outcome {
            Outcome::Failed { failure, .. } => failure.kind,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    /// A read running on its own thread, and the id it announced.
    fn pending(clip: &Clipboard) -> (thread::JoinHandle<Outcome<String>>, u64) {
        let reader = clip.clone();
        let handle = thread::spawn(move || reader.read());
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if let Some(id) = clip.take_request().unwrap() {
                return (handle, id);
            }
            assert!(Instant::now() < deadline, "no request was announced");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_reply_for_the_ticket_is_the_read() {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        let (handle, id) = pending(&clip);
        assert_eq!(id, 1);
        assert_eq!(clip.take_request().unwrap(), None, "announced once");
        clip.reply(id + 1, Ok("other".into())).unwrap();
        clip.reply(id, Ok("hello".into())).unwrap();
        assert!(matches!(handle.join().unwrap(), Outcome::Success(t) if t == "hello"));
        // the next ticket has the next id
        let (handle, id) = pending(&clip);
        assert_eq!(id, 2);
        clip.reply(id, Err(ClipboardError::Unavailable)).unwrap();
        assert_eq!(kind_of(handle.join().unwrap()), FailureKind::Unavailable);
    }

    #[test]
    fn an_answer_for_another_ticket_is_not_taken_for_this_one() {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        let (handle, id) = pending(&clip);
        {
            let mut state = clip.state().unwrap();
            state.answer = Some((id + 7, Ok("stale".into())));
            clip.answered.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while clip.state().unwrap().answer.is_some() {
            assert!(Instant::now() < deadline, "the waiter never looked");
            thread::sleep(Duration::from_millis(1));
        }
        clip.reply(id, Ok("fresh".into())).unwrap();
        assert!(matches!(handle.join().unwrap(), Outcome::Success(t) if t == "fresh"));
    }

    #[test]
    fn a_failed_reply_keeps_its_kind() {
        for (error, kind) in [
            (ClipboardError::Failed("boom".into()), FailureKind::Io),
            (ClipboardError::TooLarge, FailureKind::InvalidInput),
        ] {
            let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
            let (handle, id) = pending(&clip);
            clip.reply(id, Err(error)).unwrap();
            assert_eq!(kind_of(handle.join().unwrap()), kind);
        }
    }

    #[test]
    fn closing_ends_a_waiting_read_and_refuses_the_next() {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        let (handle, _) = pending(&clip);
        clip.close().unwrap();
        assert_eq!(kind_of(handle.join().unwrap()), FailureKind::Disconnected);
        assert_eq!(kind_of(clip.read()), FailureKind::Disconnected);
        assert!(clip.state().unwrap().closed);
        assert!(clip.state().unwrap().read.is_none());
    }

    #[test]
    fn a_second_read_while_one_is_pending_is_refused() {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        let (handle, id) = pending(&clip);
        assert_eq!(kind_of(clip.read()), FailureKind::Io);
        clip.reply(id, Ok("x".into())).unwrap();
        assert!(matches!(handle.join().unwrap(), Outcome::Success(_)));
    }

    #[test]
    fn an_unanswered_read_times_out_and_frees_the_ticket() {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        let started = Instant::now();
        assert_eq!(kind_of(clip.read()), FailureKind::Wait);
        assert!(started.elapsed() >= Duration::from_millis(1900));
        assert!(clip.state().unwrap().read.is_none());
        // a late reply is dropped, and the next read is not blocked by the old ticket
        clip.reply(1, Ok("late".into())).unwrap();
        assert!(clip.state().unwrap().answer.is_none());
    }

    fn chunked() -> Clipboard {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        clip.reopen(true, true).unwrap();
        clip
    }
    fn whole(handle: thread::JoinHandle<Outcome<String>>) -> String {
        match handle.join().unwrap() {
            Outcome::Success(text) => text,
            other => panic!("expected the text, got {other:?}"),
        }
    }

    #[test]
    fn a_chunked_reply_answers_the_read_with_the_whole_text() {
        let clip = chunked();
        let (handle, id) = pending(&clip);
        clip.reply_begin(id + 1, 4).unwrap(); // another read: ignored
        clip.reply_chunk(id + 1, "zz").unwrap();
        clip.reply_begin(id, 6).unwrap();
        clip.reply_chunk(id, "abc").unwrap();
        assert!(
            clip.state().unwrap().answer.is_none(),
            "not before the last chunk"
        );
        clip.reply_chunk(id, "dé").unwrap();
        assert_eq!(whole(handle), "abcdé");
    }

    #[test]
    fn a_reply_over_the_limit_fails_the_read_and_cancels_it() {
        let clip = chunked();
        let (handle, id) = pending(&clip);
        clip.reply_begin(id, strop_bridge::clipboard::MAX_TOTAL as u64 + 1)
            .unwrap();
        assert_eq!(kind_of(handle.join().unwrap()), FailureKind::InvalidInput);
        assert_eq!(clip.state().unwrap().cancel, Some(id));
        // the client's chunks, already on the pipe, find no ticket
        clip.reply_chunk(id, "late").unwrap();
        assert!(clip.state().unwrap().answer.is_none());
    }

    #[test]
    fn a_chunk_past_the_total_fails_the_read_and_nothing_is_published() {
        let clip = chunked();
        let (handle, id) = pending(&clip);
        clip.reply_begin(id, 3).unwrap();
        clip.reply_chunk(id, "ab").unwrap();
        clip.reply_chunk(id, "cd").unwrap();
        assert_eq!(kind_of(handle.join().unwrap()), FailureKind::Io);
        assert_eq!(clip.state().unwrap().cancel, Some(id));
    }

    #[test]
    fn a_reply_that_stops_midway_times_out_and_is_cancelled() {
        let clip = chunked();
        let (handle, id) = pending(&clip);
        clip.reply_begin(id, 9).unwrap();
        clip.reply_chunk(id, "abc").unwrap();
        assert_eq!(kind_of(handle.join().unwrap()), FailureKind::Wait);
        assert_eq!(
            clip.state().unwrap().cancel,
            Some(id),
            "the client is told to stop"
        );
        clip.reply_chunk(id, "def").unwrap(); // a late chunk is dropped
        assert!(clip.state().unwrap().answer.is_none());
        // the next read is not answered by the old partial
        let (handle, next) = pending(&clip);
        clip.reply(next, Ok("fresh".into())).unwrap();
        assert_eq!(whole(handle), "fresh");
    }

    #[test]
    fn a_second_begin_drops_the_first_partial() {
        let clip = chunked();
        let (handle, id) = pending(&clip);
        clip.reply_begin(id, 4).unwrap();
        clip.reply_chunk(id, "xx").unwrap();
        clip.reply_begin(id, 4).unwrap();
        clip.reply_chunk(id, "ab").unwrap();
        clip.reply_chunk(id, "cd").unwrap();
        assert_eq!(whole(handle), "abcd");
    }

    #[test]
    fn closing_drops_a_partial_reply() {
        let clip = chunked();
        let (handle, id) = pending(&clip);
        clip.reply_begin(id, 4).unwrap();
        clip.reply_chunk(id, "ab").unwrap();
        clip.close().unwrap();
        assert_eq!(kind_of(handle.join().unwrap()), FailureKind::Disconnected);
        assert_eq!(clip.state().unwrap().cancel, None, "nobody to tell");
    }

    #[test]
    fn a_chunk_message_without_the_capability_ends_the_connection() {
        let clip = Clipboard::new(strop_host::cap::mint_host_caps().clock);
        assert!(clip.reply_begin(1, 4).is_err());
        assert!(clip.reply_chunk(1, "a").is_err());
        assert!(clip.refuse_copy(1).is_err());
    }
}
