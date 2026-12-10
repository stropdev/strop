//! Worker-only child ownership. Cancellation revokes a private Unix process group
//! or a helper's lease; only its owner may revoke the capability and reap the PID.
mod capture;
use crate::worker::{CancelToken, Failure, FailureKind};
pub use capture::{
    capture, capture_with, stream_with, CaptureError, CapturePolicy, CommandOutput, StdinPolicy,
    StreamError, StreamOutput, StreamPolicy,
};
use parking_lot::Mutex;
use std::io;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus};
use std::sync::Arc;

#[derive(Default)]
struct Group {
    pid: Option<u32>,
    /// Set by a cancellation racing the unix spawn; read when the child
    /// lands so the race still revokes it. Unix spawn paths only.
    cancelled: bool,
    lease: Option<std::os::unix::net::UnixStream>,
}
impl Group {
    fn signal(&self) -> Result<(), Failure> {
        if let Some(lease) = &self.lease {
            return match lease.shutdown(std::net::Shutdown::Write) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotConnected => Ok(()),
                Err(error) => Err(Failure::new(
                    FailureKind::Io,
                    format!("close process lease: {error}"),
                )),
            };
        }
        if let Some(pid) = self.pid {
            // SAFETY: this positive PID belongs to our unreaped child, launched
            // with process_group(0). The mutex serializes signalling and revocation;
            // negation targets only that private group. std cannot signal groups.
            if unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) } == -1 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(Failure::new(
                        FailureKind::Io,
                        format!("kill process group: {error}"),
                    ));
                }
            }
        }
        Ok(())
    }
    fn cancel(&mut self) -> Result<(), Failure> {
        self.cancelled = true;
        self.signal()
    }
}

/// Owns both the child and the cancellation capability. Never put this in editor
/// state: Drop may wait, so it belongs exclusively to a worker stack.
pub struct OwnedProcess {
    child: Child,
    group: Arc<Mutex<Group>>,
    token: CancelToken,
    reaped: bool,
}
impl OwnedProcess {
    pub fn spawn(command: &mut Command, token: &CancelToken) -> Result<Self, Failure> {
        Self::spawn_unix(command, token, None)
    }

    /// The helper must own descendant cleanup and exit after lease EOF.
    /// Unlike an ordinary group child, it may establish a controlling session.
    pub fn spawn_leased(
        command: &mut Command,
        token: &CancelToken,
        lease: std::os::unix::net::UnixStream,
    ) -> Result<Self, Failure> {
        Self::spawn_unix(command, token, Some(lease))
    }

    fn spawn_unix(
        command: &mut Command,
        token: &CancelToken,
        lease: Option<std::os::unix::net::UnixStream>,
    ) -> Result<Self, Failure> {
        use std::os::unix::process::CommandExt;
        if lease.is_none() {
            command.process_group(0);
        }
        let group = Arc::new(Mutex::new(Group {
            lease,
            ..Group::default()
        }));
        let callback = group.clone();
        token.register_cancel_resource(move || callback.lock().cancel())?;
        if token.is_cancelled() {
            token.clear_cancel_resource();
            return Err(Failure::new(
                FailureKind::Unavailable,
                "process cancelled before spawn",
            ));
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                token.clear_cancel_resource();
                return Err(Failure::new(FailureKind::Spawn, error.to_string()));
            }
        };
        let process = Self {
            child,
            group,
            token: token.clone(),
            reaped: false,
        };
        {
            let mut group = process.group.lock();
            group.pid = Some(process.child.id());
            if group.cancelled || token.is_cancelled() {
                group.cancel()?;
            }
        }
        Ok(process)
    }
    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }
    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }
    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }
    pub fn terminate(&mut self) -> Result<(), Failure> {
        self.group.lock().signal()
    }

    /// Observe without reaping: descendants may still hold pipes, and cancellation
    /// must retain its PID reservation until those descendants have been killed.
    pub fn has_exited(&self) -> Result<bool, Failure> {
        child_has_exited(&self.child)
    }
    /// Wait with cancellation intact, then revoke before reaping. A callback
    /// detached from CancelToken can never signal a reused PID.
    pub fn wait(&mut self) -> Result<ExitStatus, Failure> {
        // Retain the signalling capability throughout the wait. Even a caller
        // waiting before termination must remain cancellable.
        while !self.reaped && !self.has_exited()? {
            std::thread::park_timeout(std::time::Duration::from_millis(20));
        }
        self.group.lock().pid = None;
        loop {
            match self.child.wait() {
                Ok(status) => {
                    self.reaped = true;
                    self.token.clear_cancel_resource();
                    return Ok(status);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Failure::new(FailureKind::Wait, error.to_string())),
            }
        }
    }
}
impl Drop for OwnedProcess {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.terminate();
            // A leased helper must finish its own cross-group cleanup; killing it
            // here would bypass that ownership protocol and orphan its descendants.
            if self.group.lock().lease.is_none() {
                let _ = self.child.kill();
            }
            let _ = self.wait();
        }
        self.token.clear_cancel_resource();
    }
}

/// Worker-only observation that retains an owned child's PID reservation.
/// Call before `Child::wait`/`try_wait`; reaping ends that reservation.
pub(crate) fn child_has_exited(child: &Child) -> Result<bool, Failure> {
    // SAFETY: zero initializes siginfo_t; waitid writes it on success.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: child is owned and unreaped. WNOWAIT preserves its PID;
        // WNOHANG prevents blocking. The output pointer is valid.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == 0 {
            // SAFETY: successful waitid initialized the platform layout.
            return Ok(unsafe { info.si_pid() } != 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(Failure::new(FailureKind::Wait, error.to_string()));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::worker::{self, CancelReason, Outcome};
    use std::io::Read;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn leased_cancellation_allows_helper_cleanup_before_reaping() {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let handle = worker::spawn_effect(
            "leased-cleanup-test",
            move |outcome| {
                done_tx.send(outcome).unwrap();
            },
            move |token| {
                let (lease, child_lease) = UnixStream::pair().unwrap();
                let mut command = Command::new("/bin/sh");
                command
                    .args(["-c", "printf READY; cat >/dev/null; printf CLEANED"])
                    .stdin(Stdio::from(OwnedFd::from(child_lease)))
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                let mut process = OwnedProcess::spawn_leased(&mut command, &token, lease).unwrap();
                let mut stdout = process.take_stdout().unwrap();
                let mut ready = [0; 5];
                stdout.read_exact(&mut ready).unwrap();
                assert_eq!(&ready, b"READY");
                ready_tx.send(()).unwrap();
                let mut output = Vec::new();
                stdout.read_to_end(&mut output).unwrap();
                let status = process.wait().unwrap();
                Outcome::Success((output, status.success()))
            },
        );
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        handle.cancel(CancelReason::Shutdown);
        let outcome = done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let Outcome::Success((output, successful)) = outcome else {
            panic!("cleanup outcome lost: {outcome:?}");
        };
        assert!(successful);
        assert_eq!(output, b"CLEANED");
    }

    /// The group keeps the lease it was spawned with for as long as the process
    /// is owned: the helper sees no EOF until the owner revokes it. A spawn that
    /// dropped the lease would end the helper's lease at once. The owner runs on
    /// its own thread and the test only waits for its answers, so a mutated
    /// signalling or wait path fails in seconds instead of hanging the run.
    #[test]
    fn the_spawned_group_holds_its_lease_until_it_is_revoked() {
        let (answers, answered) = mpsc::channel();
        std::thread::spawn(move || {
            let (token, _handle) = CancelToken::standalone();
            let (lease, helper_side) = UnixStream::pair().unwrap();
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "exit 0"])
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let mut process = OwnedProcess::spawn_leased(&mut command, &token, lease).unwrap();
            let mut byte = [0u8; 1];
            helper_side.set_nonblocking(true).unwrap();
            let held = (&helper_side).read(&mut byte).map_err(|error| error.kind());
            helper_side.set_nonblocking(false).unwrap();
            helper_side
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            process.terminate().unwrap();
            let revoked = (&helper_side).read(&mut byte).map_err(|error| error.kind());
            answers.send((held, revoked)).unwrap();
            let _ = process.wait();
        });
        let (held, revoked) = answered
            .recv_timeout(Duration::from_secs(5))
            .expect("the owner answered");
        assert_eq!(
            held,
            Err(io::ErrorKind::WouldBlock),
            "the owned process still holds the lease"
        );
        assert_eq!(revoked, Ok(0), "revoking ends the lease");
    }

    fn standalone_process(script: &str, piped_stdin: bool) -> (OwnedProcess, worker::CancelHandle) {
        let (token, handle) = CancelToken::standalone();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", script])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if piped_stdin {
            command.stdin(Stdio::piped());
        }
        (OwnedProcess::spawn(&mut command, &token).unwrap(), handle)
    }

    /// Whether the process is gone: absent, or a zombie waiting to be reaped.
    fn is_dead(pid: u32) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => true,
            Ok(stat) => stat
                .rsplit(')')
                .next()
                .is_some_and(|rest| rest.trim_start().starts_with('Z')),
        }
    }

    #[test]
    fn terminating_kills_the_whole_process_group() {
        let (mut process, _handle) = standalone_process("sleep 30 & echo $!; wait", false);
        let mut stdout = process.take_stdout().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(&mut stdout), &mut line).unwrap();
        let grandchild: u32 = line.trim().parse().unwrap();
        assert!(!is_dead(grandchild));
        process.terminate().unwrap();
        let status = process.wait().unwrap();
        assert!(!status.success());
        for _ in 0..100 {
            if is_dead(grandchild) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // do not leave it behind
        unsafe { libc::kill(grandchild as libc::pid_t, libc::SIGKILL) };
        panic!("the group's other member survived the signal");
    }

    #[test]
    fn signalling_a_group_that_is_gone_is_not_an_error() {
        let group = Group {
            pid: Some(i32::MAX as u32 - 1),
            ..Group::default()
        };
        assert!(group.signal().is_ok());
        assert!(Group::default().signal().is_ok());
    }

    #[test]
    fn a_lease_that_cannot_be_shut_down_is_an_error_but_an_unconnected_one_is_not() {
        use std::os::fd::FromRawFd;
        // a pipe end is not a socket: shutdown fails for a reason that matters
        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        drop(write);
        let group = Group {
            lease: Some(UnixStream::from(read)),
            ..Group::default()
        };
        let error = group.signal().unwrap_err();
        assert_eq!(error.kind, FailureKind::Io);
        assert!(error.message.starts_with("close process lease"));
        // a socket that was never connected has nothing to shut down
        let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
        assert!(fd >= 0);
        let group = Group {
            lease: Some(UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) })),
            ..Group::default()
        };
        assert!(group.signal().is_ok());
    }

    #[test]
    fn stdin_is_taken_once_and_the_exit_status_is_the_childs() {
        let (mut process, _handle) = standalone_process("exit 3", true);
        assert!(process.take_stdin().is_some());
        assert!(process.take_stdin().is_none());
        assert!(process.take_stdout().is_some());
        assert!(process.take_stderr().is_none(), "stderr was not piped");
        let status = process.wait().unwrap();
        assert_eq!(status.code(), Some(3));
        // a reaped child cannot be observed any more
        assert!(process.has_exited().is_err());
    }

    #[test]
    fn cancelling_during_a_wait_still_kills_the_child() {
        let (answers, answered) = mpsc::channel();
        let (handles, handle_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut process, handle) = standalone_process("sleep 30", false);
            handles.send(handle).unwrap();
            let status = process.wait().unwrap();
            answers.send(status.success()).unwrap();
        });
        let handle = handle_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        handle.cancel(CancelReason::Shutdown);
        assert_eq!(answered.recv_timeout(Duration::from_secs(5)), Ok(false));
    }

    #[test]
    fn observing_a_child_that_cannot_be_observed_is_an_error() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .unwrap();
        child.wait().unwrap();
        let (answers, answered) = mpsc::channel();
        std::thread::spawn(move || {
            answers
                .send(child_has_exited(&child).map_err(|f| f.kind))
                .unwrap();
        });
        assert_eq!(
            answered.recv_timeout(Duration::from_secs(5)),
            Ok(Err(FailureKind::Wait))
        );
    }
}
