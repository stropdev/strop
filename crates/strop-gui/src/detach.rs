//! Detach and reattach, the window's side (docs/specs/bridge.md, "Detach and reattach"). Pure
//! decisions, no window and no WSL: which message closing sends, and what each `Bye` means.
use crate::startup::with_details;
use strop_bridge::{Bye, ByeKind, Capability, Client};

/// The capabilities the window names: `detach` only with a session, since only then can it
/// send `Detach` and show `Bye(Detached)`.
pub fn capabilities(session: bool) -> Vec<Capability> {
    let mut list = vec![
        Capability::Title,
        Capability::Theme,
        Capability::MouseCapture,
        Capability::Open,
        Capability::ClipboardChunks,
    ];
    if session {
        list.push(Capability::Detach);
    }
    list
}

/// What the close button and Alt+F4 send. With a session the window leaves and the session
/// goes on; otherwise `Close` asks the editor to quit, as before.
pub fn close_message(session: bool) -> Client {
    if session {
        Client::Detach
    } else {
        Client::Close
    }
}

/// The last message after a failure the window met. `Close` would end a session that is
/// meant to outlive its window, so a session says `Bye(Failed)`, which only detaches.
pub fn failure_message(session: bool, error: &str) -> Client {
    if session {
        Client::Bye(Bye::new(ByeKind::Failed, error))
    } else {
        Client::Close
    }
}

/// What the window does with the server's `Bye`.
#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    /// Close the window.
    Close,
    /// Stay open and say why: another window took the session.
    Displaced(String),
    /// A failure to show.
    Failed(String),
}

/// The kind decides, the detail is only shown (BRIDGE-11). `Detached` after our own `Detach`
/// is the answer to it; any other `Detached` is a take-over.
pub fn ending(bye: &Bye, asked_to_detach: bool) -> Ending {
    match bye.kind {
        ByeKind::Quit => Ending::Close,
        ByeKind::Detached if asked_to_detach => Ending::Close,
        ByeKind::Detached => Ending::Displaced(with_details(
            "This session was opened in another window. Reopen strop here to take it back.".into(),
            bye.detail.trim(),
        )),
        ByeKind::Mismatch | ByeKind::Failed => Ending::Failed(bye.detail.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_session_names_detach() {
        assert!(capabilities(true).contains(&Capability::Detach));
        assert!(!capabilities(false).contains(&Capability::Detach));
        assert_eq!(capabilities(false).len(), 5);
        assert!(capabilities(false).contains(&Capability::ClipboardChunks));
    }
    #[test]
    fn closing_detaches_in_a_session_and_quits_otherwise() {
        assert_eq!(close_message(true), Client::Detach);
        assert_eq!(close_message(false), Client::Close);
    }
    #[test]
    fn a_failure_never_asks_a_session_to_quit() {
        assert_eq!(failure_message(false, "x"), Client::Close);
        assert_eq!(
            failure_message(true, "x"),
            Client::Bye(Bye::new(ByeKind::Failed, "x"))
        );
    }
    #[test]
    fn each_bye_is_presented_by_its_kind() {
        let bye = |kind, detail| Bye::new(kind, detail);
        assert_eq!(ending(&bye(ByeKind::Quit, "q"), false), Ending::Close);
        assert_eq!(ending(&bye(ByeKind::Detached, ""), true), Ending::Close);
        let Ending::Displaced(m) = ending(&bye(ByeKind::Detached, "attached elsewhere"), false)
        else {
            panic!("a take-over is shown")
        };
        assert!(
            m.starts_with("This session was opened in another window."),
            "{m}"
        );
        assert!(m.ends_with("Details: attached elsewhere"), "{m}");
        assert_eq!(
            ending(&bye(ByeKind::Failed, "boom"), true),
            Ending::Failed("boom".into())
        );
        assert_eq!(
            ending(&bye(ByeKind::Mismatch, "old"), false),
            Ending::Failed("old".into())
        );
    }
}
