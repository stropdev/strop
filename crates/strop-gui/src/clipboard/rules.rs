//! What the window does with the clipboard, as pure functions: which chords paste, how a
//! read becomes a bridge message, how a failure reads. No window, no Windows API.
use std::{
    sync::{
        Condvar, Mutex,
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::Duration,
};
use strop_bridge::{
    Client, ClipboardError,
    clipboard::{Assembly, MAX_TOTAL, Refusal, is_chunked},
    codec,
    input::Input,
};

/// The keys GPUI reports for a chord, without GPUI's types.
#[derive(Clone, Copy, Default)]
pub struct Chord<'a> {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub function: bool,
    pub key: &'a str,
}
/// Ctrl+Shift+V and Shift+Insert paste. Every other chord, Ctrl+V (Visual block) and Ctrl+C
/// included, stays an editor key.
pub fn is_paste(c: Chord) -> bool {
    !c.alt
        && !c.platform
        && !c.function
        && c.shift
        && matches!((c.control, c.key), (true, "v") | (false, "insert"))
}

pub enum Request {
    /// A message for the editor, held behind any paste that came before it.
    Forward(Client),
    /// The editor asked for the clipboard (`ClipboardRead`).
    Read(u64),
    /// A paste shortcut: the clipboard goes to the editor as `Input::Paste`.
    Paste,
}
/// Where a message to the editor travels.
#[derive(Debug, PartialEq, Eq)]
pub enum Lane {
    /// Straight to the wire.
    Direct,
    /// In order with the paste shortcuts, so a key typed after one arrives after the paste.
    Ordered,
}
/// A frame acknowledgement and the messages that end the connection (`Close`, `Detach`, the
/// close of a session window, and `Bye`) never wait for a clipboard: a stalled clipboard
/// owner must not stop the editor painting or the window closing.
pub fn lane(msg: &Client) -> Lane {
    match msg {
        Client::FrameAck { .. } | Client::Close | Client::Detach | Client::Bye(_) => Lane::Direct,
        _ => Lane::Ordered,
    }
}
/// The editor's text has `\n` only; Windows text has `\r\n`.
pub fn normalize(text: String) -> String {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text
    }
}
/// What goes to the editor for a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    /// One message.
    Message(Client),
    /// A reply to the read `id` too long for one message, to go in chunks (`clipboard_chunks`).
    Chunked { id: u64, text: String },
}
/// A read of the clipboard (or of `req`'s own message) as what goes to the wire. `chunks`:
/// `clipboard_chunks` was agreed, so a text of a read over one chunk goes in pieces, up to
/// `MAX_TOTAL`.
/// `Err` only for a paste, which has no request to answer: the caller shows it. A read for
/// the editor always gets its reply, with the error inside. The refusal covers the whole
/// message, escaping included, and costs only this read, never the connection. A paste is
/// one message whatever was agreed (`Input::Paste` has no chunks).
pub fn resolve(
    req: Request,
    chunks: bool,
    read: impl FnOnce() -> Result<String, ClipboardError>,
) -> Result<Reply, ClipboardError> {
    let id = match req {
        Request::Forward(msg) => return Ok(Reply::Message(msg)),
        Request::Read(id) => Some(id),
        Request::Paste => None,
    };
    let result = read().and_then(|text| {
        let text = normalize(text);
        if let (Some(id), true) = (id, chunks && is_chunked(text.len())) {
            return if text.len() > MAX_TOTAL {
                Err(ClipboardError::TooLarge)
            } else {
                Ok(Reply::Chunked { id, text })
            };
        }
        let msg = match id {
            Some(id) => Client::ClipboardReply {
                id,
                result: Ok(text),
            },
            None => Client::Input(Input::Paste(text)),
        };
        match codec::encode(&msg) {
            Ok(_) => Ok(Reply::Message(msg)),
            Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => Err(ClipboardError::TooLarge),
            Err(e) => Err(ClipboardError::Failed(e.to_string())),
        }
    });
    match (result, id) {
        (Ok(reply), _) => Ok(reply),
        (Err(result), Some(id)) => Ok(Reply::Message(Client::ClipboardReply {
            id,
            result: Err(result),
        })),
        (Err(e), None) => Err(e),
    }
}
/// The messages of a chunked reply, one at a time: the `Begin`, then a chunk per call.
pub struct ReplyChunks {
    id: u64,
    text: String,
    at: usize,
    begun: bool,
}
impl ReplyChunks {
    pub fn new(id: u64, text: String) -> Self {
        Self {
            id,
            text,
            at: 0,
            begun: false,
        }
    }
}
impl Iterator for ReplyChunks {
    type Item = Client;
    fn next(&mut self) -> Option<Client> {
        let id = self.id;
        if !self.begun {
            self.begun = true;
            let total = u64::try_from(self.text.len()).ok()?;
            return Some(Client::ClipboardReplyBegin { id, total });
        }
        if self.at >= self.text.len() {
            return None;
        }
        let (piece, next) = strop_bridge::clipboard::next_chunk(&self.text, self.at);
        // A chunk that does not advance would send the same text for ever.
        if next <= self.at {
            return None;
        }
        self.at = next;
        Some(Client::ClipboardReplyChunk {
            id,
            text: piece.to_owned(),
        })
    }
}

/// A copy from the editor arriving in chunks (`SetClipboardBegin`, `SetClipboardChunk`):
/// at most one, and it publishes only when complete.
#[derive(Default)]
pub struct Incoming(Option<(u64, Assembly)>);
#[derive(Debug, PartialEq, Eq)]
pub enum Copied {
    /// More to come, or a message of a transfer that is not the current one.
    Nothing,
    /// The whole text: the Windows clipboard is written now.
    Publish(String),
    /// Refused: tell the editor with `SetClipboardCancel { transfer }` and the user with
    /// `copy_notice`; what had arrived is dropped.
    Refuse(u64, Refusal),
}
impl Incoming {
    /// A `Begin`. It supersedes a transfer that was unfinished: that one is dropped.
    pub fn begin(&mut self, transfer: u64, total: u64) -> Copied {
        self.0 = None;
        match Assembly::begin(total) {
            Ok(assembly) => {
                self.0 = Some((transfer, assembly));
                Copied::Nothing
            }
            Err(refusal) => Copied::Refuse(transfer, refusal),
        }
    }
    pub fn chunk(&mut self, transfer: u64, text: &str) -> Copied {
        let Some((current, assembly)) = self.0.as_mut().filter(|(t, _)| *t == transfer) else {
            return Copied::Nothing;
        };
        let current = *current;
        match assembly.push(text) {
            Ok(None) => Copied::Nothing,
            Ok(Some(whole)) => {
                self.0 = None;
                Copied::Publish(whole)
            }
            Err(refusal) => {
                self.0 = None;
                Copied::Refuse(current, refusal)
            }
        }
    }
    /// `SetClipboardCancel` from the editor, or a whole `SetClipboard` that supersedes.
    pub fn cancel(&mut self, transfer: Option<u64>) {
        if transfer.is_none_or(|t| self.0.as_ref().is_some_and(|(current, _)| *current == t)) {
            self.0 = None;
        }
    }
}
/// What the window shows when it refuses a copy from the editor.
pub fn copy_notice(refusal: Refusal) -> String {
    match refusal {
        Refusal::Total => "copy: the text is over 64 MiB".into(),
        Refusal::Chunk | Refusal::Overrun => "copy: the editor sent a malformed text".into(),
    }
}

/// How many chunks of a reply may be queued for the writer at once.
const IN_FLIGHT: usize = 1;
/// Paces a chunked reply: its chunks are queued one at a time, each after the writer took the
/// one before, so a frame acknowledgement or a key sent meanwhile waits for at most one
/// chunk, not for the whole text.
pub struct Pace {
    queued: Mutex<(usize, bool)>,
    taken: Condvar,
}
impl Pace {
    pub fn new() -> Self {
        Self {
            queued: Mutex::new((0, false)),
            taken: Condvar::new(),
        }
    }
    /// Wait until a chunk may be queued, then count it. `false`: the writer is gone, or
    /// `stop` says the reply was cancelled.
    pub fn enter(&self, stop: impl Fn() -> bool) -> bool {
        let mut state = self.queued.lock().unwrap_or_else(|p| p.into_inner());
        loop {
            if state.1 || stop() {
                return false;
            }
            if state.0 < IN_FLIGHT {
                state.0 += 1;
                return true;
            }
            // Timed, so that a cancel is seen while the writer is slow.
            state = self
                .taken
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }
    /// The writer took a chunk.
    pub fn taken(&self) {
        let mut state = self.queued.lock().unwrap_or_else(|p| p.into_inner());
        state.0 = state.0.saturating_sub(1);
        self.taken.notify_all();
    }
    /// The writer is gone: nothing more is queued.
    pub fn close(&self) {
        self.queued.lock().unwrap_or_else(|p| p.into_inner()).1 = true;
        self.taken.notify_all();
    }
}
impl Default for Pace {
    fn default() -> Self {
        Self::new()
    }
}
/// A message of a chunked reply is paced; nothing else is.
pub fn is_reply_chunk(msg: &Client) -> bool {
    matches!(msg, Client::ClipboardReplyChunk { .. })
}
/// What the window shows when a paste shortcut finds nothing to paste.
pub fn paste_notice(e: &ClipboardError) -> String {
    match e {
        ClipboardError::Unavailable => "paste: the clipboard holds no text".into(),
        ClipboardError::TooLarge => "paste: the clipboard text is over 8 MiB".into(),
        ClipboardError::Failed(why) => format!("paste: {why}"),
    }
}
/// The notice for a yank the Windows clipboard did not take.
pub fn write_notice(e: &ClipboardError) -> String {
    let why = match e {
        ClipboardError::Unavailable => "no clipboard".to_owned(),
        ClipboardError::TooLarge => "the text is too large".to_owned(),
        ClipboardError::Failed(why) => why.clone(),
    };
    format!("couldn't write the Windows clipboard: {why}")
}
/// Pauses between attempts to open the clipboard to read it: five attempts in all.
pub const READ_PAUSES: [Duration; 4] = [Duration::from_millis(10); 4];
/// Pauses between attempts to open the clipboard to write it (about 0.3 s in all, doubling):
/// another program holding it for a moment is ordinary, a yank is worth waiting for a little,
/// and the wait is on the clipboard worker, never the UI thread.
pub const WRITE_PAUSES: [Duration; 6] = [
    Duration::from_millis(5),
    Duration::from_millis(10),
    Duration::from_millis(20),
    Duration::from_millis(40),
    Duration::from_millis(80),
    Duration::from_millis(160),
];
/// Run `attempt` once, then once more after each of `pauses` (slept with `sleep`) while it
/// fails; the last failure is the answer.
pub fn retry<T, E>(
    pauses: &[Duration],
    mut sleep: impl FnMut(Duration),
    mut attempt: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut result = attempt();
    for pause in pauses {
        if result.is_ok() {
            break;
        }
        sleep(*pause);
        result = attempt();
    }
    result
}
/// The text as `CF_UNICODETEXT` wants it: UTF-16, every LF not already after a CR becomes
/// CRLF, and a closing NUL.
pub fn clipboard_words(text: &str) -> Vec<u16> {
    let mut words = Vec::with_capacity(text.len() + 1);
    let mut before = '\0';
    let mut buf = [0u16; 2];
    for c in text.chars() {
        if c == '\n' && before != '\r' {
            words.push(u16::from(b'\r'));
        }
        words.extend_from_slice(c.encode_utf16(&mut buf));
        before = c;
    }
    words.push(0);
    words
}
/// How long a paste shortcut waits for the clipboard owner before the paste is dropped.
pub const PASTE_TIMEOUT: Duration = Duration::from_secs(1);
/// The answer to a paste's read, waited for at most `limit`. The reader runs elsewhere and
/// owns the sending half: when this gives up it is dropped with the receiver, so an answer
/// that comes later has nowhere to go and can never be applied out of order.
pub fn await_read(
    answer: &Receiver<Result<String, ClipboardError>>,
    limit: Duration,
) -> Result<String, ClipboardError> {
    match answer.recv_timeout(limit) {
        Ok(read) => read,
        Err(RecvTimeoutError::Timeout) => Err(ClipboardError::Failed(
            "the clipboard owner did not answer".into(),
        )),
        Err(RecvTimeoutError::Disconnected) => {
            Err(ClipboardError::Failed("clipboard reader stopped".into()))
        }
    }
}
/// CF_UNICODETEXT is NUL-terminated UTF-16. `words` is the start of the allocation, at most
/// `allocated` words of it: no NUL inside means the text did not end in what was read.
pub fn decode_utf16(words: &[u16], allocated: usize) -> Result<String, ClipboardError> {
    let Some(end) = words.iter().position(|&unit| unit == 0) else {
        return Err(if allocated > words.len() {
            ClipboardError::TooLarge
        } else {
            ClipboardError::Failed("unterminated Unicode text".into())
        });
    };
    let text = words.get(..end).unwrap_or(words);
    String::from_utf16(text)
        .map_err(|_bad| ClipboardError::Failed("invalid clipboard UTF-16".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ok(text: &str) -> impl FnOnce() -> Result<String, ClipboardError> {
        let text = text.to_owned();
        move || Ok(text)
    }
    #[test]
    fn a_read_answers_its_own_id_with_lf_text() {
        assert_eq!(
            resolve(Request::Read(17), false, ok("a\r\nb\r\n")).unwrap(),
            Reply::Message(Client::ClipboardReply {
                id: 17,
                result: Ok("a\nb\n".into())
            })
        );
    }
    #[test]
    fn a_paste_shortcut_sends_the_text_as_a_paste() {
        assert_eq!(
            resolve(Request::Paste, true, ok("x\r\ny")).unwrap(),
            Reply::Message(Client::Input(Input::Paste("x\ny".into())))
        );
    }
    #[test]
    fn a_non_text_clipboard_is_a_typed_reply_for_a_read_and_an_error_for_a_paste() {
        let none = || Err(ClipboardError::Unavailable);
        assert_eq!(
            resolve(Request::Read(5), true, none).unwrap(),
            Reply::Message(Client::ClipboardReply {
                id: 5,
                result: Err(ClipboardError::Unavailable)
            })
        );
        assert_eq!(
            resolve(Request::Paste, true, none).unwrap_err(),
            ClipboardError::Unavailable
        );
    }
    #[test]
    fn text_that_does_not_fit_one_message_is_refused_for_that_read_only() {
        // Each backslash escapes to two bytes: the cap counts the encoded message.
        let big = || Ok("\\".repeat(codec::MAX_PAYLOAD / 2));
        assert_eq!(
            resolve(Request::Read(1), false, big).unwrap(),
            Reply::Message(Client::ClipboardReply {
                id: 1,
                result: Err(ClipboardError::TooLarge)
            })
        );
        assert_eq!(
            resolve(Request::Paste, false, big).unwrap_err(),
            ClipboardError::TooLarge
        );
        // A paste shortcut has no chunks: it is refused whatever was agreed.
        assert_eq!(
            resolve(Request::Paste, true, big).unwrap_err(),
            ClipboardError::TooLarge
        );
    }
    #[test]
    fn a_long_read_goes_in_chunks_only_when_agreed_and_up_to_the_limit() {
        let long = |n: usize| move || Ok("x".repeat(n));
        let one = strop_bridge::clipboard::CHUNK;
        assert!(matches!(
            resolve(Request::Read(2), true, long(one)).unwrap(),
            Reply::Message(Client::ClipboardReply { result: Ok(_), .. })
        ));
        assert!(matches!(
            resolve(Request::Read(2), true, long(one + 1)).unwrap(),
            Reply::Chunked { id: 2, .. }
        ));
        assert!(matches!(
            resolve(Request::Read(2), true, long(MAX_TOTAL)).unwrap(),
            Reply::Chunked { .. }
        ));
        for (chunks, n) in [(true, MAX_TOTAL + 1), (false, 9 << 20)] {
            assert_eq!(
                resolve(Request::Read(2), chunks, long(n)).unwrap(),
                Reply::Message(Client::ClipboardReply {
                    id: 2,
                    result: Err(ClipboardError::TooLarge)
                }),
                "chunks={chunks} n={n}"
            );
        }
        // the length that counts is the normalised one, as it is what goes on the wire
        let crlf = || Ok("\r\n".repeat(one / 2 + 1));
        assert!(matches!(
            resolve(Request::Read(3), true, crlf).unwrap(),
            Reply::Message(Client::ClipboardReply { result: Ok(_), .. })
        ));
    }
    #[test]
    fn a_chunked_reply_is_a_begin_then_chunks_that_join_to_the_text() {
        let text = "é€😀 line\n".repeat(400_000);
        let mut messages = ReplyChunks::new(9, text.clone());
        let Some(Client::ClipboardReplyBegin { id: 9, total }) = messages.next() else {
            panic!("no Begin first");
        };
        assert_eq!(total as usize, text.len());
        let mut joined = String::new();
        for message in messages {
            let Client::ClipboardReplyChunk { id: 9, text } = message else {
                panic!("not a chunk");
            };
            assert!(
                codec::encode(&Client::ClipboardReplyChunk {
                    id: 9,
                    text: text.clone()
                })
                .is_ok()
            );
            joined += &text;
        }
        assert!(joined == text);
    }
    #[test]
    fn a_copy_from_the_editor_publishes_only_when_whole() {
        let mut incoming = Incoming::default();
        assert_eq!(incoming.begin(4, 6), Copied::Nothing);
        assert_eq!(
            incoming.chunk(5, "zzz"),
            Copied::Nothing,
            "another transfer: ignored"
        );
        assert_eq!(incoming.chunk(4, "abc"), Copied::Nothing);
        assert_eq!(incoming.chunk(4, "def"), Copied::Publish("abcdef".into()));
        assert_eq!(
            incoming.chunk(4, "late"),
            Copied::Nothing,
            "finished: ignored"
        );
    }
    #[test]
    fn a_cancelled_or_superseded_copy_publishes_nothing() {
        let mut incoming = Incoming::default();
        incoming.begin(1, 6);
        incoming.chunk(1, "abc");
        incoming.cancel(Some(2)); // not the current one
        assert_eq!(incoming.chunk(1, "def"), Copied::Publish("abcdef".into()));
        incoming.begin(3, 6);
        incoming.chunk(3, "abc");
        incoming.cancel(Some(3));
        assert_eq!(incoming.chunk(3, "def"), Copied::Nothing);
        incoming.begin(4, 6);
        incoming.chunk(4, "abc");
        incoming.begin(5, 3); // supersedes: the partial of 4 is gone
        assert_eq!(incoming.chunk(4, "def"), Copied::Nothing);
        assert_eq!(incoming.chunk(5, "xyz"), Copied::Publish("xyz".into()));
        incoming.begin(6, 6);
        incoming.chunk(6, "abc");
        incoming.cancel(None); // a whole `SetClipboard` supersedes
        assert_eq!(incoming.chunk(6, "def"), Copied::Nothing);
    }
    #[test]
    fn a_copy_over_the_limit_or_malformed_is_refused_and_dropped() {
        let mut incoming = Incoming::default();
        assert_eq!(
            incoming.begin(1, MAX_TOTAL as u64 + 1),
            Copied::Refuse(1, Refusal::Total)
        );
        assert_eq!(incoming.chunk(1, "abc"), Copied::Nothing);
        incoming.begin(2, 3);
        assert_eq!(
            incoming.chunk(2, "abcd"),
            Copied::Refuse(2, Refusal::Overrun)
        );
        assert_eq!(
            incoming.chunk(2, "abc"),
            Copied::Nothing,
            "dropped with the refusal"
        );
        incoming.begin(3, 3);
        assert_eq!(incoming.chunk(3, ""), Copied::Refuse(3, Refusal::Chunk));
        assert!(copy_notice(Refusal::Total).contains("64 MiB"));
    }
    #[test]
    fn a_paced_reply_queues_one_chunk_until_the_writer_takes_it() {
        let pace = Pace::new();
        assert!(!pace.enter(|| true), "a cancelled reply takes no slot");
        // Cancel on the first retry, so even a lost slot cannot strand the test.
        let try_queue = || {
            let checked = std::cell::Cell::new(false);
            pace.enter(|| checked.replace(true))
        };
        assert!(try_queue(), "the first chunk can be queued");
        assert!(!try_queue(), "the second chunk must wait for the writer");
        pace.taken();
        assert!(try_queue(), "taking a chunk frees the slot");
        pace.taken();
        pace.close();
        assert!(!try_queue(), "a closed writer accepts no more chunks");
    }
    #[test]
    fn only_a_reply_chunk_is_paced() {
        assert!(is_reply_chunk(&Client::ClipboardReplyChunk {
            id: 1,
            text: "a".into()
        }));
        assert!(!is_reply_chunk(&Client::FrameAck { seq: 1 }));
        assert!(!is_reply_chunk(&Client::ClipboardReplyBegin {
            id: 1,
            total: 1
        }));
    }
    #[test]
    fn a_forwarded_message_passes_unread() {
        let never = || -> Result<String, ClipboardError> { panic!("read the clipboard") };
        assert_eq!(
            resolve(Request::Forward(Client::Focus(true)), true, never).unwrap(),
            Reply::Message(Client::Focus(true))
        );
    }
    #[test]
    fn acks_and_closes_skip_the_paste_queue_and_keys_do_not() {
        assert_eq!(lane(&Client::FrameAck { seq: 1 }), Lane::Direct);
        assert_eq!(lane(&Client::Close), Lane::Direct);
        assert_eq!(lane(&Client::Detach), Lane::Direct);
        assert_eq!(
            lane(&Client::Bye(strop_bridge::Bye::new(
                strop_bridge::ByeKind::Quit,
                ""
            ))),
            Lane::Direct
        );
        assert_eq!(lane(&Client::Focus(true)), Lane::Ordered);
        assert_eq!(lane(&Client::Resize { cols: 1, rows: 1 }), Lane::Ordered);
    }
    #[test]
    fn only_the_two_paste_chords_are_reserved() {
        for (key, control, shift, want) in [
            ("v", true, true, true),
            ("insert", false, true, true),
            ("v", true, false, false),
            ("v", false, true, false),
            ("c", true, true, false),
            ("c", true, false, false),
            ("insert", true, true, false),
            ("insert", false, false, false),
        ] {
            let c = Chord {
                control,
                shift,
                key,
                ..Chord::default()
            };
            assert_eq!(is_paste(c), want, "{key} ctrl={control} shift={shift}");
        }
        for c in [
            Chord {
                alt: true,
                ..paste()
            },
            Chord {
                platform: true,
                ..paste()
            },
            Chord {
                function: true,
                ..paste()
            },
        ] {
            assert!(!is_paste(c));
        }
    }
    fn paste() -> Chord<'static> {
        Chord {
            control: true,
            shift: true,
            key: "v",
            ..Chord::default()
        }
    }
    #[test]
    fn utf16_text_stops_at_the_nul_and_says_why_it_cannot() {
        let words: Vec<u16> = "héllo\r\n".encode_utf16().chain([0, 7]).collect();
        assert_eq!(decode_utf16(&words, words.len()).unwrap(), "héllo\r\n");
        let open: Vec<u16> = "ab".encode_utf16().collect();
        assert_eq!(
            decode_utf16(&open, 99).unwrap_err(),
            ClipboardError::TooLarge
        );
        assert!(matches!(
            decode_utf16(&open, 2).unwrap_err(),
            ClipboardError::Failed(_)
        ));
        assert!(matches!(
            decode_utf16(&[0xD800, 0], 2).unwrap_err(),
            ClipboardError::Failed(_)
        ));
    }
    #[test]
    fn every_paste_failure_has_a_distinct_notice() {
        let notices = [
            paste_notice(&ClipboardError::Unavailable),
            paste_notice(&ClipboardError::TooLarge),
            paste_notice(&ClipboardError::Failed("busy".into())),
        ];
        assert!(notices[2].contains("busy"));
        assert!(notices[0] != notices[1] && notices[1] != notices[2]);
    }
    #[test]
    fn a_paste_read_is_bounded_and_a_late_answer_has_nowhere_to_go() {
        let (tx, rx) = std::sync::mpsc::channel();
        let quick = Duration::from_millis(20);
        assert!(matches!(
            await_read(&rx, quick).unwrap_err(),
            ClipboardError::Failed(why) if why.contains("did not answer")
        ));
        drop(rx);
        assert!(tx.send(Ok("late".into())).is_err());
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Ok("on time".into())).unwrap();
        assert_eq!(await_read(&rx, quick).unwrap(), "on time");
        drop(tx);
        assert!(matches!(
            await_read(&rx, quick).unwrap_err(),
            ClipboardError::Failed(_)
        ));
    }
    #[test]
    fn a_write_notice_names_the_reason() {
        let n = write_notice(&ClipboardError::Failed("Access is denied.".into()));
        assert_eq!(n, "couldn't write the Windows clipboard: Access is denied.");
    }
    #[test]
    fn the_retry_stops_at_the_first_success_and_sleeps_between_attempts() {
        let mut slept = Vec::new();
        let mut calls = 0;
        let got = retry(
            &WRITE_PAUSES,
            |d| slept.push(d),
            || {
                calls += 1;
                if calls < 3 { Err("busy") } else { Ok(calls) }
            },
        );
        assert_eq!(got, Ok(3));
        assert_eq!(slept, WRITE_PAUSES[..2]);
    }
    #[test]
    fn the_retry_is_bounded_and_returns_the_last_failure() {
        let mut slept = Duration::ZERO;
        let mut calls = 0;
        let got: Result<(), u32> = retry(
            &WRITE_PAUSES,
            |d| slept += d,
            || {
                calls += 1;
                Err(calls)
            },
        );
        assert_eq!(got, Err(7));
        assert!(slept <= Duration::from_millis(400), "{slept:?}");
        let mut reads = 0;
        let last = retry(
            &READ_PAUSES,
            |_| {},
            || -> Result<(), ()> {
                reads += 1;
                Err(())
            },
        );
        assert_eq!(last, Err(()));
        assert_eq!(reads, 5, "reading keeps its five attempts");
    }
    #[test]
    fn a_success_the_first_time_never_sleeps() {
        let got: Result<u8, ()> = retry(&WRITE_PAUSES, |_| panic!("slept"), || Ok(1));
        assert_eq!(got, Ok(1));
    }
    #[test]
    fn the_clipboard_words_are_crlf_utf16_with_a_nul() {
        let w = |s: &str| {
            let words = clipboard_words(s);
            String::from_utf16_lossy(&words[..words.len() - 1])
        };
        assert_eq!(w("a\nb"), "a\r\nb");
        assert_eq!(w("a\r\nb"), "a\r\nb");
        assert_eq!(w("\n\n"), "\r\n\r\n");
        assert_eq!(w("é😀"), "é😀");
        assert_eq!(clipboard_words(""), [0]);
        assert_eq!(clipboard_words("😀").len(), 3);
    }
}
