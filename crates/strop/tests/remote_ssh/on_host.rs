//! Real-OpenSSH journeys for `strop --on-host ssh://host/path` (#1101):
//! - Host has `strop` installed: open, edit, save, file picker, and Git status over a real PTY.
//! - Host lacks `strop`: prompt prints version-pinned install command, `n` declines cleanly,
//!   `y` installs via remote `install.sh` (served by a hermetic local `curl` stub) and starts.
//! - Non-`Linux x86_64` host: refused before any install prompt.
//! - Older bridge peer: version/range mismatch reported cleanly without entering raw mode.
//! - Auth failure (`denied`) and unknown host key (`untrusted`): ssh stderr reported cleanly
//!   without entering raw mode.
use super::*;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

struct OnHostFixture {
    dir: tempfile::TempDir,
    local_path: OsString,
    remote_home: PathBuf,
    remote_bin: PathBuf,
}

impl OnHostFixture {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .tempdir_in(std::fs::canonicalize(std::env::temp_dir()).unwrap())
            .unwrap();
        let root = dir.path();
        let local_bin = root.join("local_bin");
        let remote_bin = root.join("remote_bin");
        let remote_home = root.join("remote_home");
        std::fs::create_dir(&local_bin).unwrap();
        std::fs::create_dir(&remote_bin).unwrap();
        std::fs::create_dir_all(remote_home.join(".local/bin")).unwrap();
        std::fs::create_dir(root.join("local_home")).unwrap();

        for name in ["host", "client", "denied"] {
            successful(
                Command::new("ssh-keygen")
                    .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                    .arg(root.join(name)),
            );
        }
        let public = std::fs::read_to_string(root.join("host.pub")).unwrap();
        std::fs::write(root.join("known_hosts"), format!("fixture {public}")).unwrap();
        std::fs::copy(root.join("client.pub"), root.join("authorized_keys")).unwrap();
        let username = String::from_utf8(successful(Command::new("id").arg("-un")).stdout).unwrap();
        let server = root.join("sshd_config");
        std::fs::write(
            &server,
            format!(
                "HostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPermitRootLogin yes\nLogLevel ERROR\nSubsystem sftp internal-sftp\nSetEnv HOME={} PATH={}:/usr/bin:/bin\n",
                root.join("host").display(),
                root.join("authorized_keys").display(),
                remote_home.display(),
                remote_bin.display(),
            ),
        )
        .unwrap();
        let config = root.join("ssh_config");
        std::fs::write(
            &config,
            format!(
                "Host denied\n IdentityFile {}\nHost * !denied\n IdentityFile {}\nHost untrusted\n HostKeyAlias untrusted\nHost *\n HostName 127.0.0.1\n User {}\n IdentitiesOnly yes\n IdentityAgent none\n HostKeyAlias fixture\n UserKnownHostsFile {}\n GlobalKnownHostsFile /dev/null\n ProxyCommand /usr/sbin/sshd -i -e -f {}\n",
                root.join("denied").display(),
                root.join("client").display(),
                username.trim(),
                root.join("known_hosts").display(),
                quoted(&server),
            ),
        )
        .unwrap();
        let wrapper = local_bin.join("ssh");
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nexec /usr/bin/ssh -F {} \"$@\"\n",
                quoted(&config)
            ),
        )
        .unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

        let mut paths = vec![local_bin];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
        let local_path = std::env::join_paths(paths).unwrap();
        Self {
            dir,
            local_path,
            remote_home,
            remote_bin,
        }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn strop_bin() -> PathBuf {
        std::env::var_os("STROP_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_strop")))
    }

    fn install_remote_strop(&self) {
        std::os::unix::fs::symlink(Self::strop_bin(), self.remote_bin.join("strop")).unwrap();
    }

    fn write_remote_tool(&self, name: &str, script: &str) {
        let path = self.remote_bin.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(Self::strop_bin());
        cmd.current_dir(self.root())
            .env_clear()
            .env("PATH", &self.local_path)
            .env("HOME", self.root().join("local_home"))
            .env("XDG_CONFIG_HOME", self.root().join("local_config"))
            .env("XDG_STATE_HOME", self.root().join("local_state"))
            .env("XDG_RUNTIME_DIR", self.root().join("local_run"))
            .env("TERM", "xterm-256color")
            .args(args);
        cmd
    }

    fn spawn_pty(&self, args: &[&str]) -> PtyRun {
        PtyRun::spawn(self.command(args))
    }
}

struct PtyRun {
    child: Child,
    master: std::fs::File,
    screen: vt100::Parser,
    output: Vec<u8>,
}

impl PtyRun {
    fn spawn(mut cmd: Command) -> Self {
        // SAFETY: posix_openpt opens a new PTY master fd with O_CLOEXEC.
        let master_fd =
            unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
        assert_ne!(master_fd, -1);
        // SAFETY: newly opened uniquely owned PTY master descriptor.
        let master = unsafe { std::fs::File::from_raw_fd(master_fd) };
        // SAFETY: master is a live PTY master descriptor.
        assert_eq!(unsafe { libc::grantpt(master.as_raw_fd()) }, 0);
        // SAFETY: master is a live PTY master descriptor.
        assert_eq!(unsafe { libc::unlockpt(master.as_raw_fd()) }, 0);
        let mut pts = [0 as libc::c_char; 256];
        // SAFETY: master is a live PTY master and pts is valid writable storage.
        assert_eq!(
            unsafe { libc::ptsname_r(master.as_raw_fd(), pts.as_mut_ptr(), pts.len()) },
            0
        );
        // SAFETY: pts holds a NUL-terminated slave PTY path.
        let slave_fd = unsafe {
            libc::open(
                pts.as_ptr(),
                libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
            )
        };
        assert_ne!(slave_fd, -1);
        // SAFETY: newly opened uniquely owned PTY slave descriptor.
        let slave = unsafe { std::fs::File::from_raw_fd(slave_fd) };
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
        // SAFETY: owned master fd; O_NONBLOCK enables polled reads.
        let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
        assert_ne!(flags, -1);
        // SAFETY: owned master fd.
        assert_ne!(
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) },
            -1
        );
        cmd.stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        // SAFETY: pre_exec runs only async-signal-safe setsid/ioctl.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn().unwrap();
        Self {
            child,
            master,
            screen: vt100::Parser::new(30, 120, 0),
            output: Vec::new(),
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
    }

    fn read_once(&mut self, timeout_ms: i32) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: owned fd and initialized pollfd.
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if ready <= 0 {
            return false;
        }
        let mut buf = [0u8; 8192];
        let mut got = false;
        loop {
            match self.master.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    got = true;
                    self.output.extend_from_slice(&buf[..n]);
                    self.screen.process(&buf[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
                Err(e) => panic!("pty read: {e}"),
            }
        }
        got
    }

    fn until(&mut self, label: &str, pred: impl Fn(&str, &[u8]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let contents = self.screen.screen().contents();
            if pred(&contents, &self.output) {
                return;
            }
            if Instant::now() >= deadline {
                let raw = String::from_utf8_lossy(&self.output);
                panic!("timed out waiting for {label}\nscreen:\n{contents}\nraw:\n{raw}");
            }
            self.read_once(100);
        }
    }

    fn wait_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.read_once(50);
            if let Some(status) = self.child.try_wait().unwrap() {
                while self.read_once(20) {}
                return status;
            }
            assert!(Instant::now() < deadline, "pty child did not exit");
        }
    }
}

impl Drop for PtyRun {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[test]
fn on_host_opens_edits_saves_and_uses_picker_and_git_over_real_sshd() {
    if !ssh_required("on_host_opens_edits_saves_and_uses_picker_and_git_over_real_sshd") {
        return;
    }
    let fx = OnHostFixture::new();
    fx.install_remote_strop();
    let repo = fx.root().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let main_file = repo.join("alpha.txt");
    let other_file = repo.join("beta.txt");
    std::fs::write(&main_file, "initial line\n").unwrap();
    std::fs::write(&other_file, "second file body\n").unwrap();
    let git = |args: &[&str]| {
        successful(
            Command::new("git")
                .args(["-c", "user.name=fx", "-c", "user.email=fx@invalid"])
                .args(args)
                .current_dir(&repo),
        )
    };
    git(&["init", "-q"]);
    git(&["add", "alpha.txt", "beta.txt"]);
    git(&["commit", "-qm", "initial remote commit"]);

    // Open the remote repo directory directly so remote cwd and Git root are the repo.
    let target = uri("fixture", &repo);
    let mut pty = fx.spawn_pty(&["--on-host", &target]);
    pty.until("folder listing", |s, _| {
        s.contains("alpha.txt") && s.contains("beta.txt")
    });
    // File picker runs on the host and finds both repo files.
    pty.send(b" f");
    pty.until("picker beta.txt", |s, _| {
        s.contains("FILES") && s.contains("beta.txt")
    });
    pty.send(b"\x1b");
    pty.until("back to normal", |s, _| !s.contains("FILES"));
    // Open alpha.txt, edit, and save on the remote host.
    pty.send(b":e alpha.txt\r");
    pty.until("alpha.txt opened", |s, _| s.contains("initial line"));
    pty.send(b"oadded_on_host\x1b:w\r");
    pty.until("written", |s, _| s.contains("written"));
    // Git status runs on the host and shows modified alpha.txt.
    pty.send(b" gg");
    pty.until("git status alpha.txt", |s, _| {
        s.contains("Unstaged") && s.contains("M alpha.txt")
    });
    pty.send(b":qa!\r");
    assert!(pty.wait_exit().success(), "expected clean exit");
    let saved = std::fs::read_to_string(&main_file).unwrap();
    assert!(saved.contains("added_on_host"), "remote save lost: {saved}");
}

#[test]
fn on_host_missing_strop_prompts_n_declines_and_y_installs_and_starts() {
    if !ssh_required("on_host_missing_strop_prompts_n_declines_and_y_installs_and_starts") {
        return;
    }
    let fx = OnHostFixture::new();
    let note = fx.root().join("note.txt");
    std::fs::write(&note, "hello remote install\n").unwrap();
    let target = uri("fixture", &note);
    let installed_bin = fx.remote_home.join(".local/bin/strop");

    // 1. Declining with `n` installs nothing and exits cleanly.
    let mut decline = fx.spawn_pty(&["--on-host", &target]);
    decline.until("install prompt", |_, raw| {
        let text = String::from_utf8_lossy(raw);
        text.contains("STROP_VERSION=v") && text.contains("Install strop ")
    });
    decline.send(b"n\n");
    assert!(
        decline.wait_exit().success(),
        "declining install must exit 0"
    );
    assert!(
        !installed_bin.exists(),
        "declining must not install remote strop"
    );

    // 2. Confirming with `y` runs the install command (backed by a hermetic curl stub) and starts.
    let real_bin = OnHostFixture::strop_bin();
    fx.write_remote_tool(
        "curl",
        &format!(
            "#!/bin/sh\ncat <<'EOS'\n#!/bin/sh\nset -e\nmkdir -p \"$STROP_INSTALL_DIR\"\nln -sf {} \"$STROP_INSTALL_DIR/strop\"\nEOS\n",
            quoted(&real_bin)
        ),
    );
    let mut accept = fx.spawn_pty(&["--on-host", &target]);
    accept.until("install prompt", |_, raw| {
        String::from_utf8_lossy(raw).contains("Install strop ")
    });
    accept.send(b"y\n");
    accept.until("remote editor started after install", |s, _| {
        s.contains("hello remote install") && s.contains("NORMAL")
    });
    accept.send(b":q!\r");
    assert!(accept.wait_exit().success());
    assert!(
        installed_bin.exists(),
        "install must place ~/.local/bin/strop"
    );
}

#[test]
fn on_host_refuses_non_x86_64_linux_before_offering_install() {
    if !ssh_required("on_host_refuses_non_x86_64_linux_before_offering_install") {
        return;
    }
    let fx = OnHostFixture::new();
    fx.write_remote_tool("uname", "#!/bin/sh\necho 'Linux aarch64'\n");
    let note = fx.root().join("arm.txt");
    std::fs::write(&note, "arm host\n").unwrap();

    let output = fx
        .command(&["--on-host", &uri("fixture", &note)])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Linux aarch64") && stderr.contains("x86_64 Linux only"),
        "expected platform refusal, got: {stderr:?}"
    );
    assert!(
        !stderr.contains("Install strop"),
        "must not offer install on unsupported platform: {stderr:?}"
    );
}

#[test]
fn on_host_older_peer_and_ssh_failures_report_cleanly_without_raw_mode() {
    if !ssh_required("on_host_older_peer_and_ssh_failures_report_cleanly_without_raw_mode") {
        return;
    }
    let fx = OnHostFixture::new();
    let note = fx.root().join("err.txt");
    std::fs::write(&note, "check errors\n").unwrap();

    // 1. Auth failure (`denied`) shows ssh's message without entering alt screen.
    let denied = fx
        .command(&["--on-host", &uri("denied", &note)])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!denied.status.success());
    let denied_err = String::from_utf8_lossy(&denied.stderr);
    assert!(
        denied_err.contains("Permission denied") || denied_err.contains("publickey"),
        "expected ssh auth error, got: {denied_err:?}"
    );
    assert!(
        !String::from_utf8_lossy(&denied.stdout).contains("\x1b[?1049h"),
        "must not enter alt screen on auth failure"
    );

    // 2. Unknown host key (`untrusted`) shows ssh's message without entering alt screen.
    let untrusted = fx
        .command(&["--on-host", &uri("untrusted", &note)])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!untrusted.status.success());
    let untrusted_err = String::from_utf8_lossy(&untrusted.stderr);
    assert!(
        untrusted_err.contains("Host key") || untrusted_err.contains("REMOTE HOST IDENTIFICATION"),
        "expected host key error, got: {untrusted_err:?}"
    );

    // 3. Older fake peer sending Protocol 1 binary Hello triggers handshake mismatch detail.
    let mut old_hello = Vec::new();
    strop_bridge::codec::send(
        &mut old_hello,
        &strop_bridge::Server::Hello(strop_bridge::Hello {
            protocol: 1,
            lowest: 1,
            cap_bits: 0,
            color_depth: strop_bridge::ColorDepth::TrueColor,
            strop_version: "0.70.0".into(),
        }),
    )
    .unwrap();
    let payload_path = fx.root().join("old_hello.bin");
    std::fs::write(&payload_path, &old_hello).unwrap();
    fx.write_remote_tool(
        "strop",
        &format!("#!/bin/sh\ncat {}\n", quoted(&payload_path)),
    );
    let mismatch = fx
        .command(&["--on-host", &uri("fixture", &note)])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!mismatch.status.success());
    let mismatch_err = String::from_utf8_lossy(&mismatch.stderr);
    assert!(
        mismatch_err.contains("protocol mismatch")
            && mismatch_err.contains("0.70.0")
            && mismatch_err.contains("strop update"),
        "expected version mismatch detail, got: {mismatch_err:?}"
    );
    assert!(
        !String::from_utf8_lossy(&mismatch.stdout).contains("\x1b[?1049h"),
        "must not enter alt screen on version mismatch"
    );
}
