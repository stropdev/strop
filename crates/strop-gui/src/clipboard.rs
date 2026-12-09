//! A delayed-rendering clipboard owner can stall GetClipboardData. Resolve
//! reads on one worker; ordinary input stays behind earlier paste shortcuts,
//! while frame acknowledgements never wait on the clipboard.
use crate::session::Update;
use std::{sync::mpsc, thread};
use strop_bridge::{Client, ClipboardError, codec, input::Input};

pub enum Request {
    Forward(Client),
    Read(u64),
    Paste,
}
pub fn shortcut(k: &gpui::KeyDownEvent) -> bool {
    let m = k.keystroke.modifiers;
    !m.alt
        && !m.platform
        && !m.function
        && m.shift
        && matches!(
            (m.control, k.keystroke.key.as_str()),
            (true, "v") | (false, "insert")
        )
}
pub fn worker(
    wire: mpsc::Sender<Client>,
    updates: async_channel::Sender<Update>,
) -> mpsc::Sender<Request> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for req in rx {
            let msg = match resolve(req, native::read) {
                Ok(msg) => msg,
                Err(e) => {
                    if updates
                        .send_blocking(Update::Notice(format!("paste: {e:?}")))
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
            };
            if wire.send(msg).is_err() {
                break;
            }
        }
    });
    tx
}
pub(super) fn resolve(
    req: Request,
    read: impl FnOnce() -> Result<String, ClipboardError>,
) -> Result<Client, ClipboardError> {
    let wrap = |text: String| match req {
        Request::Read(id) => Client::ClipboardReply {
            id,
            result: Ok(text),
        },
        _ => Client::Input(Input::Paste(text)),
    };
    if let Request::Forward(msg) = req {
        return Ok(msg);
    }
    let result = read().and_then(|s| {
        let msg = wrap(if s.contains("\r\n") {
            s.replace("\r\n", "\n")
        } else {
            s
        });
        // JSON escaping counts towards the v1 cap too. Refuse only the read,
        // not the bridge connection. No packet content is ever logged.
        codec::encode(&msg).map_err(|e| match e.kind() {
            std::io::ErrorKind::FileTooLarge => ClipboardError::TooLarge,
            _ => ClipboardError::Failed(e.to_string()),
        })?;
        Ok(msg)
    });
    match (result, req) {
        (Err(e), Request::Read(id)) => Ok(Client::ClipboardReply { id, result: Err(e) }),
        (other, _) => other,
    }
}
mod native {
    use strop_bridge::{ClipboardError, codec::MAX_PAYLOAD};
    use windows_sys::Win32::System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT};
    pub fn read() -> Result<String, ClipboardError> {
        fn failure() -> ClipboardError {
            ClipboardError::Failed(std::io::Error::last_os_error().to_string())
        }
        // This worker owns the open/close pair. Request only Unicode text:
        // copying image data merely to discover that it isn't text is costly.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) == 0 {
                return Err(failure());
            }
            struct Open;
            impl Drop for Open {
                fn drop(&mut self) {
                    unsafe {
                        CloseClipboard();
                    }
                }
            }
            let _open = Open;
            if IsClipboardFormatAvailable(CF_UNICODETEXT.into()) == 0 {
                return Err(ClipboardError::Unavailable);
            }
            let handle = GetClipboardData(CF_UNICODETEXT.into());
            if handle.is_null() {
                return Err(failure());
            }
            let len = GlobalSize(handle) / 2;
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                return Err(failure());
            }
            struct Lock(*mut std::ffi::c_void);
            impl Drop for Lock {
                fn drop(&mut self) {
                    unsafe {
                        GlobalUnlock(self.0);
                    }
                }
            }
            let _lock = Lock(handle);
            // CF_UNICODETEXT is an aligned HGLOBAL of NUL-terminated UTF-16;
            // bound the scan by the locked allocation before looking for NUL.
            // CRLF may normalize to one byte, so allow two words per wire byte.
            let words = std::slice::from_raw_parts(ptr.cast::<u16>(), len.min(2 * MAX_PAYLOAD + 1));
            let Some(end) = words.iter().position(|&u| u == 0) else {
                return Err(if len > 2 * MAX_PAYLOAD {
                    ClipboardError::TooLarge
                } else {
                    ClipboardError::Failed("unterminated Unicode text".into())
                });
            };
            String::from_utf16(&words[..end])
                .map_err(|_| ClipboardError::Failed("invalid clipboard UTF-16".into()))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fake_clipboard_replies_to_its_id_and_shortcuts_paste() {
        let read = || Ok("a\r\nb".to_owned());
        assert_eq!(
            resolve(Request::Read(17), read).unwrap(),
            Client::ClipboardReply {
                id: 17,
                result: Ok("a\nb".into())
            }
        );
        assert_eq!(
            resolve(Request::Paste, read).unwrap(),
            Client::Input(Input::Paste("a\nb".into()))
        );
        assert_eq!(
            resolve(Request::Read(5), || Err(ClipboardError::Unavailable)).unwrap(),
            Client::ClipboardReply {
                id: 5,
                result: Err(ClipboardError::Unavailable)
            }
        );
        assert_eq!(
            resolve(Request::Read(1), || Ok("\\".repeat(codec::MAX_PAYLOAD / 2))).unwrap(),
            Client::ClipboardReply {
                id: 1,
                result: Err(ClipboardError::TooLarge)
            }
        );
    }
    #[test]
    fn only_the_two_paste_chords_are_reserved() {
        for (key, ctrl, shift, want) in [
            ("v", true, true, true),
            ("insert", false, true, true),
            ("v", true, false, false),
            ("c", true, true, false),
            ("c", true, false, false),
            ("insert", true, true, false),
        ] {
            let k = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke {
                    key: key.into(),
                    key_char: None,
                    modifiers: gpui::Modifiers {
                        control: ctrl,
                        shift,
                        ..Default::default()
                    },
                },
                is_held: false,
                prefer_character_input: false,
            };
            assert_eq!(shortcut(&k), want);
        }
    }
}
