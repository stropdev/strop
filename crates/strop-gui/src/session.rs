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
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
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
    process: Box<dyn Process>,
    stdout: Box<dyn Read>,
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
pub fn start(
    settings: Settings,
    operand: Option<OsString>,
    inputs: mpsc::Receiver<Client>,
    events: async_channel::Sender<Update>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let launch = || platform::launch(&settings, operand).and_then(launched);
        let result = run(
            &settings.strop,
            settings.session.is_some(),
            launch,
            inputs,
            &events,
        );
        crate::shutdown::delivered(events.send_blocking(match result {
            Ok(()) => Update::Quit,
            Err(e) => Update::Error(e),
        }));
    })
}
fn run(
    strop: &str,
    session: bool,
    launch: impl FnOnce() -> Result<Launched, String>,
    inputs: mpsc::Receiver<Client>,
    events: &async_channel::Sender<Update>,
) -> Result<(), String> {
    let Launched {
        mut process,
        stdout,
        stdin,
        mut stderr,
    } = launch()?;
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
    if result.is_err() && process.try_wait().map_err(|e| e.to_string())?.is_none() {
        process.kill().map_err(|e| e.to_string())?;
    }
    let status = process.wait().map_err(|e| e.to_string())?;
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
        thread::spawn(move || {
            for msg in inputs {
                if matches!(msg, Client::Detach) {
                    asked.store(true, Ordering::SeqCst);
                }
                let msg = match permitted(msg, &agreed) {
                    Ok(msg) => msg,
                    Err(notice) => {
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
                if matches!(msg, Client::Close | Client::Detach) {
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
/// The one place a client message leaves the window (BRIDGE-4): an `Open` the editor did not
/// agree to is never sent, and the strip says why.
fn permitted(msg: Client, agreed: &Agreed) -> Result<Client, String> {
    match msg {
        Client::Open { .. } if !agreed.capabilities.contains(&Capability::Open) => {
            Err("this strop cannot open dropped files; update it with `strop update`".into())
        }
        other => Ok(other),
    }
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
