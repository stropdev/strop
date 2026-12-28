//! UNIX-2 (#1172): `Ctrl-Z` suspends the TUI cleanly with `SIGTSTP`, leaving
//! raw mode, alternate screen, kitty keyboard enhancement, bracketed paste and
//! mouse capture before stopping; `SIGCONT` re-establishes all four, repaints
//! and runs a non-blocking open-file check on disk.
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct PtyChild {
    child: Child,
    master: File,
    output: Vec<u8>,
    screen: vt100::Parser,
}

impl PtyChild {
    fn spawn(dir: &std::path::Path, file: &std::path::Path) -> Self {
        let (mut master, mut slave) = (-1, -1);
        let mut size = std::mem::MaybeUninit::new(libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        });
        // SAFETY: valid output pointers and initialized winsize for openpty.
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut::<libc::termios>(),
                    size.as_mut_ptr(),
                )
            },
            0
        );
        // SAFETY: openpty returned uniquely owned fds.
        let master = unsafe { File::from_raw_fd(master) };
        // SAFETY: openpty returned uniquely owned fds.
        let slave = unsafe { File::from_raw_fd(slave) };
        // SAFETY: owned master fd; set O_NONBLOCK for bounded reads.
        unsafe {
            let flags = libc::fcntl(master.as_raw_fd(), libc::F_GETFL);
            assert!(flags >= 0);
            assert_eq!(
                libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK),
                0
            );
        }
        let slave_in = slave.try_clone().unwrap();
        let slave_out = slave.try_clone().unwrap();
        let slave_fd = slave.as_raw_fd();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_strop"));
        cmd.current_dir(dir)
            .arg(file)
            .env("HOME", dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("TERM", "xterm-256color")
            .env_remove("STROP_LOG")
            .stdin(Stdio::from(slave_in))
            .stdout(Stdio::from(slave_out))
            .stderr(Stdio::from(slave));
        // SAFETY: pre_exec uses only async-signal-safe setsid and ioctl(TIOCSCTTY).
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() < 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(slave_fd, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn().unwrap();
        Self {
            child,
            master,
            output: Vec::new(),
            screen: vt100::Parser::new(24, 80, 0),
        }
    }

    fn drain_for(
        &mut self,
        timeout: Duration,
        mut stop: impl FnMut(&[u8], &vt100::Screen) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 4096];
        loop {
            if stop(&self.output, self.screen.screen()) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            let mut pfd = libc::pollfd {
                fd: self.master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: valid pollfd for owned master fd.
            let ready = unsafe { libc::poll(&mut pfd, 1, 20) };
            if ready > 0 {
                match self.master.read(&mut buf) {
                    Ok(0) => return stop(&self.output, self.screen.screen()),
                    Ok(n) => {
                        self.output.extend_from_slice(&buf[..n]);
                        self.screen.process(&buf[..n]);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(_) => return stop(&self.output, self.screen.screen()),
                }
            }
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
        self.master.flush().unwrap();
    }
}

impl Drop for PtyChild {
    fn drop(&mut self) {
        let pid = self.child.id() as libc::pid_t;
        // SAFETY: best-effort cleanup if a test panics while child is stopped.
        unsafe {
            libc::kill(pid, libc::SIGCONT);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn ctrl_z_suspends_restoring_terminal_and_sigcont_resumes_with_disk_check() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "BEFORE_SUSPEND\n").unwrap();

    let mut pty = PtyChild::spawn(dir.path(), &file);
    assert!(
        pty.drain_for(Duration::from_secs(10), |_, screen| {
            let text = screen.contents();
            text.contains("BEFORE_SUSPEND") && text.contains("NORMAL")
        }),
        "editor never painted initial frame"
    );

    let before_suspend = pty.output.len();
    // Send Ctrl-Z (0x1a).
    pty.send(b"\x1a");

    // Wait for the child to stop with SIGTSTP/SIGSTOP.
    let pid = pty.child.id() as libc::pid_t;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stopped = false;
    while Instant::now() < deadline {
        let _ = pty.drain_for(Duration::from_millis(25), |_, _| false);
        let mut status: libc::c_int = 0;
        // SAFETY: valid waitpid on our own child process with WUNTRACED | WNOHANG.
        let res = unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED | libc::WNOHANG) };
        if res == pid && libc::WIFSTOPPED(status) {
            let sig = libc::WSTOPSIG(status);
            assert!(
                sig == libc::SIGTSTP || sig == libc::SIGSTOP,
                "unexpected stop signal {sig}"
            );
            stopped = true;
            break;
        }
    }
    assert!(stopped, "editor did not stop with SIGTSTP after Ctrl-Z");
    // Drain any buffered terminal teardown bytes.
    let _ = pty.drain_for(Duration::from_millis(100), |_, _| false);

    let suspend_bytes = &pty.output[before_suspend..];
    assert!(
        contains(suspend_bytes, b"\x1b[?1049l"),
        "expected LeaveAlternateScreen before SIGTSTP"
    );
    assert!(
        contains(suspend_bytes, b"\x1b[<1u"),
        "expected PopKeyboardEnhancementFlags before SIGTSTP"
    );
    assert!(
        contains(suspend_bytes, b"\x1b[?2004l"),
        "expected DisableBracketedPaste before SIGTSTP"
    );
    assert!(
        contains(suspend_bytes, b"\x1b[?1002l"),
        "expected mouse release before SIGTSTP"
    );

    // Modify the open file externally while strop is suspended.
    std::fs::write(&file, "AFTER_RESUME_FROM_DISK\n").unwrap();

    let before_resume = pty.output.len();
    // Resume the stopped editor with SIGCONT.
    // SAFETY: sending SIGCONT to our own stopped child process.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGCONT) }, 0);

    assert!(
        pty.drain_for(Duration::from_secs(10), |out, screen| {
            let resumed = &out[before_resume..];
            let text = screen.contents();
            contains(resumed, b"\x1b[?1049h")
                && contains(resumed, b"\x1b[?2004h")
                && contains(resumed, b"\x1b[>15u")
                && contains(resumed, b"\x1b[?1002h")
                && text.contains("AFTER_RESUME_FROM_DISK")
                && text.contains("reloaded")
        }),
        "editor did not restore terminal modes and reload external change after SIGCONT:\n{}",
        pty.screen.screen().contents()
    );

    // Clean quit after resume.
    pty.send(b":q\r");
    let status = pty.child.wait().unwrap();
    assert!(
        status.success(),
        "expected clean exit after resume: {status}"
    );
}
