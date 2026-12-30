//! Run one child to completion with bounded output: the engine's one process runner (#499).
//! Unix children lead a private process group. The leader is never reaped while a
//! group-signalling capability exists, even when descendants keep its pipes open.
//! Cancellation never waits for a process or joins a thread.

use super::OwnedProcess;
use crate::cap::{HostCaps, Programs};
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use strop_core::worker::{self, CancelReason, CancelToken, Failure, FailureKind, Outcome};
use tauten::cap::MonotonicClock;

const POLL: Duration = Duration::from_millis(20);

/// One child to run to completion: what to execute, where, and what to feed it. The only
/// place a [`Command`] is built for the engine, which calls this from inside its jobs.
pub struct ProcessRequest {
    pub program: OsString,
    pub args: Vec<OsString>,
    /// Where the child starts; `None` when a `pin` decides.
    pub cwd: Option<PathBuf>,
    /// A directory held open across the exec: the child starts in that one, whatever its path
    /// names by then. Mutually exclusive with `cwd`.
    pub pin: Option<super::PinnedDirectory>,
    /// Extra environment variables injected into the child process (`STROP_SOCKET`, #1179).
    pub env: Vec<(OsString, OsString)>,
    /// Written to the child's stdin, which is then closed; `None` gives it `/dev/null`.
    pub input: Option<Vec<u8>>,
    /// Optional deadline; past it the child's process group is killed (#1106).
    pub timeout: Option<Duration>,
}

impl ProcessRequest {
    /// The `Command` for this request. A pin is consumed: its descriptors move into the command.
    pub fn command(&mut self, programs: &Programs) -> std::io::Result<Command> {
        let mut command = programs.command(&self.program)?;
        command.args(&self.args);
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        if let Some(pin) = self.pin.take() {
            pin.apply(&mut command);
        }
        for (key, value) in &self.env {
            command.env(key, value);
        }
        Ok(command)
    }
}

pub use strop_core::process::RunOutput;

/// Host implementation of [`strop_core::process::ProcessPort`] over bounded OS process groups.
#[derive(Debug, Clone)]
pub struct HostProcess {
    clock: MonotonicClock,
    programs: Programs,
}

impl strop_core::process::ProcessPort for HostProcess {
    fn run_bounded(
        &self,
        spec: strop_core::process::ProcessSpec,
        limit: usize,
        token: &CancelToken,
    ) -> Outcome<RunOutput> {
        run_bounded(
            &self.programs,
            ProcessRequest {
                program: spec.program,
                args: spec.args,
                cwd: spec.cwd,
                pin: None,
                env: spec.env,
                input: spec.input,
                timeout: spec.timeout,
            },
            limit,
            token,
            self.clock,
        )
    }
}

/// Shared host process port installed by `strop-server` on the engine.
pub fn port(caps: &HostCaps) -> std::sync::Arc<dyn strop_core::process::ProcessPort> {
    std::sync::Arc::new(HostProcess {
        clock: caps.clock,
        programs: caps.programs.clone(),
    })
}

enum IoDone {
    Input(Outcome<()>),
    Stdout(Outcome<Vec<u8>>),
    Stderr(Outcome<Vec<u8>>),
}
#[derive(Default)]
struct Drain {
    stdout: Option<Vec<u8>>,
    stderr: Option<Vec<u8>>,
    input_done: bool,
    failure: Option<Failure>,
}
fn collect<T: Default>(outcome: Outcome<T>, failure: &mut Option<Failure>) -> T {
    match outcome {
        Outcome::Success(value) => value,
        Outcome::Failed {
            failure: error,
            partial,
        } => {
            failure.get_or_insert(error);
            partial.unwrap_or_default()
        }
        Outcome::Cancelled(_) => {
            failure.get_or_insert_with(|| {
                Failure::new(FailureKind::Disconnected, "process stream cancelled")
            });
            T::default()
        }
    }
}
impl Drain {
    fn step(&mut self, event: IoDone) {
        match event {
            IoDone::Input(result) => {
                self.input_done = true;
                collect(result, &mut self.failure);
            }
            IoDone::Stdout(result) => self.stdout = Some(collect(result, &mut self.failure)),
            IoDone::Stderr(result) => self.stderr = Some(collect(result, &mut self.failure)),
        }
    }
    fn settled(&self) -> bool {
        self.input_done && self.stdout.is_some() && self.stderr.is_some()
    }
    fn finish(self, status: Option<ExitStatus>, cancelled: bool) -> Outcome<RunOutput> {
        let output = RunOutput {
            stdout: self.stdout.unwrap_or_default(),
            stderr: self.stderr.unwrap_or_default(),
        };
        if let Some(failure) = self.failure {
            return Outcome::Failed {
                failure,
                partial: Some(output),
            };
        }
        if cancelled {
            return Outcome::Cancelled(CancelReason::OwnerClosed);
        }
        match status {
            Some(status) if status.success() => Outcome::Success(output),
            Some(status) => Outcome::Failed {
                failure: Failure::new(FailureKind::Exit, format!("process exited with {status}")),
                partial: Some(output),
            },
            None => Outcome::Failed {
                failure: Failure::new(FailureKind::Wait, "process wait failed"),
                partial: Some(output),
            },
        }
    }
}
fn reader(
    mut pipe: impl Read + Send + 'static,
    limit: usize,
    emit: impl FnOnce(Outcome<Vec<u8>>) + Send + 'static,
) -> worker::CancelHandle {
    crate::worker::spawn("process-read", emit, move |_| {
        let mut bytes = Vec::new();
        let mut buffer = [0; 16384];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => return Outcome::Success(bytes),
                Ok(count) => {
                    let keep = count.min(limit - bytes.len());
                    bytes.extend_from_slice(&buffer[..keep]);
                    if keep != count {
                        return Outcome::Failed {
                            failure: Failure::new(FailureKind::Io, "process output limit exceeded"),
                            partial: Some(bytes),
                        };
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Outcome::Failed {
                        failure: Failure::new(FailureKind::Io, error.to_string()),
                        partial: Some(bytes),
                    }
                }
            }
        }
    })
}

/// The workers on a child's pipes, which stop when these handles go.
struct Streams {
    _stdout: worker::CancelHandle,
    _stderr: worker::CancelHandle,
    _stdin: Option<worker::CancelHandle>,
}

impl Streams {
    /// Read both outputs and write `input`, each on its own worker reporting to `tx`.
    fn attach(
        process: &mut OwnedProcess,
        limit: usize,
        input: Option<Vec<u8>>,
        tx: Sender<IoDone>,
    ) -> Result<Self, Failure> {
        let missing =
            |stream: &str| Failure::new(FailureKind::Protocol, format!("missing process {stream}"));
        let stdout = process.take_stdout().ok_or_else(|| missing("stdout"))?;
        let stderr = process.take_stderr().ok_or_else(|| missing("stderr"))?;
        let report = |done: fn(Outcome<Vec<u8>>) -> IoDone| {
            let tx = tx.clone();
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(&tx, done(outcome));
            }
        };
        let _stdout = reader(stdout, limit, report(IoDone::Stdout));
        let _stderr = reader(stderr, limit, report(IoDone::Stderr));
        let _stdin = match input {
            Some(text) => {
                let stdin = process.take_stdin().ok_or_else(|| missing("stdin"))?;
                Some(writer(stdin, text, move |outcome| {
                    strop_core::shutdown::send_or_shutdown(&tx, IoDone::Input(outcome));
                }))
            }
            None => {
                strop_core::shutdown::send_or_shutdown(&tx, IoDone::Input(Outcome::Success(())));
                None
            }
        };
        Ok(Self {
            _stdout,
            _stderr,
            _stdin,
        })
    }
}

fn writer(
    mut stdin: impl Write + Send + 'static,
    text: Vec<u8>,
    emit: impl FnOnce(Outcome<()>) + Send + 'static,
) -> worker::CancelHandle {
    crate::worker::spawn("process-write", emit, move |_| {
        match stdin.write_all(&text) {
            Ok(()) => Outcome::Success(()),
            // Early consumers are judged by the child exit status.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Outcome::Success(()),
            Err(error) => Outcome::failed(FailureKind::Io, format!("stdin write failed: {error}")),
        }
    })
}

/// Collect the streams until the child has exited and they have all ended, killing its group
/// once it exits, fails, expires or is cancelled. An error ends the wait with streams unread.
fn supervise(
    process: &mut OwnedProcess,
    streams: &Receiver<IoDone>,
    drain: &mut Drain,
    expired: impl Fn() -> bool,
    token: &CancelToken,
) -> Result<(), Failure> {
    let mut exited = false;
    let mut signalled = false;
    loop {
        exited = exited || process.has_exited()?;
        if expired() {
            drain
                .failure
                .get_or_insert_with(|| Failure::new(FailureKind::Wait, "process timed out"));
        }
        // A finished leader must not leave background children holding the
        // readers forever. Its zombie still reserves the PGID here.
        if !signalled && (exited || drain.failure.is_some() || token.is_cancelled()) {
            process.terminate()?;
            signalled = true;
        }
        if exited && drain.settled() {
            return Ok(());
        }
        match streams.recv_timeout(POLL) {
            Ok(event) => drain.step(event),
            Err(RecvTimeoutError::Timeout) => {}
            // Pipes can close before the process exits. Avoid spinning
            // on a disconnected receiver; this wait is supervisor-only.
            // Keep cancellation capability until exit is observed, not
            // until std::wait reaps it.
            Err(RecvTimeoutError::Disconnected) if drain.settled() => {
                if !process.has_exited()? {
                    std::thread::park_timeout(POLL);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Failure::new(
                    FailureKind::Disconnected,
                    "process streams disconnected",
                ))
            }
        }
    }
}

/// Run `request` to the end of its output under `token`: stdin written and closed, each pipe
/// kept to `limit` bytes (past it the run fails with the head kept), the child in a private
/// process group that cancellation kills, and no thread joined on the way out. Streams drain
/// concurrently; a child that exits early does not strand the writer.
pub fn run_bounded(
    programs: &Programs,
    mut request: ProcessRequest,
    limit: usize,
    token: &CancelToken,
    clock: MonotonicClock,
) -> Outcome<RunOutput> {
    let deadline = request.timeout.and_then(|d| clock.now().checked_add(d));
    let mut command = match request.command(programs) {
        Ok(command) => command,
        Err(error) => return Outcome::failed(FailureKind::Spawn, error.to_string()),
    };
    let input = request.input.take();
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let without_output = |failure| Outcome::Failed {
        failure,
        partial: None,
    };
    let mut process = match OwnedProcess::spawn(&mut command, token) {
        Ok(process) => process,
        Err(failure) => return without_output(failure),
    };
    if token.is_cancelled() {
        return match process.terminate() {
            Ok(()) => Outcome::Cancelled(CancelReason::OwnerClosed),
            Err(failure) => without_output(failure),
        };
    }
    let (tx, rx) = channel();
    let _streams = match Streams::attach(&mut process, limit, input, tx) {
        Ok(streams) => streams,
        Err(failure) => return without_output(failure),
    };
    let mut drain = Drain::default();
    let expired = || deadline.is_some_and(|deadline| clock.now() >= deadline);
    if let Err(failure) = supervise(&mut process, &rx, &mut drain, expired, token) {
        drain.failure.get_or_insert(failure);
    }
    if let Err(failure) = process.terminate() {
        drain.failure.get_or_insert(failure);
    }
    let status = match process.wait() {
        Ok(status) => Some(status),
        Err(failure) => {
            drain.failure.get_or_insert(failure);
            None
        }
    };
    drain.finish(status, token.is_cancelled())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

    fn shell(command: &str, input: Option<Vec<u8>>) -> ProcessRequest {
        ProcessRequest {
            program: "sh".into(),
            args: vec!["-c".into(), command.into()],
            cwd: Some(Path::new(".").into()),
            pin: None,
            env: Vec::new(),
            input,
            timeout: None,
        }
    }
    fn run(command: &'static str, input: Option<String>) -> Outcome<RunOutput> {
        let (tx, rx) = channel();
        let handle = crate::worker::spawn(
            "shell-test",
            move |r| {
                tx.send(r).unwrap();
            },
            move |token| {
                run_bounded(
                    &crate::cap::mint_host_caps().programs,
                    shell(command, input.map(String::into_bytes)),
                    OUTPUT_LIMIT,
                    &token,
                    crate::cap::mint_host_caps().clock,
                )
            },
        );
        let result = rx.recv().unwrap();
        drop(handle);
        result
    }
    #[test]
    fn concurrent_io_and_early_broken_pipe() {
        let text = "payload line\n".repeat(65536);
        match run("cat", Some(text.clone())) {
            Outcome::Success(out) => assert_eq!(out.stdout, text.as_bytes()),
            other => panic!("{other:?}"),
        }
        match run("head -c 16", Some("A".repeat(1024 * 1024))) {
            Outcome::Success(out) => assert_eq!(out.stdout, "A".repeat(16).as_bytes()),
            other => panic!("{other:?}"),
        }
    }
    #[test]
    fn nonzero_exit_keeps_output_and_output_is_bounded() {
        assert!(matches!(run("printf kept; exit 3", None),
            Outcome::Failed { failure, partial: Some(out) }
            if failure.kind == FailureKind::Exit && out.stdout == b"kept"));
        assert!(
            matches!(run("yes", None), Outcome::Failed { failure, partial: Some(out) }
            if failure.kind == FailureKind::Io && out.stdout.len() <= OUTPUT_LIMIT)
        );
    }

    // A test subprocess connects to a Unix socket then blocks on its read
    // side, inheriting sh's stdout/stderr. No timer coordinates readiness.
    #[test]
    fn descendant_helper() {
        let Ok(path) = std::env::var("STROP_PROCESS_TEST_SOCKET") else {
            return;
        };
        let mut socket = UnixStream::connect(path).unwrap();
        socket.write_all(b"R").unwrap();
        let mut byte = [0];
        let _ = socket.read(&mut byte);
    }
    #[test]
    fn cancellation_kills_non_exec_shell_descendant_then_supervisor_progresses() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("process.sock");
        let listener = UnixListener::bind(&path).unwrap();
        fn quote(value: &str) -> String {
            format!("'{}'", value.replace('\'', "'\\''"))
        }
        let exe = std::env::current_exe().unwrap();
        // Background + wait forces sh to remain a separate process.
        let command = format!(
            "STROP_PROCESS_TEST_SOCKET={} {} descendant_helper --nocapture & wait",
            quote(path.to_str().unwrap()),
            quote(exe.to_str().unwrap())
        );
        let (tx, rx) = channel();
        let (done_tx, done_rx) = channel();
        let handle = crate::worker::spawn(
            "shell-cancel-test",
            move |r| {
                tx.send(r).unwrap();
            },
            move |token| {
                let result = run_bounded(
                    &crate::cap::mint_host_caps().programs,
                    shell(&command, None),
                    OUTPUT_LIMIT,
                    &token,
                    crate::cap::mint_host_caps().clock,
                );
                done_tx.send(()).unwrap();
                result
            },
        );
        let (mut socket, _) = listener.accept().unwrap();
        let mut byte = [0];
        socket.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"R");
        handle.cancel(CancelReason::Dismissed);
        assert!(matches!(
            rx.recv().unwrap(),
            Outcome::Cancelled(CancelReason::Dismissed)
        ));
        assert_eq!(socket.read(&mut byte).unwrap(), 0);
        done_rx.recv().unwrap();
        assert!(rx.recv().is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn timeout_kills_slow_process_and_reports_wait_failure() {
        let mut req = shell("sleep 10", None);
        req.timeout = Some(Duration::from_millis(80));
        let start = std::time::Instant::now();
        let outcome = run_bounded(
            &crate::cap::mint_host_caps().programs,
            req,
            OUTPUT_LIMIT,
            &CancelToken::fresh(),
            crate::cap::mint_host_caps().clock,
        );
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "timeout must kill child quickly"
        );
        match outcome {
            Outcome::Failed { failure, .. } => {
                assert_eq!(failure.kind, FailureKind::Wait);
                assert!(failure.message.contains("timed out"), "{}", failure.message);
            }
            other => panic!("expected timeout failure, got {other:?}"),
        }
    }
}
