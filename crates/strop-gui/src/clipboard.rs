//! The Windows clipboard, read off the UI thread. A clipboard owner that renders its data
//! on demand can stall `GetClipboardData` (GPUI's own read is synchronous on Windows), so
//! reads run on workers. Messages to the editor stay in order behind a paste shortcut, whose
//! read is dropped with a notice if the owner is silent for 1 s (`PASTE_TIMEOUT`); a
//! register read the editor asked for runs on its own lane, so keys keep flowing while it
//! waits (the editor gives up on it after 2 s, BRIDGE-9). Writes use GPUI, which already
//! converts LF to CRLF for CF_UNICODETEXT on Windows. The rules are in `rules`.
pub mod rules;
use crate::session::Update;
use rules::{Chord, PASTE_TIMEOUT, Request, await_read, paste_notice, resolve};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use strop_bridge::{Client, ClipboardError};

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
}
impl Clipboard {
    pub fn new(wire: mpsc::Sender<Client>, updates: async_channel::Sender<Update>) -> Self {
        Self::with_reader(wire, updates, PASTE_TIMEOUT, native::read)
    }
    fn with_reader(
        wire: mpsc::Sender<Client>,
        updates: async_channel::Sender<Update>,
        paste_timeout: Duration,
        read: impl FnMut() -> Result<String, ClipboardError> + Send + 'static,
    ) -> Self {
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
            ordered: worker(
                wire.clone(),
                updates.clone(),
                bounded(shared.clone(), paste_timeout),
            ),
            reads: worker(wire, updates, move || shared()),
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
fn worker(
    wire: mpsc::Sender<Client>,
    updates: async_channel::Sender<Update>,
    mut read: impl FnMut() -> Result<String, ClipboardError> + Send + 'static,
) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for req in rx {
            match resolve(req, &mut read) {
                Ok(msg) => {
                    if wire.send(msg).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    // The window is gone: so is the reason to show anything.
                    if updates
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
mod native {
    use super::rules::decode_utf16;
    use std::{ffi::c_void, thread, time::Duration};
    use strop_bridge::{ClipboardError, codec::MAX_PAYLOAD};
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
    // words cover every text that can fit one message; one more tells it did not.
    const WORDS: usize = 2 * MAX_PAYLOAD + 1;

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
    pub fn read() -> Result<String, ClipboardError> {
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
        // SAFETY: the lock gives `GlobalSize` readable bytes at `ptr`; an HGLOBAL is
        // suitably aligned for u16, and `allocated` words never exceed those bytes.
        let words = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), allocated.min(WORDS)) };
        decode_utf16(words, allocated)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const LONG: Duration = Duration::from_secs(30);
    /// How long a test waits for something that must happen: only a failure waits it out.
    const WAIT: Duration = Duration::from_secs(10);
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
        let clipboard = Clipboard::with_reader(wire, updates, LONG, move || {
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
        let clipboard = Clipboard::with_reader(wire, updates, LONG, || Ok("p".into()));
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
        let clipboard =
            Clipboard::with_reader(wire, updates, LONG, || Err(ClipboardError::Unavailable));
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
        let clipboard =
            Clipboard::with_reader(wire, updates, Duration::from_millis(50), move || {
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
        let clipboard = Clipboard::with_reader(wire, updates, Duration::from_secs(10), || {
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
}
