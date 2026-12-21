//! The Windows clipboard, read off the UI thread. A clipboard owner that renders its data
//! on demand can stall `GetClipboardData` (GPUI's own read is synchronous on Windows), so
//! reads run on workers. Messages to the editor stay in order behind a paste shortcut, whose
//! read is dropped with a notice if the owner is silent for 1 s (`PASTE_TIMEOUT`); a
//! register read the editor asked for runs on its own lane, so keys keep flowing while it
//! waits (the editor gives up on it after 2 s, BRIDGE-9). Writes use GPUI, which already
//! converts LF to CRLF for CF_UNICODETEXT on Windows. A register read of more than one
//! chunk goes in pieces when `clipboard_chunks` was agreed: one chunk is queued for the writer
//! at a time (`wire`), so keys and acknowledgements wait for at most a chunk, never for the
//! whole text. The rules are in `rules`.
pub mod rules;
use crate::session::Update;
use rules::{
    Chord, PASTE_TIMEOUT, Pace, Reply, ReplyChunks, Request, await_read, is_reply_chunk,
    paste_notice, resolve,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use strop_bridge::{Client, ClipboardError};

/// The channel to the writer thread. A thread between the two paces the chunks of a reply:
/// it hands the writer one message at a time and counts a chunk as taken when the writer has
/// it (`Pace`). Everything else passes through in the order it was sent.
pub fn wire() -> (mpsc::Sender<Client>, mpsc::Receiver<Client>, Arc<Pace>) {
    let (tx, queue) = mpsc::channel();
    let (out, rx) = mpsc::sync_channel(0);
    let pace = Arc::new(Pace::new());
    let pacer = pace.clone();
    thread::spawn(move || {
        for msg in queue {
            let chunk = is_reply_chunk(&msg);
            if out.send(msg).is_err() {
                break;
            }
            if chunk {
                pacer.taken();
            }
        }
        pacer.close();
    });
    (tx, rx, pace)
}

pub fn is_paste_shortcut(k: &gpui::KeyDownEvent) -> bool {
    let m = k.keystroke.modifiers;
    rules::is_paste(Chord {
        control: m.control,
        alt: m.alt,
        shift: m.shift,
        platform: m.platform,
        function: m.function,
        key: &k.keystroke.key,
    })
}
pub struct Clipboard {
    ordered: mpsc::Sender<Request>,
    reads: mpsc::Sender<Request>,
    /// `clipboard_chunks` was agreed.
    chunks: Arc<AtomicBool>,
    /// The newest read the editor stopped waiting for.
    cancelled: Arc<AtomicU64>,
}
impl Clipboard {
    pub fn new(
        wire: mpsc::Sender<Client>,
        pace: Arc<Pace>,
        updates: async_channel::Sender<Update>,
    ) -> Self {
        let chunks = Arc::new(AtomicBool::new(false));
        let limit = chunks.clone();
        Self::with_reader(wire, pace, chunks, updates, PASTE_TIMEOUT, move || {
            native::read(limit.load(Ordering::Acquire))
        })
    }
    /// The editor and the window agreed `clipboard_chunks`.
    pub fn agree_chunks(&self) {
        self.chunks.store(true, Ordering::Release);
    }
    /// The editor stopped waiting for the reply to read `id` (`ClipboardReadCancel`): a reply
    /// that is being sent stops at its next chunk.
    pub fn cancel_read(&self, id: u64) {
        self.cancelled.fetch_max(id, Ordering::AcqRel);
    }
    fn with_reader(
        wire: mpsc::Sender<Client>,
        pace: Arc<Pace>,
        chunks: Arc<AtomicBool>,
        updates: async_channel::Sender<Update>,
        paste_timeout: Duration,
        read: impl FnMut() -> Result<String, ClipboardError> + Send + 'static,
    ) -> Self {
        let cancelled = Arc::new(AtomicU64::new(0));
        let lane = |read: Box<dyn FnMut() -> Result<String, ClipboardError> + Send>| {
            worker(Lane {
                wire: wire.clone(),
                updates: updates.clone(),
                pace: pace.clone(),
                chunks: chunks.clone(),
                cancelled: cancelled.clone(),
                read,
            })
        };
        // OpenClipboard is exclusive: the two lanes take turns at the native read, but
        // neither waits for anything else (not for non-clipboard input, acks or paint).
        let read = Arc::new(Mutex::new(read));
        let shared: Arc<Reader> = Arc::new(move || {
            let mut reader = read
                .lock()
                .map_err(|_poisoned| ClipboardError::Failed("clipboard reader stopped".into()))?;
            reader()
        });
        Self {
            ordered: lane(Box::new(bounded(shared.clone(), paste_timeout))),
            reads: lane(Box::new(move || shared())),
            chunks: chunks.clone(),
            cancelled: cancelled.clone(),
        }
    }
    pub fn send(&self, req: Request) -> Result<(), mpsc::SendError<Request>> {
        match req {
            Request::Read(_) => &self.reads,
            Request::Forward(_) | Request::Paste => &self.ordered,
        }
        .send(req)
    }
}
type Reader = dyn Fn() -> Result<String, ClipboardError> + Send + Sync;
/// A read that gives up after `limit`, for the ordered lane: a paste shortcut must not hold
/// the keys behind it for ever. The read runs on its own thread and answers over a channel
/// that dies with the wait, so an answer after the limit is discarded, never applied late.
fn bounded(
    read: Arc<Reader>,
    limit: Duration,
) -> impl FnMut() -> Result<String, ClipboardError> + Send + 'static {
    move || {
        let (answer, wait) = mpsc::channel();
        let read = read.clone();
        thread::spawn(move || {
            // The waiter is gone when it timed out: the late answer is dropped here.
            answer.send(read()).ok();
        });
        await_read(&wait, limit)
    }
}
/// What one lane's thread works with.
struct Lane {
    wire: mpsc::Sender<Client>,
    updates: async_channel::Sender<Update>,
    pace: Arc<Pace>,
    chunks: Arc<AtomicBool>,
    cancelled: Arc<AtomicU64>,
    read: Box<dyn FnMut() -> Result<String, ClipboardError> + Send>,
}
fn worker(mut lane: Lane) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel();
    let events = lane.updates.clone();
    crate::session::watched("clipboard worker", &events, move || {
        for req in rx {
            let chunks = lane.chunks.load(Ordering::Acquire);
            match resolve(req, chunks, &mut lane.read) {
                Ok(Reply::Message(msg)) => {
                    if lane.wire.send(msg).is_err() {
                        break;
                    }
                }
                Ok(Reply::Chunked { id, text }) => {
                    if !send_chunked(&lane, id, text) {
                        break;
                    }
                }
                Err(e) => {
                    // The window is gone: so is the reason to show anything.
                    if lane
                        .updates
                        .send_blocking(Update::Notice(paste_notice(&e)))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
    tx
}
/// Send a reply in chunks, one queued at a time. It stops at once when the editor cancels the
/// read (`ClipboardReadCancel`). `false`: the writer is gone.
fn send_chunked(lane: &Lane, id: u64, text: String) -> bool {
    let stopped = || lane.cancelled.load(Ordering::Acquire) >= id;
    for msg in ReplyChunks::new(id, text) {
        if is_reply_chunk(&msg) && !lane.pace.enter(stopped) {
            return stopped();
        }
        if stopped() {
            return true;
        }
        if lane.wire.send(msg).is_err() {
            return false;
        }
    }
    true
}
mod native {
    use super::rules::decode_utf16;
    use std::{ffi::c_void, thread, time::Duration};
    use strop_bridge::{ClipboardError, clipboard::MAX_TOTAL, codec::MAX_PAYLOAD};
    use windows_sys::Win32::System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    };
    // Another program holding the clipboard for a moment is ordinary: try a few times.
    const ATTEMPTS: u32 = 5;
    const PAUSE: Duration = Duration::from_millis(10);
    // A word of UTF-16 is at least one byte of UTF-8 (and CRLF shrinks), so this many
    // words cover every text that can fit `limit` bytes; one more tells it did not.
    const fn word_limit(limit: usize) -> usize {
        2 * limit + 1
    }

    fn failure() -> ClipboardError {
        ClipboardError::Failed(std::io::Error::last_os_error().to_string())
    }
    struct Open;
    impl Open {
        fn acquire() -> Result<Self, ClipboardError> {
            for attempt in 1..=ATTEMPTS {
                // SAFETY: a null owner window opens the clipboard for this thread; the
                // `Drop` below closes it on the same thread.
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Ok(Self);
                }
                if attempt < ATTEMPTS {
                    thread::sleep(PAUSE);
                }
            }
            Err(failure())
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: only `acquire` makes an `Open`, after OpenClipboard succeeded here.
            let closed = unsafe { CloseClipboard() };
            debug_assert!(closed != 0, "CloseClipboard failed");
        }
    }
    struct Locked(*mut c_void);
    impl Drop for Locked {
        fn drop(&mut self) {
            // SAFETY: the handle was locked by `read` and is unlocked once, here.
            // GlobalUnlock reports 0 both for "now unlocked" and for failure.
            unsafe { GlobalUnlock(self.0) };
        }
    }
    /// The clipboard's Unicode text, CRLF still in it. Only the text format is asked for:
    /// copying image data merely to find it is not text is costly.
    pub fn read(chunks: bool) -> Result<String, ClipboardError> {
        let _open = Open::acquire()?;
        // SAFETY: the clipboard is open on this thread (`_open`).
        if unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } == 0 {
            return Err(ClipboardError::Unavailable);
        }
        // SAFETY: as above. The handle is owned by the clipboard: never freed here.
        let handle = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
        if handle.is_null() {
            return Err(failure());
        }
        // SAFETY: `handle` is the clipboard's global memory, valid while it stays open.
        let allocated = unsafe { GlobalSize(handle) } / 2;
        // SAFETY: as above.
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return Err(failure());
        }
        let _locked = Locked(handle);
        let limit = word_limit(if chunks { MAX_TOTAL } else { MAX_PAYLOAD });
        // SAFETY: the lock gives `GlobalSize` readable bytes at `ptr`; an HGLOBAL is
        // suitably aligned for u16, and `allocated` words never exceed those bytes.
        let words = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), allocated.min(limit)) };
        decode_utf16(words, allocated)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const LONG: Duration = Duration::from_secs(30);
    /// How long a test waits for something that must happen: only a failure waits it out.
    const WAIT: Duration = Duration::from_secs(10);
    /// A clipboard on `wire` as it was before chunks, whose reader is `read`.
    fn with_reader(
        wire: mpsc::Sender<Client>,
        updates: async_channel::Sender<Update>,
        paste_timeout: Duration,
        read: impl FnMut() -> Result<String, ClipboardError> + Send + 'static,
    ) -> Clipboard {
        Clipboard::with_reader(
            wire,
            Arc::new(Pace::new()),
            Arc::new(AtomicBool::new(false)),
            updates,
            paste_timeout,
            read,
        )
    }
    fn got<T>(rx: &mpsc::Receiver<T>) -> T {
        rx.recv_timeout(WAIT).expect("nothing arrived in time")
    }
    /// The next update; the clipboard worker keeps the channel open, so a missing
    /// notice would otherwise wait forever.
    fn update(rx: &async_channel::Receiver<Update>) -> Update {
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            match rx.try_recv() {
                Ok(update) => return update,
                Err(async_channel::TryRecvError::Closed) => panic!("the worker ended"),
                Err(async_channel::TryRecvError::Empty) => {
                    assert!(std::time::Instant::now() < deadline, "no update in time");
                    thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }
    #[test]
    fn a_delayed_register_read_does_not_hold_later_user_input() {
        let (wire, rx) = mpsc::channel();
        let (updates, _) = async_channel::bounded(1);
        let (entered, started) = mpsc::channel();
        let (finish, wait) = mpsc::channel();
        let clipboard = with_reader(wire, updates, LONG, move || {
            entered.send(()).unwrap();
            wait.recv().unwrap();
            Ok("late".into())
        });
        clipboard.send(Request::Read(7)).unwrap();
        got(&started);
        clipboard
            .send(Request::Forward(Client::Focus(false)))
            .unwrap();
        assert_eq!(got(&rx), Client::Focus(false));
        finish.send(()).unwrap();
        assert_eq!(
            got(&rx),
            Client::ClipboardReply {
                id: 7,
                result: Ok("late".into())
            }
        );
    }
    #[test]
    fn keys_after_a_paste_shortcut_arrive_after_the_paste() {
        let (wire, rx) = mpsc::channel();
        let (updates, _) = async_channel::bounded(1);
        let clipboard = with_reader(wire, updates, LONG, || Ok("p".into()));
        clipboard.send(Request::Paste).unwrap();
        clipboard
            .send(Request::Forward(Client::Focus(true)))
            .unwrap();
        let paste = got(&rx);
        assert!(matches!(paste, Client::Input(_)), "{paste:?}");
        assert_eq!(got(&rx), Client::Focus(true));
    }
    #[test]
    fn a_paste_that_finds_no_text_shows_a_notice_and_sends_nothing() {
        let (wire, rx) = mpsc::channel();
        let (updates, notices) = async_channel::bounded(1);
        let clipboard = with_reader(wire, updates, LONG, || Err(ClipboardError::Unavailable));
        clipboard.send(Request::Paste).unwrap();
        let Update::Notice(text) = update(&notices) else {
            panic!("expected a notice")
        };
        assert!(text.contains("no text"), "{text}");
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn a_paste_the_owner_never_answers_is_dropped_and_later_keys_follow_in_order() {
        let (wire, rx) = mpsc::channel();
        let (updates, notices) = async_channel::bounded(1);
        let (entered, started) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let clipboard = with_reader(wire, updates, Duration::from_millis(50), move || {
            entered.send(()).unwrap();
            held.recv().ok();
            Ok("too late".into())
        });
        clipboard.send(Request::Paste).unwrap();
        clipboard
            .send(Request::Forward(Client::Focus(true)))
            .unwrap();
        clipboard
            .send(Request::Forward(Client::Focus(false)))
            .unwrap();
        got(&started);
        let Update::Notice(text) = update(&notices) else {
            panic!("expected a notice")
        };
        assert!(text.contains("did not answer"), "{text}");
        assert_eq!(got(&rx), Client::Focus(true));
        assert_eq!(got(&rx), Client::Focus(false));
        // The owner finally answers: nothing is pasted.
        release.send(()).unwrap();
        clipboard
            .send(Request::Forward(Client::Focus(true)))
            .unwrap();
        assert_eq!(got(&rx), Client::Focus(true));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn a_slow_paste_that_answers_in_time_is_pasted_in_order() {
        let (wire, rx) = mpsc::channel();
        let (updates, notices) = async_channel::bounded(1);
        let clipboard = with_reader(wire, updates, Duration::from_secs(10), || {
            thread::sleep(Duration::from_millis(100));
            Ok("slow".into())
        });
        clipboard.send(Request::Paste).unwrap();
        clipboard
            .send(Request::Forward(Client::Focus(true)))
            .unwrap();
        assert_eq!(
            got(&rx),
            Client::Input(strop_bridge::input::Input::Paste("slow".into()))
        );
        assert_eq!(got(&rx), Client::Focus(true));
        assert!(notices.try_recv().is_err());
    }
    /// A clipboard on a paced `wire` that agreed chunks, answering reads with `text`.
    fn chunked(text: String) -> (Clipboard, mpsc::Sender<Client>, mpsc::Receiver<Client>) {
        let (tx, rx, pace) = wire();
        let (updates, _) = async_channel::bounded(1);
        let chunks = Arc::new(AtomicBool::new(true));
        let clipboard =
            Clipboard::with_reader(tx.clone(), pace, chunks, updates, LONG, move || {
                Ok(text.clone())
            });
        (clipboard, tx, rx)
    }
    #[test]
    fn a_chunked_reply_does_not_hold_back_an_acknowledgement() {
        let text = "x".repeat(6 << 20);
        let (clipboard, tx, rx) = chunked(text.clone());
        clipboard.send(Request::Read(7)).unwrap();
        assert_eq!(
            got(&rx),
            Client::ClipboardReplyBegin {
                id: 7,
                total: text.len() as u64
            }
        );
        let Client::ClipboardReplyChunk { text: first, .. } = got(&rx) else {
            panic!("not a chunk")
        };
        // A window that paints while it sends: the acknowledgement goes after at most the
        // chunk already queued, not after the other four.
        tx.send(Client::FrameAck { seq: 1 }).unwrap();
        let mut joined = first;
        let mut chunks_before_ack = 1;
        loop {
            match got(&rx) {
                Client::FrameAck { seq: 1 } => break,
                Client::ClipboardReplyChunk { text, .. } => {
                    joined += &text;
                    chunks_before_ack += 1;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(
            chunks_before_ack <= 3,
            "{chunks_before_ack} chunks went first"
        );
        while joined.len() < text.len() {
            let Client::ClipboardReplyChunk { text, .. } = got(&rx) else {
                panic!("not a chunk")
            };
            joined += &text;
        }
        assert!(joined == text, "the chunks do not join to the text");
    }
    #[test]
    fn a_cancelled_reply_stops_sending() {
        let (clipboard, _tx, rx) = chunked("y".repeat(8 << 20));
        clipboard.send(Request::Read(3)).unwrap();
        assert!(matches!(
            got(&rx),
            Client::ClipboardReplyBegin { id: 3, .. }
        ));
        assert!(matches!(
            got(&rx),
            Client::ClipboardReplyChunk { id: 3, .. }
        ));
        clipboard.cancel_read(3);
        // at most the chunk already handed over; then nothing
        let mut more = 0;
        while rx.recv_timeout(Duration::from_millis(300)).is_ok() {
            more += 1;
            assert!(more <= 2, "the reply went on after the cancel");
        }
        // the next read is not stopped by the old cancel
        clipboard.send(Request::Read(4)).unwrap();
        assert!(matches!(
            got(&rx),
            Client::ClipboardReplyBegin { id: 4, .. }
        ));
        assert!(matches!(
            got(&rx),
            Client::ClipboardReplyChunk { id: 4, .. }
        ));
    }
    #[test]
    fn without_the_capability_a_long_read_is_refused_whole() {
        let (wire, rx) = mpsc::channel();
        let (updates, _) = async_channel::bounded(1);
        let clipboard = with_reader(wire, updates, LONG, || Ok("z".repeat(9 << 20)));
        clipboard.send(Request::Read(5)).unwrap();
        assert_eq!(
            got(&rx),
            Client::ClipboardReply {
                id: 5,
                result: Err(ClipboardError::TooLarge)
            }
        );
    }
}
