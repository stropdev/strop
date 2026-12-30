//! Bounded capture for short subprocesses. The owning worker drains
//! both pipes concurrently and never relinquishes cancellation to a
//! running child.
//!
//! Two policies generalize the original 64 KiB/30 s profile:
//!
//! - [`StdinPolicy::Held`] keeps the child's stdin writer open for the
//!   whole capture — required when the pipe is a lifetime lease (the
//!   remote supervisor treats SSH stdin close as *cancel*, so closing
//!   it early would kill a healthy command). A held stdin never
//!   delivers data; it simply does not deliver EOF.
//! - [`CapturePolicy::stderr_tail`] reserves bytes at the *end* of
//!   stderr in addition to the head, so a final status record survives
//!   a chatty worker.
//!
//! [`stream_with`] is the unbounded-stdout counterpart: stdout flows
//! through a caller's consumer chunk by chunk instead of being retained,
//! so transfers larger than any sensible retention limit stay
//! memory-bounded by the consumer, not by the pipe. Stderr retention,
//! the deadline and cancellation behave exactly as in [`capture_with`].
//!
//! Overflowing either limit truncates (head, plus tail for stderr) and
//! reports the dropped byte count on [`CommandOutput`] rather than
//! failing: callers decide whether truncation invalidates the result.
use super::OwnedProcess;
use std::io::{self, Read, Write};
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use strop_core::worker::{CancelToken, Failure, FailureKind};
use tauten::cap::MonotonicClock;

const LIMIT: u64 = 64 * 1024;
const DEADLINE: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
const CHUNK: usize = 64 * 1024;

/// One captured pipe: the retained bytes and how many arrived beyond
/// the retention window.
#[derive(Default)]
struct Retained {
    bytes: Vec<u8>,
    dropped: u64,
}

pub struct CommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Stdout bytes that arrived beyond `stdout_limit` and were
    /// discarded. Zero means nothing was dropped.
    pub stdout_dropped: u64,
    /// Stderr bytes discarded between the retained head and tail.
    pub stderr_dropped: u64,
    /// Input delivery failure, retained alongside the child's diagnostic output.
    pub stdin_error: Option<io::Error>,
}

/// What capture does with the child's stdin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StdinPolicy<'a> {
    /// The child reads `/dev/null` and sees EOF immediately.
    Null,
    /// The child's stdin is a pipe whose local writer is held open for
    /// the whole capture and dropped when the child has exited. The
    /// child sees an open stdin with no data — never an early EOF.
    Held,
    /// Deliver borrowed chunks concurrently, then hold the lifetime lease open.
    HeldInput(&'a [&'a [u8]]),
}

/// Bounds and stdin handling for one capture.
#[derive(Debug, Clone)]
pub struct CapturePolicy<'a> {
    /// Retained head of stdout.
    pub stdout_limit: u64,
    /// Retained head of stderr.
    pub stderr_limit: u64,
    /// Additional bytes retained from the *end* of stderr, after any
    /// dropped middle. Zero disables the tail.
    pub stderr_tail: u64,
    /// Wall-clock budget for the whole exchange.
    pub deadline: Duration,
    pub stdin: StdinPolicy<'a>,
}

impl Default for CapturePolicy<'_> {
    fn default() -> Self {
        Self {
            stdout_limit: LIMIT,
            stderr_limit: LIMIT,
            stderr_tail: 0,
            deadline: DEADLINE,
            stdin: StdinPolicy::Null,
        }
    }
}

/// Why a capture did not produce output. `capture` folds these back
/// into the historical `Failure` spellings; richer callers (remote
/// exec) match on them directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    Spawn(String),
    Cancelled,
    TimedOut(Duration),
    Failure(Failure),
}

enum Stream {
    Stdout(io::Result<Retained>),
    Stderr(io::Result<Retained>),
    Stdin(io::Result<ChildStdin>),
}

/// Keep the first `head` bytes and, when `tail` is non-zero, also the
/// last `tail` bytes; count everything dropped in between.
fn read_pipe(mut pipe: impl Read, head: u64, tail: u64) -> io::Result<Retained> {
    let mut kept = Vec::new();
    let mut tail_window: Vec<u8> = Vec::new();
    let mut dropped: u64 = 0;
    let mut chunk = vec![0u8; CHUNK];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(seen) => {
                let mut data = &chunk[..seen];
                let head_room = (head as usize).saturating_sub(kept.len());
                if head_room > 0 {
                    let take = head_room.min(data.len());
                    kept.extend_from_slice(&data[..take]);
                    data = &data[take..];
                }
                if !data.is_empty() {
                    if tail > 0 {
                        tail_window.extend_from_slice(data);
                        let over = tail_window.len().saturating_sub(tail as usize);
                        if over > 0 {
                            tail_window.drain(..over);
                            dropped += over as u64;
                        }
                    } else {
                        dropped += data.len() as u64;
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    kept.extend_from_slice(&tail_window);
    Ok(Retained {
        bytes: kept,
        dropped,
    })
}

/// At most 64 KiB per pipe, 30 seconds, stdin from `/dev/null`. No
/// terminal input/output is inherited.
pub fn capture(
    command: &mut Command,
    token: &CancelToken,
    clock: MonotonicClock,
) -> Result<CommandOutput, Failure> {
    capture_with(command, token, &CapturePolicy::default(), clock).map_err(|error| match error {
        CaptureError::Spawn(message) => Failure::new(FailureKind::Spawn, message),
        CaptureError::Cancelled => {
            Failure::new(FailureKind::Unavailable, "configuration command cancelled")
        }
        CaptureError::TimedOut(deadline) => Failure::new(
            FailureKind::Wait,
            format!(
                "configuration command timed out after {} seconds",
                deadline.as_secs()
            ),
        ),
        CaptureError::Failure(failure) => failure,
    })
}

/// Start the child in its own process group, stdout and stderr piped.
fn start(
    command: &mut Command,
    stdin: Stdio,
    token: &CancelToken,
) -> Result<OwnedProcess, CaptureError> {
    command.stdin(stdin);
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    OwnedProcess::spawn(command, token).map_err(|failure| {
        if failure.kind == FailureKind::Spawn {
            CaptureError::Spawn(failure.message)
        } else {
            CaptureError::Failure(failure)
        }
    })
}

fn failed(kind: FailureKind, message: impl Into<String>) -> CaptureError {
    CaptureError::Failure(Failure::new(kind, message))
}

fn present<T>(pipe: Option<T>, missing: &'static str) -> Result<T, CaptureError> {
    pipe.ok_or_else(|| failed(FailureKind::Protocol, missing))
}

fn read<T>(result: io::Result<T>) -> Result<T, CaptureError> {
    result.map_err(|error| failed(FailureKind::Io, error.to_string()))
}

fn thread<'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    name: &'static str,
    work: impl FnOnce() + Send + 'scope,
) -> Result<(), CaptureError> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn_scoped(scope, work)
        .map(drop)
        .map_err(|error| failed(FailureKind::ThreadStart, error.to_string()))
}

/// A child whose pipes are being read by threads that report to `events`. Owned INSIDE the
/// thread scope: unwinding kills the pipes before the scope joins.
struct Supervised<'a, T> {
    process: OwnedProcess,
    events: Receiver<T>,
    token: &'a CancelToken,
    clock: MonotonicClock,
    deadline: Instant,
    budget: Duration,
}

enum Next<T> {
    Event(T),
    Exited(ExitStatus),
}

impl<T> Supervised<'_, T> {
    /// The next event, or how the child exited once its output is `complete`.
    fn next(&mut self, complete: bool) -> Result<Next<T>, CaptureError> {
        loop {
            if self.token.is_cancelled() {
                return Err(CaptureError::Cancelled);
            }
            if self.clock.now() >= self.deadline {
                return Err(CaptureError::TimedOut(self.budget));
            }
            let exited = self.process.has_exited().map_err(CaptureError::Failure)?;
            if exited {
                // descendants cannot retain the pipes
                self.process.terminate().map_err(CaptureError::Failure)?;
                if complete {
                    let status = self.process.wait().map_err(CaptureError::Failure)?;
                    return Ok(Next::Exited(status));
                }
            }
            match self.events.recv_timeout(POLL) {
                Ok(event) => return Ok(Next::Event(event)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) if !exited => std::thread::park_timeout(POLL),
                Err(error) => return Err(failed(FailureKind::Disconnected, error.to_string())),
            }
        }
    }
}

/// Run one command to completion under explicit bounds. The child runs
/// in its own process group owned by [`OwnedProcess`]; cancellation
/// SIGKILLs it, the deadline kills it, and both pipes are drained
/// concurrently with bounded retention.
pub fn capture_with(
    command: &mut Command,
    token: &CancelToken,
    policy: &CapturePolicy,
    clock: MonotonicClock,
) -> Result<CommandOutput, CaptureError> {
    std::thread::scope(|scope| {
        let stdin = match policy.stdin {
            StdinPolicy::Null => Stdio::null(),
            StdinPolicy::Held | StdinPolicy::HeldInput(_) => Stdio::piped(),
        };
        let mut process = start(command, stdin, token)?;
        // Held: keep the writer alive until the child has exited; its
        // drop afterwards is pure pipe hygiene.
        let mut lease = match policy.stdin {
            StdinPolicy::Null => None,
            StdinPolicy::Held | StdinPolicy::HeldInput(_) => process.take_stdin(),
        };
        let stdout = present(process.take_stdout(), "missing stdout")?;
        let stderr = present(process.take_stderr(), "missing stderr")?;
        let (tx, events) = channel();
        let mut input_finished = true;
        if let StdinPolicy::HeldInput(chunks) = policy.stdin {
            input_finished = false;
            let mut stdin = present(lease.take(), "missing stdin")?;
            let tx = tx.clone();
            thread(scope, "capture-stdin", move || {
                let written = chunks.iter().try_for_each(|chunk| stdin.write_all(chunk));
                strop_core::shutdown::send_or_shutdown(&tx, Stream::Stdin(written.map(|()| stdin)));
            })?;
        }
        let out_tx = tx.clone();
        let out_limit = policy.stdout_limit;
        thread(scope, "capture-stdout", move || {
            let output = read_pipe(stdout, out_limit, 0);
            strop_core::shutdown::send_or_shutdown(&out_tx, Stream::Stdout(output));
        })?;
        let (err_limit, err_tail) = (policy.stderr_limit, policy.stderr_tail);
        thread(scope, "capture-stderr", move || {
            let output = read_pipe(stderr, err_limit, err_tail);
            strop_core::shutdown::send_or_shutdown(&tx, Stream::Stderr(output));
        })?;
        let mut child = Supervised {
            process,
            events,
            token,
            deadline: clock.now() + policy.deadline,
            budget: policy.deadline,
            clock,
        };
        let (mut stdout, mut stderr) = (None::<Retained>, None::<Retained>);
        let mut stdin_error = None;
        let status = loop {
            let complete = stdout.is_some() && stderr.is_some() && input_finished;
            match child.next(complete)? {
                Next::Exited(status) => break status,
                Next::Event(Stream::Stdout(output)) => stdout = Some(read(output)?),
                Next::Event(Stream::Stderr(output)) => stderr = Some(read(output)?),
                Next::Event(Stream::Stdin(written)) => {
                    input_finished = true;
                    match written {
                        Ok(stdin) => lease = Some(stdin),
                        Err(error) => stdin_error = Some(error),
                    }
                }
            }
        };
        drop(lease);
        let (stdout, stderr) = (stdout.unwrap_or_default(), stderr.unwrap_or_default());
        Ok(CommandOutput {
            status,
            stdout: stdout.bytes,
            stderr: stderr.bytes,
            stdout_dropped: stdout.dropped,
            stderr_dropped: stderr.dropped,
            stdin_error,
        })
    })
}

/// Bounds for one streamed run. Stdout has no retention limit by
/// construction: the consumer, not the pipe, decides what to keep.
#[derive(Debug, Clone)]
pub struct StreamPolicy {
    /// Retained head of stderr.
    pub stderr_limit: u64,
    /// Additional bytes retained from the *end* of stderr, after any
    /// dropped middle. Zero disables the tail.
    pub stderr_tail: u64,
    /// Wall-clock budget for the whole exchange.
    pub deadline: Duration,
    /// Keep the stdin lifetime lease open while consuming stdout.
    pub hold_stdin: bool,
}

/// One streamed run's outcome: everything except stdout, which the
/// consumer already saw chunk by chunk.
pub struct StreamOutput {
    pub status: ExitStatus,
    pub stderr: Vec<u8>,
    /// Stderr bytes discarded between the retained head and tail.
    pub stderr_dropped: u64,
}

/// Why a streamed run did not complete. Mirrors [`CaptureError`];
/// [`StreamError::Consumer`] carries the consumer's own error type so a
/// parse/shape failure surfaces typed, never flattened to a message.
#[derive(Debug)]
pub enum StreamError<E> {
    Spawn(String),
    Cancelled,
    TimedOut(Duration),
    Failure(Failure),
    Consumer(E),
}

impl<E> From<CaptureError> for StreamError<E> {
    fn from(error: CaptureError) -> Self {
        match error {
            CaptureError::Spawn(message) => Self::Spawn(message),
            CaptureError::Cancelled => Self::Cancelled,
            CaptureError::TimedOut(budget) => Self::TimedOut(budget),
            CaptureError::Failure(failure) => Self::Failure(failure),
        }
    }
}

enum StreamEvent {
    Chunk(Vec<u8>),
    Stdout(io::Result<()>),
    Stderr(io::Result<Retained>),
}

/// Read stdout chunk by chunk and forward each; terminal events report
/// EOF ([`StreamEvent::Stdout`]) and the drained stderr.
fn stream_stdout(mut pipe: impl Read, tx: &std::sync::mpsc::SyncSender<StreamEvent>) {
    let mut chunk = vec![0u8; CHUNK];
    loop {
        match pipe.read(&mut chunk) {
            Ok(0) => {
                strop_core::shutdown::send_or_shutdown(&tx, StreamEvent::Stdout(Ok(())));
                return;
            }
            Ok(seen) => {
                if tx.send(StreamEvent::Chunk(chunk[..seen].to_vec())).is_err() {
                    return; // consumer gone: the supervisor is unwinding
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                strop_core::shutdown::send_or_shutdown(&tx, StreamEvent::Stdout(Err(error)));
                return;
            }
        }
    }
}

/// Run one command to completion while its stdout streams through
/// `consume`. Supervision is identical to [`capture_with`]: own process
/// group, cancellation SIGKILLs it, the deadline kills it, stderr is
/// drained concurrently with bounded retention, stdin is `/dev/null`.
/// Stdout is never retained — a bounded number of chunks is in flight
/// between the reader thread and `consume`, so memory stays bounded by
/// what the consumer keeps. A consumer error kills the child and
/// surfaces as [`StreamError::Consumer`].
pub fn stream_with<E>(
    command: &mut Command,
    token: &CancelToken,
    policy: &StreamPolicy,
    clock: MonotonicClock,
    mut consume: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<StreamOutput, StreamError<E>> {
    std::thread::scope(|scope| {
        let stdin = if policy.hold_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        };
        let mut process = start(command, stdin, token)?;
        let _stdin_lease = policy
            .hold_stdin
            .then(|| present(process.take_stdin(), "missing stdin lease"))
            .transpose()?;
        let stdout = present(process.take_stdout(), "missing stdout")?;
        let stderr = present(process.take_stderr(), "missing stderr")?;
        // Bounded in flight: the reader runs at most a few chunks ahead
        // of the consumer, and the pipe itself back-pressures the child.
        let (tx, events) = std::sync::mpsc::sync_channel::<StreamEvent>(4);
        let out_tx = tx.clone();
        thread(scope, "stream-stdout", move || {
            stream_stdout(stdout, &out_tx);
        })?;
        let (err_limit, err_tail) = (policy.stderr_limit, policy.stderr_tail);
        thread(scope, "stream-stderr", move || {
            let output = read_pipe(stderr, err_limit, err_tail);
            strop_core::shutdown::send_or_shutdown(&tx, StreamEvent::Stderr(output));
        })?;
        let mut child = Supervised {
            process,
            events,
            token,
            deadline: clock.now() + policy.deadline,
            budget: policy.deadline,
            clock,
        };
        let mut stdout_done = false;
        let mut stderr = None::<Retained>;
        let status = loop {
            match child.next(stdout_done && stderr.is_some())? {
                Next::Exited(status) => break status,
                Next::Event(StreamEvent::Chunk(chunk)) => {
                    consume(&chunk).map_err(StreamError::Consumer)?;
                }
                Next::Event(StreamEvent::Stdout(ended)) => {
                    read(ended)?;
                    stdout_done = true;
                }
                Next::Event(StreamEvent::Stderr(output)) => stderr = Some(read(output)?),
            }
        };
        let stderr = stderr.unwrap_or_default();
        Ok(StreamOutput {
            status,
            stderr: stderr.bytes,
            stderr_dropped: stderr.dropped,
        })
    })
}

#[cfg(all(test, unix))]
mod tests;
