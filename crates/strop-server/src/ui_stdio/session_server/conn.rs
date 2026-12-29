//! One connection of a session server: what its threads tell the session's thread, and the
//! gate that keeps a displaced client's input out of the editor (`DETACH-6`).
use super::super::{
    clipboard::Clipboard,
    seam::{Arc, AtomicBool, Ordering, Thread},
    transport::{inbound, invalid, AckSlot, Inbound},
};
use crate::editor::events::{Request, RequestSender};
use std::{io, io::Read, os::unix::net::UnixStream, sync::mpsc};
use strop_bridge::{codec, wirelog::WireLog, Client};

/// How a connection ended, as its reader saw it.
pub(super) enum Leave {
    /// The end of its output, or its own `Bye`: the window went away.
    Gone,
    /// `Detach`: the client asked to close the window and keep the session.
    Detach,
    /// A message that fails a check, or a read that failed.
    Failed(io::Error),
}

/// A control request (`strop session list | stop`), answered on `reply`.
pub(super) enum Control {
    Status,
    Stop { force: bool },
}

/// A connection whose handshake succeeded, waiting to be attached.
pub(super) struct Negotiated {
    pub(super) stream: UnixStream,
    pub(super) transport: super::super::Transport,
    pub(super) number: u64,
}

pub(super) enum Event {
    Negotiated(Negotiated),
    Left {
        conn: u64,
        how: Leave,
    },
    Control {
        command: Control,
        reply: super::accept::Reply,
    },
}

/// What the helper threads hold to reach the session's thread: a message, and a wake-up.
#[derive(Clone)]
pub(super) struct Notifier {
    tx: mpsc::Sender<Event>,
    owner: Thread,
}
impl Notifier {
    pub(super) fn new(tx: mpsc::Sender<Event>) -> Self {
        Self {
            tx,
            owner: super::super::seam::current(),
        }
    }
    /// `false` when the session is gone.
    pub(super) fn send(&self, event: Event) -> bool {
        let sent = self.tx.send(event).is_ok();
        self.owner.unpark();
        sent
    }
}

/// Whether a connection's reader may still pass a request to the editor. Taking a client over
/// revokes its gate; a request the reader was in the middle of passing on lands before the
/// session looks at the next client, and nothing after it does (`quiet`).
pub(super) struct Gate {
    live: AtomicBool,
    sending: AtomicBool,
    owner: Thread,
}
pub(super) enum Passed {
    Sent,
    /// The gate was revoked: the request is dropped, the reader should stop.
    Revoked,
    /// The editor is gone.
    Closed,
}
impl Gate {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            live: AtomicBool::new(true),
            sending: AtomicBool::new(false),
            owner: super::super::seam::current(),
        })
    }
    /// Pass `request` on, unless revoked. Both stores and loads are sequentially consistent:
    /// if `revoke` is followed by a `quiet` that sees no send in progress, no later send
    /// gets through.
    pub(super) fn pass(&self, input: &RequestSender, request: Request) -> Passed {
        self.sending.store(true, Ordering::SeqCst);
        let passed = if self.live.load(Ordering::SeqCst) {
            match input.send_blocking(request) {
                Ok(()) => Passed::Sent,
                Err(_) => Passed::Closed,
            }
        } else {
            Passed::Revoked
        };
        self.sending.store(false, Ordering::SeqCst);
        self.owner.unpark();
        passed
    }
    pub(super) fn revoke(&self) {
        self.live.store(false, Ordering::SeqCst);
    }
    /// No request is being passed on right now.
    pub(super) fn quiet(&self) -> bool {
        !self.sending.load(Ordering::SeqCst)
    }
}

/// What a connection's reader needs.
pub(super) struct ReaderParts {
    pub(super) number: u64,
    pub(super) input: Box<dyn Read + Send>,
    pub(super) log: WireLog,
    pub(super) requests: RequestSender,
    pub(super) clipboard: Clipboard,
    pub(super) ack: AckSlot,
    pub(super) gate: Arc<Gate>,
    pub(super) notify: Notifier,
    /// `detach` was agreed: the client may send `Detach` (`DETACH-4`).
    pub(super) detach_agreed: bool,
    /// `open` was agreed: the client may send `Open` (`BRIDGE-4`).
    pub(super) open_agreed: bool,
}

/// Start the reader thread of an attached connection. It ends with one `Event::Left`.
pub(super) fn spawn_reader(parts: ReaderParts) -> io::Result<()> {
    super::super::seam::Builder::new()
        .name("strop-session-input".into())
        .spawn(move || {
            let notify = parts.notify.clone();
            let conn = parts.number;
            let how = read_connection(parts).unwrap_or_else(Leave::Failed);
            notify.send(Event::Left { conn, how });
        })
        .map(drop)
}

fn read_connection(mut parts: ReaderParts) -> io::Result<Leave> {
    let ack = |seq| parts.ack.publish(seq);
    while let Some(message) = codec::receive_logged::<Client>(&mut parts.input, &parts.log)? {
        let request = match inbound(message, &parts.clipboard, &ack, parts.open_agreed)? {
            Inbound::Request(request) => request,
            Inbound::Handled => continue,
            // Refused while a buffer is modified: the client stays attached and may go on.
            Inbound::Close => Request::Close,
            Inbound::Bye => return Ok(Leave::Gone),
            Inbound::Detach if parts.detach_agreed || cfg!(feature = "mutant-detach-unagreed") => {
                return Ok(Leave::Detach);
            }
            Inbound::Detach => return Err(invalid("Detach was not agreed")),
        };
        match parts.gate.pass(&parts.requests, request) {
            Passed::Sent => {}
            Passed::Revoked | Passed::Closed => return Ok(Leave::Gone),
        }
    }
    Ok(Leave::Gone)
}

#[cfg(all(test, not(strop_loom)))]
mod tests {
    use super::*;
    use crate::editor::events::{channel, Event};

    /// DETACH-6: after a take-over revokes the gate, a request of the old connection never
    /// reaches the editor, and the session can tell that none is on its way.
    #[test]
    fn a_revoked_gate_passes_nothing_on() {
        let (tx, rx) = channel();
        let input = tx.into_requests();
        let gate = Gate::new();
        assert!(matches!(gate.pass(&input, Request::Close), Passed::Sent));
        gate.revoke();
        assert!(gate.quiet());
        assert!(matches!(gate.pass(&input, Request::Close), Passed::Revoked));
        assert!(gate.quiet());
        assert!(matches!(rx.try_recv(), Ok(Event::Request(Request::Close))));
        assert!(rx.try_recv().is_err(), "the revoked request was dropped");
    }

    /// An editor that is gone ends the reader, as a revoked gate does.
    #[test]
    fn a_closed_editor_ends_the_reader() {
        let (tx, rx) = channel();
        let input = tx.into_requests();
        drop(rx);
        assert!(matches!(
            Gate::new().pass(&input, Request::Close),
            Passed::Closed
        ));
    }
}
