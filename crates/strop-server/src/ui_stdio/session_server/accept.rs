//! The two listeners of a session server and the threads that serve them: the bridge socket
//! (one handshake per connection, on its own thread, so a stuck peer displaces no one and
//! delays no one) and the control socket (`status` and `stop`, one line each).
use super::{
    conn::{Control, Event, Negotiated, Notifier},
    paths::SessionDir,
};
use crate::ui_stdio::{
    seam::{Arc, AtomicBool, AtomicU64, Ordering},
    transport::negotiate_over,
};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};
use strop_bridge::{wirelog::WireLog, Capability};
use strop_host::cap::LocalFs;

/// How long a peer may take to send its `Hello`.
const HELLO_WAIT: Duration = Duration::from_secs(10);
/// The control protocol's longest line.
const MAX_LINE: u64 = 64;

/// The sockets of one running session. Dropping it removes both files.
pub struct Bound {
    files: LocalFs,
    name: String,
    sock: PathBuf,
    ctl: PathBuf,
    bridge: UnixListener,
    control: UnixListener,
    /// `serve` removed a socket of a dead server on the way.
    pub removed_stale: bool,
}

/// What `bind` found.
#[derive(Debug)]
pub struct AlreadyRunning(pub String);
impl std::fmt::Display for AlreadyRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "session {:?} is already running", self.0)
    }
}
impl std::error::Error for AlreadyRunning {}

impl Bound {
    /// Listen for session `name`. A control socket that nobody answers is a dead server's:
    /// both files are removed and `removed_stale` says so (never silently reused). One that
    /// answers is a running session, and the error is `AlreadyRunning`.
    pub fn bind(dir: &SessionDir, name: &str) -> io::Result<Self> {
        let files = dir.files();
        let sock = dir.socket(name)?;
        let ctl = dir.control(name)?;
        let mut removed_stale = false;
        if files.exists(&ctl) || files.exists(&sock) {
            match files.connect_socket(&ctl) {
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        AlreadyRunning(name.to_owned()),
                    ))
                }
                Err(e) if is_dead(&e) => {
                    remove(files, &sock)?;
                    remove(files, &ctl)?;
                    removed_stale = true;
                }
                Err(e) => return Err(e),
            }
        }
        // The control socket is the lock: two servers of one name cannot both bind it.
        let control = files.bind_socket(&ctl)?;
        let bridge = match files.bind_socket(&sock) {
            Ok(bridge) => bridge,
            Err(e) => {
                remove(files, &ctl)?;
                return Err(e);
            }
        };
        for path in [&sock, &ctl] {
            files.set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        Ok(Self {
            files,
            name: name.to_owned(),
            sock,
            ctl,
            bridge,
            control,
            removed_stale,
        })
    }

    /// The session name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The path of the bridge socket.
    pub fn socket(&self) -> &Path {
        &self.sock
    }

    /// Start the threads that accept connections and control requests.
    pub(super) fn serve(
        &self,
        notify: Notifier,
        log_base: Option<PathBuf>,
        stopping: Arc<AtomicBool>,
    ) -> io::Result<AcceptThreads> {
        let bridge = self.bridge.try_clone()?;
        let control = self.control.try_clone()?;
        let (n, flag, base) = (
            Arc::new(AtomicU64::new(0)),
            stopping.clone(),
            notify.clone(),
        );
        let files = self.files;
        let bridge_thread = super::super::seam::Builder::new()
            .name("strop-session-accept".into())
            .spawn(move || accept_bridge(files, &bridge, &base, &n, log_base.as_deref(), &flag))?;
        let control_stopping = stopping.clone();
        let control_thread = match super::super::seam::Builder::new()
            .name("strop-session-control".into())
            .spawn(move || accept_control(&control, &notify, &control_stopping))
        {
            Ok(thread) => thread,
            Err(error) => {
                self.close(&stopping);
                let _ = bridge_thread.join();
                return Err(error);
            }
        };
        Ok(AcceptThreads {
            bridge: Some(bridge_thread),
            control: Some(control_thread),
        })
    }

    /// Stop accepting: a connection of its own wakes each blocked `accept`, which sees
    /// `stopping`; then the files go.
    pub(super) fn close(&self, stopping: &AtomicBool) {
        stopping.store(true, Ordering::SeqCst);
        for path in [&self.sock, &self.ctl] {
            drop(self.files.connect_socket(path));
            drop(remove(self.files, path));
        }
    }
}

/// Owned handles for the session server's bridge and control acceptor threads.
pub(super) struct AcceptThreads {
    bridge: Option<super::super::seam::JoinHandle<()>>,
    control: Option<super::super::seam::JoinHandle<()>>,
}

impl AcceptThreads {
    pub(super) fn join(mut self) {
        if let Some(bridge) = self.bridge.take() {
            let _ = bridge.join();
        }
        if let Some(control) = self.control.take() {
            let _ = control.join();
        }
    }
}

impl Drop for AcceptThreads {
    fn drop(&mut self) {}
}

fn is_dead(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
    )
}
fn remove(files: LocalFs, path: &Path) -> io::Result<()> {
    match files.remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn accept_bridge(
    files: LocalFs,
    listener: &UnixListener,
    notify: &Notifier,
    count: &AtomicU64,
    log_base: Option<&Path>,
    stopping: &AtomicBool,
) {
    for stream in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let number = count.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        let log = log_for(files, log_base, number);
        let notify = notify.clone();
        // A thread of its own: a peer that never sends its `Hello` holds nobody up.
        let spawned = super::super::seam::Builder::new()
            .name("strop-session-hello".into())
            .spawn(move || {
                if let Ok(negotiated) = handshake(stream, number, log) {
                    notify.send(Event::Negotiated(negotiated));
                }
            });
        drop(spawned);
    }
}

/// The wire log of connection `number`: `BASE.1`, `BASE.2`, ... (one log per connection, each
/// a behaviour of `models/Bridge.tla`).
fn log_for(files: LocalFs, base: Option<&Path>, number: u64) -> WireLog {
    let Some(base) = base else {
        return WireLog::off();
    };
    let mut name = base.as_os_str().to_owned();
    name.push(format!(".{number}"));
    files
        .create(PathBuf::from(name))
        .map_or_else(|_| WireLog::off(), WireLog::to_writer)
}

/// The handshake of this spec, unchanged (`DETACH` rule 1). A refusal sends its one `Bye` and
/// displaces no one (`DETACH-5`).
fn handshake(stream: UnixStream, number: u64, log: WireLog) -> io::Result<Negotiated> {
    stream.set_read_timeout(Some(HELLO_WAIT))?;
    let input = BufReader::new(stream.try_clone()?);
    let transport = negotiate_over(
        input,
        stream.try_clone()?,
        &[
            Capability::Title,
            Capability::Theme,
            Capability::MouseCapture,
            Capability::Detach,
            Capability::Open,
            Capability::ClipboardChunks,
            Capability::Osc52Clipboard,
            Capability::ClipboardRead,
        ],
        log,
    )?;
    stream.set_read_timeout(None)?;
    Ok(Negotiated {
        stream,
        transport,
        number,
    })
}

fn accept_control(listener: &UnixListener, notify: &Notifier, stopping: &AtomicBool) {
    for stream in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let notify = notify.clone();
        let spawned = super::super::seam::Builder::new()
            .name("strop-session-ctl".into())
            .spawn(move || drop(control_request(stream, &notify)));
        drop(spawned);
    }
}

/// One line in (`status`, `stop` or `stop --force`), one line out.
fn control_request(mut stream: UnixStream, notify: &Notifier) -> io::Result<()> {
    stream.set_read_timeout(Some(HELLO_WAIT))?;
    let mut line = String::new();
    BufReader::new(stream.try_clone()?.take(MAX_LINE)).read_line(&mut line)?;
    let command = match line.trim() {
        "status" => Control::Status,
        "stop" => Control::Stop { force: false },
        "stop --force" => Control::Stop { force: true },
        other => {
            return writeln!(stream, "error: unknown request {other:?}");
        }
    };
    let (reply, answer) = mpsc::channel();
    let (done, written) = mpsc::channel();
    let reply = Reply { reply, written };
    let sent = notify.send(Event::Control { command, reply });
    let text = match sent.then(|| answer.recv()) {
        Some(Ok(text)) => text,
        _ => "error: the session is ending".to_owned(),
    };
    write_reply(&mut stream, &text, done)
}

fn write_reply(out: &mut impl Write, text: &str, done: mpsc::Sender<()>) -> io::Result<()> {
    let result = writeln!(out, "{text}").and_then(|()| out.flush());
    // Only a successful stop still has a listener, and even that wait is bounded.
    let _still_waiting = done.send(()).is_ok();
    result
}

pub(super) struct Reply {
    reply: mpsc::Sender<String>,
    written: mpsc::Receiver<()>,
}

impl Reply {
    /// A detached writer can disappear at process exit. Never wait during an ordinary turn.
    pub(super) fn send(self, text: String, quitting: bool) -> Result<(), mpsc::RecvTimeoutError> {
        if self.reply.send(text).is_ok() && quitting {
            self.written.recv_timeout(Duration::from_millis(250))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{mpsc, write_reply, Reply};
    use std::io::{self, Write};

    #[test]
    fn writer_signals_after_flush_even_on_failure() {
        struct Writer {
            written: mpsc::Receiver<()>,
            line: Vec<u8>,
        }
        impl Write for Writer {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.line.write(bytes)
            }
            fn flush(&mut self) -> io::Result<()> {
                assert_eq!(self.line, b"ok\n");
                assert_eq!(self.written.try_recv(), Err(mpsc::TryRecvError::Empty));
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        let (done, written) = mpsc::channel();
        let mut writer = Writer {
            written,
            line: Vec::new(),
        };
        let error = write_reply(&mut writer, "ok", done).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(writer.written.try_recv(), Ok(()));
    }

    #[test]
    fn delayed_stop_writer_holds_exit_only_until_the_deadline() {
        // Keep the writer on this thread so it cannot run until send returns.
        let (reply, answer) = mpsc::channel();
        let (done, written) = mpsc::channel();
        let result = Reply { reply, written }.send("ok".into(), true);
        assert_eq!(result, Err(mpsc::RecvTimeoutError::Timeout));
        let mut line = Vec::new();
        write_reply(&mut line, &answer.recv().unwrap(), done).unwrap();
        assert_eq!(line, b"ok\n");
    }
}
