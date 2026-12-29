use super::*;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;
use strop_core::worker::{CancelReason, Outcome};

#[test]
fn leased_cancellation_allows_helper_cleanup_before_reaping() {
    let (ready_tx, ready_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let handle = crate::effect::spawn_effect(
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

fn standalone_process(
    script: &str,
    piped_stdin: bool,
) -> (OwnedProcess, strop_core::worker::CancelHandle) {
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
    let _ = Command::new("kill")
        .arg("-9")
        .arg(grandchild.to_string())
        .status();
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
fn a_lease_that_cannot_be_shut_down_is_an_error() {
    // a pipe end is not a socket: shutdown fails for a reason that matters
    let (read, _write) = std::io::pipe().unwrap();
    let group = Group {
        lease: Some(UnixStream::from(OwnedFd::from(read))),
        ..Group::default()
    };
    let error = group.signal().unwrap_err();
    assert_eq!(error.kind, FailureKind::Io);
    assert!(error.message.starts_with("close process lease"));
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
