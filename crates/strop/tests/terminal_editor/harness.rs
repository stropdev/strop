use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::process::CommandExt,
    },
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

/// The binary under test: `STROP_BIN` names a packaged one (`release-local.sh
/// package`, #520); otherwise the cargo-built debug binary.
pub(crate) fn strop_binary() -> std::path::PathBuf {
    std::env::var_os("STROP_BIN").map_or_else(
        || env!("CARGO_BIN_EXE_strop").into(),
        std::path::PathBuf::from,
    )
}

pub(crate) struct Tui {
    pub(crate) child: Child,
    pub(crate) master: File,
    pub(crate) screen: vt100::Parser,
    pub(crate) output: Vec<u8>,
    pub(crate) trace: std::path::PathBuf,
}
impl Tui {
    pub(crate) fn start(directory: &std::path::Path, trace: &std::path::Path) -> Self {
        Self::spawn(directory, trace, &strop_binary(), true)
    }

    pub(crate) fn spawn(
        directory: &std::path::Path,
        trace: &std::path::Path,
        binary: &std::path::Path,
        capture: bool,
    ) -> Self {
        Self::spawn_with_env(
            directory,
            trace,
            binary,
            capture,
            directory,
            &std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
        )
    }

    pub(crate) fn spawn_with_env(
        directory: &std::path::Path,
        trace: &std::path::Path,
        binary: &std::path::Path,
        capture: bool,
        home: &std::path::Path,
        path: &std::ffi::OsStr,
    ) -> Self {
        Self::spawn_with_args(directory, trace, binary, capture, home, path, &[])
    }

    /// `spawn_with_env` that also passes `args` to the editor (a file to open).
    pub(crate) fn spawn_with_args(
        directory: &std::path::Path,
        trace: &std::path::Path,
        binary: &std::path::Path,
        capture: bool,
        home: &std::path::Path,
        path: &std::ffi::OsStr,
        args: &[&str],
    ) -> Self {
        // Open the PTY master and slave atomically with O_CLOEXEC so concurrent
        // test threads running `Command::spawn` (e.g. `strop headless` oracles)
        // can never inherit a live PTY descriptor across fork/exec.
        // SAFETY: posix_openpt opens a new PTY master fd with O_CLOEXEC.
        let master_fd =
            unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        assert_ne!(
            master_fd,
            -1,
            "posix_openpt: {}",
            io::Error::last_os_error()
        );
        // SAFETY: master_fd is a newly opened, uniquely owned PTY master descriptor.
        let master = unsafe { File::from_raw_fd(master_fd) };
        // SAFETY: master is a live PTY master descriptor.
        assert_eq!(unsafe { libc::grantpt(master.as_raw_fd()) }, 0);
        // SAFETY: master is a live PTY master descriptor.
        assert_eq!(unsafe { libc::unlockpt(master.as_raw_fd()) }, 0);
        let mut pts_buf = [0 as libc::c_char; 256];
        // SAFETY: master is a live PTY master and pts_buf is a valid writable buffer.
        assert_eq!(
            unsafe { libc::ptsname_r(master.as_raw_fd(), pts_buf.as_mut_ptr(), pts_buf.len()) },
            0
        );
        // SAFETY: pts_buf holds a NUL-terminated slave PTY path from ptsname_r.
        let slave_fd = unsafe {
            libc::open(
                pts_buf.as_ptr(),
                libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
            )
        };
        assert_ne!(slave_fd, -1, "open pts: {}", io::Error::last_os_error());
        // SAFETY: slave_fd is a newly opened, uniquely owned PTY slave descriptor.
        let slave = unsafe { File::from_raw_fd(slave_fd) };
        let size = libc::winsize {
            ws_row: 30,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: master is a live PTY master and size is initialized.
        assert_eq!(
            unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) },
            0
        );
        // SAFETY: the owned master remains live; nonblocking I/O uses poll below.
        let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
        assert_ne!(flags, -1);
        // SAFETY: the owned master remains live; nonblocking I/O uses poll below.
        let status =
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) };
        assert_ne!(status, -1);
        let runtime_dir = home.join("run");
        let _ = std::fs::create_dir_all(&runtime_dir);
        let mut command = Command::new(binary);
        command
            .env_clear()
            .env("PATH", path)
            .current_dir(directory)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", &runtime_dir)
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .env_remove("STROP_LOG")
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        if capture {
            command
                .arg(format!("--log={}", trace.display()))
                .arg("--log-content");
        }
        command.args(args);
        // SAFETY: pre_exec performs only async-signal-safe session/tty syscalls;
        // stdin is the child-owned duplicate of this test's PTY slave.
        unsafe {
            command.pre_exec(child_session);
        }
        let child = command.spawn().unwrap();
        Self {
            child,
            master,
            screen: vt100::Parser::new(30, 120, 0),
            output: Vec::new(),
            trace: trace.to_path_buf(),
        }
    }
    pub(crate) fn recent_trace(&self) -> String {
        std::fs::read_to_string(&self.trace)
            .unwrap_or_default()
            .lines()
            .rev()
            .filter(|line| {
                line.contains("terminal.update")
                    || line.contains("terminal.start")
                    || line.contains("\"event\":\"error\"")
                    || line.contains("\"event\":\"panic\"")
            })
            .map(|line| line.chars().take(1200).collect::<String>())
            .take(12)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// This fixture explicitly opted into terminal content capture.
    /// Show only consented key actions on a byte mismatch; source input
    /// stays private in ordinary editor sessions.
    pub(crate) fn recent_input_trace(&self) -> String {
        std::fs::read_to_string(&self.trace)
            .unwrap_or_default()
            .lines()
            .rev()
            .filter(|line| line.contains("\"kind\":\"action\"") && line.contains("\"Input\""))
            .take(24)
            .map(|line| line.chars().take(700).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(crate) fn poll(&self, events: libc::c_short, deadline: Instant) {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "terminal deadline");
        let mut descriptor = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: owned descriptor and initialized writable pollfd storage.
        let ready = unsafe {
            libc::poll(
                &mut descriptor,
                1,
                left.as_millis().min(i32::MAX as u128) as i32,
            )
        };
        assert!(
            ready > 0 || io::Error::last_os_error().kind() == io::ErrorKind::Interrupted,
            "terminal poll timed out:\n{}\nrecent trace:\n{}\nrecent input:\n{}",
            self.screen.screen().contents(),
            self.recent_trace(),
            self.recent_input_trace()
        );
    }
    /// Soft poll: false on deadline instead of asserting (retry loops).
    pub(crate) fn poll_soft(&self, events: libc::c_short, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let mut descriptor = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: owned descriptor and initialized writable pollfd storage.
        let timeout_ms = left.as_millis().clamp(1, i32::MAX as u128) as i32;
        let ready = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
        ready > 0
    }
    /// Sleep in `poll(POLLIN)` until the PTY produces bytes (or `budget` expires),
    /// then drain every byte currently buffered without allocating screen snapshots.
    /// Returns `true` if any bytes were read.
    pub(crate) fn read_more(&mut self, budget: Duration) -> bool {
        let deadline = Instant::now() + budget;
        let mut got = false;
        let mut bytes = [0; 8192];
        loop {
            match self.master.read(&mut bytes) {
                Ok(0) => return got,
                Ok(count) => {
                    got = true;
                    if self.output.len() < 64 * 1024 {
                        let keep = count.min(64 * 1024 - self.output.len());
                        self.output.extend_from_slice(&bytes[..keep]);
                    }
                    self.screen.process(&bytes[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if got || !self.poll_soft(libc::POLLIN, deadline) {
                        return got;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.raw_os_error() == Some(libc::EIO) => return got,
                Err(error) => panic!("terminal read: {error}"),
            }
        }
    }
    /// Soft wait: None on budget expiry instead of asserting (retry loops).
    pub(crate) fn until_soft(
        &mut self,
        budget: Duration,
        predicate: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let deadline = Instant::now() + budget;
        loop {
            let screen = self.screen.screen().contents();
            if predicate(&screen) {
                return Some(screen);
            }
            if Instant::now() >= deadline {
                return None;
            }
            let mut bytes = [0; 8192];
            match self.master.read(&mut bytes) {
                Ok(0) => return None,
                Ok(count) => {
                    if self.output.len() < 64 * 1024 {
                        let keep = count.min(64 * 1024 - self.output.len());
                        self.output.extend_from_slice(&bytes[..keep]);
                    }
                    self.screen.process(&bytes[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if !self.poll_soft(libc::POLLIN, deadline) {
                        return None;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // Linux reports EIO (rather than EOF) after the last
                // PTY slave closes. This soft wait treats a closed
                // output stream as completion; wait_exit still checks
                // the child's actual exit status separately.
                Err(error) if error.raw_os_error() == Some(libc::EIO) => return None,
                Err(error) => panic!("terminal read: {error}"),
            }
        }
    }
    /// Reap only this fixture's editor. Keep draining its PTY while
    /// waiting, so the child cannot block on a full output pipe;
    /// expiry names the visible owner and recent consented trace.
    pub(crate) fn wait_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "terminal editor did not exit: {}\nrecent trace:\n{}",
                self.screen.screen().contents(),
                self.recent_trace()
            );
            let _ = self.until_soft(Duration::from_millis(16), |_| false);
        }
    }

    /// The editor must exit 0. Its stderr is the PTY, so a failure's
    /// reason is on the screen it left behind (the main screen, after the
    /// alternate one is gone): drain what is still in flight, then show
    /// the status, that screen, the raw tail and the trace.
    pub(crate) fn expect_clean_exit(&mut self, what: &str) {
        let status = self.wait_exit();
        // EIO/EOF ends this once the exited child's last bytes are read.
        let _ = self.until_soft(Duration::from_secs(2), |_| false);
        if status.success() {
            return;
        }
        let tail = &self.output[self.output.len().saturating_sub(2048)..];
        let trace = std::fs::read_to_string(&self.trace).unwrap_or_default();
        let last_events = trace
            .lines()
            .rev()
            .take(8)
            .map(|line| line.chars().take(400).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        panic!(
            "{what}: {status}\nscreen after exit:\n{}\nlast terminal bytes:\n{}\n\
             recent trace:\n{}\nlast trace events (newest first):\n{last_events}",
            self.screen.screen().contents(),
            String::from_utf8_lossy(tail).escape_debug(),
            self.recent_trace(),
        );
    }

    pub(crate) fn send(&mut self, mut bytes: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !bytes.is_empty() {
            match self.master.write(bytes) {
                Ok(0) => panic!("terminal write closed"),
                Ok(count) => bytes = &bytes[count..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    self.poll(libc::POLLOUT, deadline)
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("terminal write: {error}"),
            }
        }
    }
    pub(crate) fn until(&mut self, predicate: impl Fn(&str) -> bool) -> String {
        // This session carries a consented terminal capture throughout:
        // per-update frame records and snapshot searches legitimately cost
        // seconds on slow debug runners. A minute still distinguishes a
        // slow drain from a hang.
        self.until_within(Duration::from_secs(60), predicate)
    }
    /// Slow runners process a consented capture's flood of full-frame
    /// records on the editor thread; a minute still distinguishes a drain
    /// from a hang.
    pub(crate) fn until_within(
        &mut self,
        budget: Duration,
        predicate: impl Fn(&str) -> bool,
    ) -> String {
        self.until_cells(budget, |screen| predicate(&screen.contents()))
    }
    /// As [`Tui::until_within`], for a condition on the cells' attributes.
    pub(crate) fn until_cells(
        &mut self,
        budget: Duration,
        predicate: impl Fn(&vt100::Screen) -> bool,
    ) -> String {
        let deadline = Instant::now() + budget;
        loop {
            let screen = self.screen.screen().contents();
            if predicate(self.screen.screen()) {
                return screen;
            }
            if let Some(status) = self.child.try_wait().unwrap() {
                panic!("terminal editor exited early ({status}): {screen}");
            }
            assert!(
                Instant::now() < deadline,
                "terminal condition timed out: {screen}"
            );
            let mut bytes = [0; 8192];
            match self.master.read(&mut bytes) {
                Ok(0) => panic!("terminal read closed: {screen}"),
                Ok(count) => {
                    if self.output.len() < 64 * 1024 {
                        let keep = count.min(64 * 1024 - self.output.len());
                        self.output.extend_from_slice(&bytes[..keep]);
                    }
                    self.screen.process(&bytes[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    self.poll(libc::POLLIN, deadline)
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => panic!("terminal read: {error}: {screen}"),
            }
        }
    }
}

/// Inspection-mode rows carry the numbered gutter (0065): match the
/// post-number text, the same shape the split-geometry checks use.
pub(crate) fn numbered_line(screen: &str, expected: &str) -> bool {
    screen.lines().any(|row| {
        // The asynchronous Git sign can arrive before the text is polled.
        let row = strip_track(row);
        row.strip_prefix('▎')
            .unwrap_or(row)
            .trim_start()
            .split_once(' ')
            .is_some_and(|(number, text)| {
                number.bytes().all(|byte| byte.is_ascii_digit()) && text.trim() == expected
            })
    })
}

#[test]
fn a_git_sign_does_not_hide_or_replace_the_line_number() {
    assert!(numbered_line("   1  honey", "honey"));
    assert!(numbered_line("▎  1  honey  ▐", "honey"));
    assert!(!numbered_line("▎  honey", "honey"));
    assert!(!numbered_line("▎  1  honeybee", "honey"));
}

impl Drop for Tui {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}
/// 0064 §1: every pane reserves its last column for the scrollbar
/// track (`│`/`▐`/`▎`), so full-row comparisons ignore that cell.
/// A row of a list surface (status, log, files: 0100 §3.5): no line
/// numbers, only a sign column — the cursor's `▌` or a nested row's `│`.
/// A list row reading `expected`, its right-aligned diffstat (`+2 -0`)
/// ignored: the stat arrives on its own, after the row is listed.
pub(crate) fn list_row(screen: &str, expected: &str) -> bool {
    screen.lines().any(|row| {
        let row = strip_track(row).trim_start_matches(['▌', '│']).trim_start();
        row.strip_prefix(expected)
            .is_some_and(|rest| rest.is_empty() || diffstat(rest.trim_start()))
    })
}
/// `+N -M`, the status list's per-file stat.
fn diffstat(text: &str) -> bool {
    let count = |word: &str, sign: char| {
        word.strip_prefix(sign)
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
    };
    matches!(
        text.split_whitespace().collect::<Vec<_>>()[..],
        [added, removed] if count(added, '+') && count(removed, '-')
    )
}
/// A ruled heading (0100 §3.2): `─ Name ──────── fact`.
pub(crate) fn heading_row(screen: &str, name: &str, fact: &str) -> bool {
    screen.lines().any(|row| {
        let row = strip_track(row);
        row.starts_with('─')
            && row.contains(&format!(" {name} ─"))
            && row.ends_with(&format!("─ {fact}"))
    })
}
pub(crate) fn strip_track(row: &str) -> &str {
    let trimmed = row.trim();
    trimmed
        .strip_suffix(['\u{2502}', '▐', '\u{258e}'])
        .map_or(trimmed, str::trim_end)
}
pub(crate) fn line(screen: &str, expected: &str) -> bool {
    screen.lines().any(|line| strip_track(line) == expected)
}

/// The child's session and controlling terminal, between fork and exec.
fn child_session() -> io::Result<()> {
    // SAFETY: setsid takes no pointers and is async-signal-safe.
    let session = unsafe { libc::setsid() };
    if session == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: descriptor 0 is the child-owned PTY slave; TIOCSCTTY takes an integer.
    let attached = unsafe { libc::ioctl(0, libc::TIOCSCTTY as _, 0) };
    if attached == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
