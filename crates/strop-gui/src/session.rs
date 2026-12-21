//! One reader owns the child's output. The UI applies frames before acking;
//! only the independent writer may wait for the child to consume an input.
use crate::{
    clipboard::rules::{Copied, Incoming, copy_notice},
    detach::{self, Ending},
    platform,
    settings::Settings,
    startup,
};
use std::{
    ffi::OsString,
    io::{self, BufReader, Read, Write},
    process::{Child, ExitStatus},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use strop_bridge::{Agreed, Capability, Client, Frame, Hello, Server, codec};

pub enum Update {
    Frame(Frame),
    ClipboardRead(u64),
    SetClipboard(String),
    /// `clipboard_chunks` was agreed: the first update, before any clipboard message.
    ChunksAgreed,
    /// The editor stopped waiting for the reply to read `id`.
    CancelRead(u64),
    /// A copy in chunks that the window refuses (`transfer`), and what to tell the user.
    RefuseCopy(u64, String),
    /// A message for the window's strip, from a worker that has no window.
    Notice(String),
    /// Another window took the session (`Bye(Detached)` we did not ask for): stay open and say so.
    Displaced(String),
    Quit,
    Error(String),
}
/// What `run` needs of the editor's process, so a test can stand in for WSL.
pub trait Process {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>>;
    fn kill(&mut self) -> io::Result<()>;
    fn wait(&mut self) -> io::Result<ExitStatus>;
}
impl Process for Child {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        Child::try_wait(self)
    }
    fn kill(&mut self) -> io::Result<()> {
        Child::kill(self)
    }
    fn wait(&mut self) -> io::Result<ExitStatus> {
        Child::wait(self)
    }
}
/// A launched editor: its process and the three streams.
pub struct Launched {
    process: Box<dyn Process + Send>,
    stdout: Box<dyn Read + Send>,
    stdin: Box<dyn Write + Send>,
    stderr: Box<dyn Read + Send>,
}
fn launched(mut child: Child) -> Result<Launched, String> {
    Ok(Launched {
        stderr: Box::new(child.stderr.take().ok_or("missing WSL stderr")?),
        stdout: Box::new(child.stdout.take().ok_or("missing WSL stdout")?),
        stdin: Box::new(child.stdin.take().ok_or("missing WSL stdin")?),
        process: Box::new(child),
    })
}
/// How long a session may take to end once its window is gone, before the editor is killed
/// (#1016): the editor answers `Detach` or `Close` at once unless it is hung.
pub const GRACE: Duration = Duration::from_secs(2);
/// How long the kill itself may take to end the session before the window gives up on it.
pub const AFTER_KILL: Duration = Duration::from_secs(1);

/// The editor's process, shared so the window's thread can kill it while the session's
/// thread is blocked reading from it.
type Slot = Arc<Mutex<Option<Box<dyn Process + Send>>>>;
fn locked(slot: &Slot) -> MutexGuard<'_, Option<Box<dyn Process + Send>>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}
/// Run `f` on the editor's process.
fn with_process<T>(
    slot: &Slot,
    f: impl FnOnce(&mut dyn Process) -> io::Result<T>,
) -> Result<T, String> {
    match locked(slot).as_mut() {
        Some(process) => f(process.as_mut()).map_err(|e| e.to_string()),
        None => Err("the editor process is missing".into()),
    }
}

/// The session's thread, as the window's thread sees it.
pub struct Supervisor {
    process: Slot,
    /// Never sent on: it disconnects when the session's thread ends, however it ends.
    ended: mpsc::Receiver<()>,
}
/// How the session ended once its window was gone.
#[derive(Debug, PartialEq, Eq)]
pub enum Shutdown {
    /// By itself, within the grace period.
    Ended,
    /// After the editor was killed.
    Killed,
    /// It did not end even then: the window stops waiting for it.
    Abandoned,
}
impl Supervisor {
    /// Wait for the session to end: `grace` as it is, then kill the editor and wait
    /// `after_kill` for the session to see it go. Both waits are on the thread's own end, so
    /// a session that ends at once costs nothing.
    pub fn shut_down(&self, grace: Duration, after_kill: Duration) -> Shutdown {
        if self.over(grace) {
            return Shutdown::Ended;
        }
        // The session's thread holds the lock only while it waits for an editor that is
        // already leaving; then there is nothing left to kill.
        let mut guard = match self.process.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return self.after_kill(after_kill),
        };
        if let Some(process) = guard.as_mut() {
            crate::shutdown::delivered(process.kill());
        }
        drop(guard);
        self.after_kill(after_kill)
    }
    fn after_kill(&self, wait: Duration) -> Shutdown {
        if self.over(wait) {
            Shutdown::Killed
        } else {
            Shutdown::Abandoned
        }
    }
    fn over(&self, wait: Duration) -> bool {
        matches!(
            self.ended.recv_timeout(wait),
            Err(mpsc::RecvTimeoutError::Disconnected)
        )
    }
}

/// Start `body` on a thread of this name. A panic in it is the thread's death, which nothing
/// else would show: it becomes a fatal error on the strip (the panic hook has already put it
/// in the crash log, with this thread's name).
pub fn watched(
    name: &'static str,
    events: &async_channel::Sender<Update>,
    body: impl FnOnce() + Send + 'static,
) {
    let errors = events.clone();
    let started = thread::Builder::new().name(name.into()).spawn({
        let errors = errors.clone();
        move || {
            if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
                crate::shutdown::delivered(errors.send_blocking(Update::Error(format!(
                    "the {name} stopped: {}",
                    panic_message(panic.as_ref())
                ))));
            }
        }
    });
    if let Err(e) = started {
        crate::shutdown::delivered(
            errors.send_blocking(Update::Error(format!("could not start the {name}: {e}"))),
        );
    }
}
fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panicked")
}

pub fn start(
    settings: Settings,
    operand: Option<OsString>,
    inputs: mpsc::Receiver<Client>,
    events: async_channel::Sender<Update>,
) -> Supervisor {
    let strop = settings.strop.clone();
    let session = settings.session.is_some();
    supervise(
        strop,
        session,
        move || platform::launch(&settings, operand).and_then(launched),
        inputs,
        events,
    )
}
/// Run a session on its own thread, reading the editor's output there.
fn supervise(
    strop: String,
    session: bool,
    launch: impl FnOnce() -> Result<Launched, String> + Send + 'static,
    inputs: mpsc::Receiver<Client>,
    events: async_channel::Sender<Update>,
) -> Supervisor {
    let process = Slot::default();
    let (alive, ended) = mpsc::channel::<()>();
    let owned = process.clone();
    let reporting = events.clone();
    watched("session reader", &reporting, move || {
        // Dropped last, whichever way this ends.
        let _alive = alive;
        let session_end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(&strop, session, launch, &owned, inputs, &events)
        }));
        let update = match session_end {
            Ok(Ok(())) => Update::Quit,
            Ok(Err(e)) => Update::Error(e),
            Err(panic) => {
                // The editor keeps running with nobody to read it: end it, then report.
                crate::shutdown::delivered(with_process(&owned, |p| p.kill()));
                std::panic::resume_unwind(panic)
            }
        };
        crate::shutdown::delivered(events.send_blocking(update));
    });
    Supervisor { process, ended }
}
fn run(
    strop: &str,
    session: bool,
    launch: impl FnOnce() -> Result<Launched, String>,
    slot: &Slot,
    inputs: mpsc::Receiver<Client>,
    events: &async_channel::Sender<Update>,
) -> Result<(), String> {
    let Launched {
        process,
        stdout,
        stdin,
        mut stderr,
    } = launch()?;
    *locked(slot) = Some(process);
    let tail = thread::spawn(move || -> io::Result<String> {
        let mut tail = Vec::new();
        let mut buf = [0; 2048];
        // Ends at EOF, when the read is 0 bytes.
        while let n @ 1.. = stderr.read(&mut buf)? {
            tail.extend_from_slice(&buf[..n]);
            tail.drain(..tail.len().saturating_sub(8192));
        }
        Ok(String::from_utf8_lossy(&tail).trim().into())
    });
    let result = drive(BufReader::new(stdout), stdin, inputs, events, session);
    // A malformed peer can keep its stdin open after the reader has failed.
    // Don't wait forever for its writer to drain; this is not the normal Close path.
    if result.is_err() && with_process(slot, |p| p.try_wait())?.is_none() {
        with_process(slot, |p| p.kill())?;
    }
    let status = with_process(slot, |p| p.wait())?;
    let tail = tail
        .join()
        .map_err(|_panic| "WSL stderr reader stopped")?
        .map_err(|e| e.to_string())?;
    if result.is_err() || !status.success() {
        return Err(startup::explain_exit(
            &result.err().unwrap_or_else(|| "child exited early".into()),
            &status.to_string(),
            strop,
            &tail,
        ));
    }
    Ok(())
}
fn drive(
    mut reader: impl Read,
    mut writer: impl Write + Send + 'static,
    inputs: mpsc::Receiver<Client>,
    events: &async_channel::Sender<Update>,
    session: bool,
) -> Result<(), String> {
    let agreed = negotiate(&mut reader, &mut writer, session)?;
    if agreed.capabilities.contains(&Capability::ClipboardChunks) {
        crate::shutdown::delivered(events.send_blocking(Update::ChunksAgreed));
    }
    let mut incoming = Incoming::default();
    {
        // Set before `Detach` is written, so the answer is never read as a take-over.
        let detaching = Arc::new(AtomicBool::new(false));
        let asked = detaching.clone();
        let errors = events.clone();
        watched("input writer", events, move || {
            for msg in inputs {
                if matches!(msg, Client::Detach) {
                    asked.store(true, Ordering::SeqCst);
                }
                let msg = match permitted(msg, &agreed) {
                    Ok(msg) => msg,
                    // The editor did not agree to `Detach`: leave by closing the pipe, which
                    // is all it can understand (DETACH-4).
                    Err(Refused::Detach) => return,
                    Err(Refused::Notice(notice)) => {
                        crate::shutdown::delivered(errors.send_blocking(Update::Notice(notice)));
                        continue;
                    }
                };
                if let Err(e) = codec::send(&mut writer, &msg) {
                    crate::shutdown::delivered(
                        errors.send_blocking(Update::Error(format!("WSL input: {e}"))),
                    );
                    return;
                }
                // `Close` may be refused by the editor, so input goes on after it.
                if matches!(msg, Client::Detach) {
                    return;
                }
            }
        });
        loop {
            match codec::receive(&mut reader).map_err(|e| e.to_string())? {
                Some(Server::Frame(f)) => {
                    crate::shutdown::delivered(events.send_blocking(Update::Frame(f)));
                }
                Some(Server::ClipboardRead { id }) => {
                    crate::shutdown::delivered(events.send_blocking(Update::ClipboardRead(id)));
                }
                Some(Server::SetClipboard { text }) => {
                    // A whole copy supersedes one that was unfinished.
                    incoming.cancel(None);
                    crate::shutdown::delivered(events.send_blocking(Update::SetClipboard(text)));
                }
                // A copy in chunks is put together here and published only when whole.
                Some(Server::SetClipboardBegin { transfer, total }) => {
                    copied(events, incoming.begin(transfer, total));
                }
                Some(Server::SetClipboardChunk { transfer, text }) => {
                    copied(events, incoming.chunk(transfer, &text));
                }
                Some(Server::SetClipboardCancel { transfer }) => incoming.cancel(Some(transfer)),
                Some(Server::ClipboardReadCancel { id }) => {
                    crate::shutdown::delivered(events.send_blocking(Update::CancelRead(id)));
                }
                // The kind decides, never the detail (BRIDGE-11).
                Some(Server::Bye(bye)) => {
                    return match detach::ending(&bye, detaching.load(Ordering::SeqCst)) {
                        Ending::Close => Ok(()),
                        Ending::Displaced(message) => {
                            crate::shutdown::delivered(
                                events.send_blocking(Update::Displaced(message)),
                            );
                            Ok(())
                        }
                        Ending::Failed(detail) => Err(detail),
                    };
                }
                Some(Server::Hello(_)) => return Err("unexpected second Hello".into()),
                // We closed the pipe ourselves after `Detach`; the relay may leave first.
                None if detaching.load(Ordering::SeqCst) => return Ok(()),
                None => return Err("WSL exited without Bye".into()),
            }
        }
    }
}
/// What a piece of a copy in chunks comes to: the whole text, or a refusal.
fn copied(events: &async_channel::Sender<Update>, copied: Copied) {
    match copied {
        Copied::Nothing => {}
        Copied::Publish(text) => {
            crate::shutdown::delivered(events.send_blocking(Update::SetClipboard(text)));
        }
        Copied::Refuse(transfer, refusal) => crate::shutdown::delivered(
            events.send_blocking(Update::RefuseCopy(transfer, copy_notice(refusal))),
        ),
    }
}
#[cfg(test)]
mod tests;
/// Why a client message was not sent.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    /// Say so on the strip.
    Notice(String),
    /// `Detach` the editor did not agree to: it would end the connection (DETACH-4), so the
    /// window leaves by closing the pipe instead.
    Detach,
}
/// The capability a client message needs, if it needs one (BRIDGE-4). Every variant is
/// named, so a new message cannot skip the question.
fn needs(msg: &Client) -> Option<Capability> {
    match msg {
        Client::Open { .. } => Some(Capability::Open),
        Client::Detach => Some(Capability::Detach),
        Client::ClipboardReplyBegin { .. }
        | Client::ClipboardReplyChunk { .. }
        | Client::SetClipboardCancel { .. } => Some(Capability::ClipboardChunks),
        Client::Hello(_)
        | Client::Bye(_)
        | Client::Input(_)
        | Client::Resize { .. }
        | Client::Focus(_)
        | Client::FrameAck { .. }
        | Client::ClipboardReply { .. }
        | Client::Close => None,
    }
}
/// The one place a client message leaves the window (BRIDGE-4): a message whose capability
/// the editor did not agree to is never sent.
fn permitted(msg: Client, agreed: &Agreed) -> Result<Client, Refused> {
    let Some(capability) = needs(&msg) else {
        return Ok(msg);
    };
    if agreed.capabilities.contains(&capability) {
        return Ok(msg);
    }
    Err(match msg {
        Client::Detach => Refused::Detach,
        Client::Open { .. } => Refused::Notice(
            "this strop cannot open dropped files; update it with `strop update`".into(),
        ),
        _ => Refused::Notice(
            "this strop cannot take large clipboard texts; update it with `strop update`".into(),
        ),
    })
}
fn negotiate(r: &mut impl Read, w: &mut impl Write, session: bool) -> Result<Agreed, String> {
    // `detach` only with a session (see `detach`). The window sets its title from the title fact,
    // paints from the theme fact and sends mouse input while the mouse_capture fact is true.
    let local = Hello::local(&detach::capabilities(session));
    codec::send(w, &Client::Hello(local.clone())).map_err(|e| e.to_string())?;
    match codec::receive(r).map_err(|e| e.to_string())? {
        Some(Server::Hello(peer)) => match strop_bridge::negotiate(&local, &peer) {
            Ok(agreed) => Ok(agreed),
            Err(bye) => {
                // One Bye, then stop: the peer's own is not waited for.
                codec::send(w, &Client::Bye(bye.clone())).map_err(|e| e.to_string())?;
                Err(bye.detail)
            }
        },
        Some(Server::Bye(bye)) => Err(bye.detail),
        _ => Err("expected strop Hello".into()),
    }
}
