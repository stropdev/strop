//! Hermetic integration tests for `strop ctl` UNIX control socket CLI (`#1179`):
//! - `0700` ctl directory and `0600` socket permissions + stale socket cleanup
//! - `strop ctl open [--split|--vsplit|--tab] <file[:line[:col]]>` + dirty-buffer refusal
//! - `strop ctl collect [--title NAME]` piped from compiler/grep output
//! - `strop ctl reload` disk refresh on clean buffers
//! - workspace-root auto-discovery and `$STROP_SOCKET` propagation into `:!cmd`
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use strop_bridge::{
    codec, frames::Mirror, input::*, Capability, Client, Frame, Hello, Server, PROTOCOL,
};

fn strop_bin() -> PathBuf {
    std::env::var_os("STROP_BIN").map_or_else(|| env!("CARGO_BIN_EXE_strop").into(), PathBuf::from)
}

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("run")).unwrap();
        Self { dir }
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn ctl_dir(&self) -> PathBuf {
        self.path().join("run/strop/ctl")
    }
    fn strop(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(strop_bin());
        cmd.current_dir(cwd)
            .env_clear()
            .env("HOME", self.path())
            .env("XDG_RUNTIME_DIR", self.path().join("run"))
            .env("PATH", "/usr/bin:/bin")
            .args(args);
        cmd
    }
    fn ctl(&self, cwd: &Path, args: &[&str]) -> Output {
        let mut all = vec!["ctl"];
        all.extend_from_slice(args);
        self.strop(cwd, &all).output().unwrap()
    }
}

struct Serve {
    child: Child,
}

impl Serve {
    fn start(env: &Env, cwd: &Path, name: &str, extra: &[&str]) -> Self {
        let mut child = env
            .strop(cwd, &["session", "serve", name])
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stderr.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert!(line.contains("listening"), "serve said {line:?}");
        // Wait briefly for the ctl socket to be bound.
        let ctl_sock = env.ctl_dir().join(format!("{name}.sock"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ctl_sock.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            ctl_sock.exists(),
            "ctl socket not bound at {}",
            ctl_sock.display()
        );
        Self { child }
    }
}

impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Window {
    child: Child,
    messages: mpsc::Receiver<io::Result<Server>>,
    mirror: Mirror,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Window {
    fn attach(env: &Env, cwd: &Path, name: &str) -> Self {
        let mut child = env
            .strop(cwd, &["session", "attach", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stream = BufReader::new(child.stdout.take().unwrap());
        let (tx, messages) = mpsc::channel();
        thread::spawn(move || loop {
            match codec::receive(&mut stream) {
                Ok(Some(msg)) => {
                    if tx.send(Ok(msg)).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        });
        let mut window = Self {
            child,
            messages,
            mirror: Mirror::new(),
        };
        assert!(matches!(
            window.recv(),
            Server::Hello(Hello {
                protocol: PROTOCOL,
                ..
            })
        ));
        window.send(Client::Hello(Hello::local(&[
            Capability::Detach,
            Capability::Title,
        ])));
        window.send(Client::Resize {
            cols: 100,
            rows: 30,
        });
        window
    }
    fn send(&mut self, msg: Client) {
        codec::send(self.child.stdin.as_mut().unwrap(), &msg).unwrap();
    }
    fn recv(&self) -> Server {
        self.messages
            .recv_timeout(Duration::from_secs(20))
            .expect("a message from the session")
            .unwrap()
    }
    fn key(&mut self, code: KeyCode) {
        self.send(Client::Input(Input::Key(KeyEvent {
            code,
            kind: KeyKind::Press,
            modifiers: Default::default(),
            state: Default::default(),
        })));
    }
    fn chars(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }
    fn apply(&mut self, frame: Frame) {
        let seq = self.mirror.apply(frame).expect("valid bridge frame");
        let _ = codec::send(
            self.child.stdin.as_mut().unwrap(),
            &Client::FrameAck { seq },
        );
    }
    fn until(&mut self, what: &str, pred: impl Fn(&Mirror) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if pred(&self.mirror) {
                return;
            }
            assert!(Instant::now() < deadline, "never saw {what}");
            match self.recv() {
                Server::Frame(frame) => self.apply(frame),
                other => panic!("expected frame while waiting for {what}, got {other:?}"),
            }
        }
    }
    fn shows(&mut self, needle: &str) {
        self.until(needle, |m| contains(m, needle));
    }
}

fn contains(mirror: &Mirror, needle: &str) -> bool {
    (0..mirror.rows().len()).any(|row| mirror.row_text(row).contains(needle))
}

#[test]
fn ctl_permissions_are_0700_0600_and_stale_sockets_are_cleaned() {
    let env = Env::new();
    let _serve = Serve::start(&env, env.path(), "perm", &[]);
    let dir_mode = fs::metadata(env.ctl_dir()).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700, "ctl dir must be 0700");
    let sock_path = env.ctl_dir().join("perm.sock");
    let sock_mode = fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(sock_mode, 0o600, "ctl socket must be 0600");

    // Plant a dead stale socket beside the live one.
    let stale = env.ctl_dir().join("stale.sock");
    let listener = UnixListener::bind(&stale).unwrap();
    drop(listener);
    assert!(stale.exists());

    let out = env.ctl(env.path(), &["status"]);
    assert!(
        out.status.success(),
        "status failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("session: perm"), "{stdout}");
    assert!(stdout.contains("buffers: 1 (0 modified)"), "{stdout}");
    assert!(!stale.exists(), "stale socket must be removed on discovery");
}

#[test]
fn ctl_open_handles_line_col_splits_tabs_and_refuses_dirty_buffer() {
    let env = Env::new();
    fs::write(
        env.path().join("alpha.txt"),
        "line one\nline two\nabcdefghij\n",
    )
    .unwrap();
    fs::write(env.path().join("beta.txt"), "beta one\nbeta two\n").unwrap();
    fs::write(env.path().join("gamma.txt"), "gamma body\n").unwrap();
    let _serve = Serve::start(&env, env.path(), "open", &[]);
    let mut win = Window::attach(&env, env.path(), "open");
    win.shows("NORMAL");

    // Open with line:col lands cursor on 3:5.
    let open_alpha = env.ctl(env.path(), &["open", "alpha.txt:3:5"]);
    assert!(
        open_alpha.status.success(),
        "{}",
        String::from_utf8_lossy(&open_alpha.stderr)
    );
    win.until("alpha at 3:5", |m| {
        contains(m, "abcdefghij") && contains(m, "3:5")
    });

    // Make buffer dirty: plain `ctl open` must refuse without clobbering.
    win.chars("iDIRTY");
    win.key(KeyCode::Escape);
    win.shows("DIRTY");
    let refused = env.ctl(env.path(), &["open", "beta.txt"]);
    assert!(
        !refused.status.success(),
        "dirty buffer must refuse ctl open"
    );
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("unsaved changes"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );

    // `--vsplit` opens beta beside dirty alpha without losing edits.
    let vsplit = env.ctl(env.path(), &["open", "--vsplit", "beta.txt:2:3"]);
    assert!(
        vsplit.status.success(),
        "{}",
        String::from_utf8_lossy(&vsplit.stderr)
    );
    win.until("vsplit shows both alpha and beta", |m| {
        contains(m, "DIRTY") && contains(m, "beta two")
    });

    // `--tab` opens gamma in a new tab page.
    let tab = env.ctl(env.path(), &["open", "--tab", "gamma.txt"]);
    assert!(
        tab.status.success(),
        "{}",
        String::from_utf8_lossy(&tab.stderr)
    );
    win.shows("gamma body");
}

#[test]
fn ctl_collect_pipes_cargo_output_into_collection_buffer() {
    let env = Env::new();
    let src = env.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("lib.rs"),
        "fn alpha() {}\nfn broken() -> i32 { \"nope\" }\n",
    )
    .unwrap();
    fs::write(src.join("main.rs"), "fn main() { let unused = 1; }\n").unwrap();
    let _serve = Serve::start(&env, env.path(), "collect", &[]);
    let mut win = Window::attach(&env, env.path(), "collect");
    win.shows("NORMAL");

    let cargo_output = "\
error[E0308]: mismatched types
  --> src/lib.rs:2:22
   |
2  | fn broken() -> i32 { \"nope\" }
   |                      ^^^^^^ expected `i32`, found `&str`
src/main.rs:1:17: warning: unused variable
";
    let mut child = env
        .strop(env.path(), &["ctl", "collect", "--title", "cargo check"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(cargo_output.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "ctl collect failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("collected 2 hits"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    win.until("collection buffer shows both hits", |m| {
        contains(m, "cargo check") && contains(m, "fn broken()") && contains(m, "let unused = 1")
    });
}

#[test]
fn ctl_reload_refreshes_clean_buffer_from_disk() {
    let env = Env::new();
    let file = env.path().join("disk.txt");
    fs::write(&file, "before_reload\n").unwrap();
    let _serve = Serve::start(&env, env.path(), "reload", &["disk.txt"]);
    let mut win = Window::attach(&env, env.path(), "reload");
    win.shows("before_reload");

    fs::write(&file, "after_external_write\n").unwrap();
    let out = env.ctl(env.path(), &["reload"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    win.shows("after_external_write");
}

#[test]
fn ctl_auto_discovers_deepest_workspace_and_exports_strop_socket_to_shell() {
    let env = Env::new();
    let root_ws = env.path().join("ws");
    let sub_ws = root_ws.join("sub");
    let nested = sub_ws.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let _root_serve = Serve::start(&env, &root_ws, "rootws", &[]);
    let _sub_serve = Serve::start(&env, &sub_ws, "subws", &[]);

    // Auto-discovery from ws/sub/nested picks subws over rootws.
    let status = env.ctl(&nested, &["status"]);
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(stdout.contains("session: subws"), "{stdout}");

    // Inside `:!cmd`, STROP_SOCKET is exported and points to this session's ctl socket.
    let mut win = Window::attach(&env, &sub_ws, "subws");
    win.shows("NORMAL");
    win.chars(":!printf '%s' \"$STROP_SOCKET\"");
    win.key(KeyCode::Enter);
    win.shows("subws.sock");
}
