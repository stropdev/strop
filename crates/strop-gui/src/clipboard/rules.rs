//! What the window does with the clipboard, as pure functions: which chords paste, how a
//! read becomes a bridge message, how a failure reads. No window, no Windows API.
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::Duration,
};
use strop_bridge::{Client, ClipboardError, codec, input::Input};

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
/// A frame acknowledgement, a `Close` and a `Bye` never wait for a clipboard: a stalled
/// clipboard owner must not stop the editor painting or the window closing.
pub fn lane(msg: &Client) -> Lane {
    match msg {
        Client::FrameAck { .. } | Client::Close | Client::Bye(_) => Lane::Direct,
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
/// A read of the clipboard (or of `req`'s own message) as the message for the wire.
/// `Err` only for a paste, which has no request to answer: the caller shows it. A read for
/// the editor always gets its reply, with the error inside. The refusal covers the whole
/// message, escaping included, and costs only this read, never the connection.
pub fn resolve(
    req: Request,
    read: impl FnOnce() -> Result<String, ClipboardError>,
) -> Result<Client, ClipboardError> {
    let id = match req {
        Request::Forward(msg) => return Ok(msg),
        Request::Read(id) => Some(id),
        Request::Paste => None,
    };
    let result = read().and_then(|text| {
        let text = normalize(text);
        let msg = match id {
            Some(id) => Client::ClipboardReply {
                id,
                result: Ok(text),
            },
            None => Client::Input(Input::Paste(text)),
        };
        match codec::encode(&msg) {
            Ok(_) => Ok(msg),
            Err(e) if e.kind() == std::io::ErrorKind::FileTooLarge => Err(ClipboardError::TooLarge),
            Err(e) => Err(ClipboardError::Failed(e.to_string())),
        }
    });
    match (result, id) {
        (Ok(msg), _) => Ok(msg),
        (Err(result), Some(id)) => Ok(Client::ClipboardReply {
            id,
            result: Err(result),
        }),
        (Err(e), None) => Err(e),
    }
}
/// What the window shows when a paste shortcut finds nothing to paste.
pub fn paste_notice(e: &ClipboardError) -> String {
    match e {
        ClipboardError::Unavailable => "paste: the clipboard holds no text".into(),
        ClipboardError::TooLarge => "paste: the clipboard text is over 8 MiB".into(),
        ClipboardError::Failed(why) => format!("paste: {why}"),
    }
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
            resolve(Request::Read(17), ok("a\r\nb\r\n")).unwrap(),
            Client::ClipboardReply {
                id: 17,
                result: Ok("a\nb\n".into())
            }
        );
    }
    #[test]
    fn a_paste_shortcut_sends_the_text_as_a_paste() {
        assert_eq!(
            resolve(Request::Paste, ok("x\r\ny")).unwrap(),
            Client::Input(Input::Paste("x\ny".into()))
        );
    }
    #[test]
    fn a_non_text_clipboard_is_a_typed_reply_for_a_read_and_an_error_for_a_paste() {
        let none = || Err(ClipboardError::Unavailable);
        assert_eq!(
            resolve(Request::Read(5), none).unwrap(),
            Client::ClipboardReply {
                id: 5,
                result: Err(ClipboardError::Unavailable)
            }
        );
        assert_eq!(
            resolve(Request::Paste, none).unwrap_err(),
            ClipboardError::Unavailable
        );
    }
    #[test]
    fn text_that_does_not_fit_one_message_is_refused_for_that_read_only() {
        // Each backslash escapes to two bytes: the cap counts the encoded message.
        let big = || Ok("\\".repeat(codec::MAX_PAYLOAD / 2));
        assert_eq!(
            resolve(Request::Read(1), big).unwrap(),
            Client::ClipboardReply {
                id: 1,
                result: Err(ClipboardError::TooLarge)
            }
        );
        assert_eq!(
            resolve(Request::Paste, big).unwrap_err(),
            ClipboardError::TooLarge
        );
    }
    #[test]
    fn a_forwarded_message_passes_unread() {
        let never = || -> Result<String, ClipboardError> { panic!("read the clipboard") };
        assert_eq!(
            resolve(Request::Forward(Client::Focus(true)), never).unwrap(),
            Client::Focus(true)
        );
    }
    #[test]
    fn acks_and_closes_skip_the_paste_queue_and_keys_do_not() {
        assert_eq!(lane(&Client::FrameAck { seq: 1 }), Lane::Direct);
        assert_eq!(lane(&Client::Close), Lane::Direct);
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
}
