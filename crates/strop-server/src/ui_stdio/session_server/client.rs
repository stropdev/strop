//! The commands that talk to a session server from outside: `attach` (bytes between the
//! caller's stdin and stdout and the bridge socket, as `tmux attach` does), `list` and `stop`
//! (one line each over the control socket). A socket whose server is gone is removed when it
//! is next used, and that is reported, never silently reused (`DETACH` rule 8).
use super::paths::SessionDir;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};
use tauten::cap::MonotonicClock;

/// How long `attach` waits for a server it started to listen.
const START_WAIT: Duration = Duration::from_secs(15);
/// How long `stop` waits for the session to stop listening.
const STOP_WAIT: Duration = Duration::from_secs(40);
const POLL: Duration = Duration::from_millis(20);

/// What is known of a session's server.
#[derive(Debug, PartialEq, Eq)]
pub enum Probe {
    /// Nothing of that name.
    Absent,
    /// Its sockets belonged to a dead server; they were removed.
    Stale,
    Running {
        pid: u32,
        /// Seconds since the Unix epoch.
        started: u64,
        attached: bool,
    },
}

/// `wait` from now (saturating at now: a clock that cannot count that far gives no patience).
fn deadline(clock: MonotonicClock, wait: Duration) -> Instant {
    let now = clock.now();
    now.checked_add(wait).unwrap_or(now)
}

fn is_dead(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
    )
}

/// One request on the control socket, and its one-line answer. `None`: nobody answers.
fn ask(dir: &SessionDir, name: &str, request: &str) -> io::Result<Option<String>> {
    let mut stream = match dir.files().connect_socket(dir.control(name)?) {
        Ok(stream) => stream,
        Err(error) if is_dead(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    writeln!(stream, "{request}")?;
    let mut answer = String::new();
    BufReader::new(stream.take(4096)).read_line(&mut answer)?;
    Ok(Some(answer.trim_end().to_owned()))
}

fn has_sockets(dir: &SessionDir, name: &str) -> io::Result<bool> {
    let files = dir.files();
    Ok(files.exists(dir.socket(name)?) || files.exists(dir.control(name)?))
}

fn remove_sockets(dir: &SessionDir, name: &str) -> io::Result<()> {
    for path in [dir.socket(name)?, dir.control(name)?] {
        match dir.files().remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

fn parse_status(answer: &str) -> io::Result<Probe> {
    let field = |key: &str| {
        answer
            .split(' ')
            .find_map(|part| part.strip_prefix(key)?.strip_prefix('='))
    };
    let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("bad status {answer:?}"));
    Ok(Probe::Running {
        pid: field("pid").and_then(|v| v.parse().ok()).ok_or_else(bad)?,
        started: field("started")
            .and_then(|v| v.parse().ok())
            .ok_or_else(bad)?,
        attached: field("attached") == Some("1"),
    })
}

/// Ask the server of `name` how it is, and remove the sockets of a dead one.
pub fn probe(dir: &SessionDir, name: &str) -> io::Result<Probe> {
    let present = has_sockets(dir, name)?;
    match ask(dir, name, "status")? {
        Some(answer) => parse_status(&answer),
        None if present => {
            remove_sockets(dir, name)?;
            Ok(Probe::Stale)
        }
        None => Ok(Probe::Absent),
    }
}

/// A session found by `list`.
#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub probe: Probe,
}

/// Every session in `dir`; the sockets of dead servers are removed and come back as
/// `Probe::Stale`.
pub fn list(dir: &SessionDir) -> io::Result<Vec<Listed>> {
    dir.names()?
        .into_iter()
        .map(|name| {
            let probe = probe(dir, &name)?;
            Ok(Listed { name, probe })
        })
        .collect()
}

/// What `stop` came to.
#[derive(Debug, PartialEq, Eq)]
pub enum StopOutcome {
    /// The session was told to end and no longer listens.
    Stopped,
    /// `:qa` was refused: the editor's own reason.
    Refused(String),
    /// There was no such session.
    Absent,
    /// There was no server behind its sockets; they were removed.
    Stale,
}

/// Ask the session `name` to quit as `:qa` would, or with `force` whatever it holds.
pub fn stop(
    dir: &SessionDir,
    name: &str,
    force: bool,
    clock: MonotonicClock,
) -> io::Result<StopOutcome> {
    let request = if force { "stop --force" } else { "stop" };
    let present = has_sockets(dir, name)?;
    let Some(answer) = ask(dir, name, request)? else {
        if !present {
            return Ok(StopOutcome::Absent);
        }
        remove_sockets(dir, name)?;
        return Ok(StopOutcome::Stale);
    };
    if let Some(reason) = answer.strip_prefix("refused: ") {
        return Ok(StopOutcome::Refused(reason.to_owned()));
    }
    if answer != "ok" {
        return Err(io::Error::other(answer));
    }
    let deadline = deadline(clock, STOP_WAIT);
    while dir.files().exists(dir.control(name)?) {
        if clock.now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the session did not stop in time",
            ));
        }
        thread::sleep(POLL);
    }
    Ok(StopOutcome::Stopped)
}

/// Connect to the bridge socket of `name`, starting its server with `start` when none runs.
/// `report` is told of a stale socket that was removed.
pub fn connect_session(
    dir: &SessionDir,
    name: &str,
    start: impl FnOnce() -> io::Result<()>,
    report: impl FnOnce(&str),
    clock: MonotonicClock,
) -> io::Result<UnixStream> {
    match probe(dir, name)? {
        Probe::Running { .. } => {}
        found @ (Probe::Absent | Probe::Stale) => {
            if found == Probe::Stale {
                report(&format!("removed the stale socket of session {name:?}"));
            }
            start()?;
        }
    }
    connect_waiting(dir, name, clock)
}

/// Connect to the bridge socket of `name`, starting its server with `start` when none runs,
/// and forward bytes between it and `input`/`output` until the server closes it. `report`
/// is told of a stale socket that was removed.
pub fn attach(
    dir: &SessionDir,
    name: &str,
    start: impl FnOnce() -> io::Result<()>,
    report: impl FnOnce(&str),
    clock: MonotonicClock,
    input: impl Read + Send + 'static,
    output: impl Write,
) -> io::Result<()> {
    let stream = connect_session(dir, name, start, report, clock)?;
    forward(stream, input, output)
}

/// The socket of a server that may still be starting.
fn connect_waiting(dir: &SessionDir, name: &str, clock: MonotonicClock) -> io::Result<UnixStream> {
    let socket = dir.socket(name)?;
    let deadline = deadline(clock, START_WAIT);
    loop {
        match dir.files().connect_socket(&socket) {
            Ok(stream) => return Ok(stream),
            Err(error) if is_dead(&error) && clock.now() < deadline => thread::sleep(POLL),
            Err(error) => return Err(error),
        }
    }
}

/// `input` to the socket on a thread of its own (its end shuts the write half, which is the
/// session's cue that the window is gone), the socket to `output` here.
fn forward(
    stream: UnixStream,
    mut input: impl Read + Send + 'static,
    mut output: impl Write,
) -> io::Result<()> {
    let mut up = stream.try_clone()?;
    let up_thread = thread::Builder::new()
        .name("strop-session-attach-up".into())
        .spawn(move || {
            drop(copy(&mut input, &mut up, false));
            drop(up.shutdown(Shutdown::Write));
        })?;
    let _up_guard = UpThread { _handle: up_thread };
    // The server closes its socket right after flushing `Bye`; an in-flight client write (such
    // as a `FrameAck`) can leave unread bytes in the server's recv queue and make Linux report
    // `ECONNRESET` on our next read after `Bye` has already been forwarded to `output`.
    copy(&mut &stream, &mut output, true)
}

struct UpThread {
    _handle: thread::JoinHandle<()>,
}
impl Drop for UpThread {
    fn drop(&mut self) {}
}

/// Bytes through, flushed as they come: a protocol is not a line.
fn copy(from: &mut impl Read, to: &mut impl Write, reset_is_eof: bool) -> io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                to.write_all(buffer.get(..n).unwrap_or_default())?;
                to.flush()?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if reset_is_eof && error.kind() == io::ErrorKind::ConnectionReset => {
                return Ok(());
            }
            Err(error) => return Err(error),
        }
    }
}
