//! `strop session serve | attach | list | stop` (#405, docs/specs/bridge.md "Detach and
//! reattach"), through the real binary: hermetic `$HOME` and `$XDG_RUNTIME_DIR`, a bridge
//! client over `strop session attach`. A `serve` child announces on stderr when it listens, so
//! no test waits on a clock for a server to be up.
use std::{
    fs,
    io::{self, BufRead, BufReader},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use strop_bridge::{
    codec, frames::Mirror, input::*, ByeKind, Capability, Client, ColorDepth, Frame, Hello, Server,
    PROTOCOL,
};

fn strop_bin() -> PathBuf {
    std::env::var_os("STROP_BIN").map_or_else(
        || env!("CARGO_BIN_EXE_strop").into(),
        std::path::PathBuf::from,
    )
}

/// A hermetic home and runtime directory; `path` is where the editor runs.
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
    fn sockets(&self) -> PathBuf {
        self.path().join("run/strop/sessions")
    }
    fn strop(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(strop_bin());
        cmd.current_dir(self.path())
            .env_clear()
            .env("HOME", self.path())
            .env("XDG_RUNTIME_DIR", self.path().join("run"))
            .env("PATH", "/usr/bin:/bin")
            .args(args);
        cmd
    }
}

/// A `strop session serve` child. Dropping it kills it.
struct Serve {
    child: Child,
}
impl Serve {
    fn start(env: &Env, name: &str, args: &[&str]) -> Self {
        static LOG_SEQ: AtomicU64 = AtomicU64::new(0);
        let mut cmd = env.strop(&["session", "serve", name]);
        if let Some(dir) = std::env::var_os("STROP_SESSION_BRIDGE_LOG_DIR") {
            let n = LOG_SEQ.fetch_add(1, Ordering::Relaxed);
            let base = PathBuf::from(dir).join(format!("{name}-{}-{n}", std::process::id()));
            let mut flag = std::ffi::OsString::from("--bridge-log=");
            flag.push(base);
            cmd.arg(flag);
        }
        let mut child = cmd
            .args(args)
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
        Self { child }
    }
    fn wait(mut self) -> std::process::ExitStatus {
        self.child.wait().unwrap()
    }
}
impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A bridge client over `strop session attach`.
struct Window {
    child: Child,
    messages: mpsc::Receiver<io::Result<Server>>,
    mirror: Mirror,
    /// The first frame of this connection: its sequence number and how many rows it carried.
    opening: Option<(u64, usize)>,
}
impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Window {
    /// Attach, and complete the handshake with `capabilities` and a 80x24 grid.
    fn attach(env: &Env, name: &str, capabilities: &[Capability]) -> Self {
        let mut child = env
            .strop(&["session", "attach", name])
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
            opening: None,
        };
        assert!(matches!(
            window.recv(),
            Server::Hello(Hello {
                protocol: PROTOCOL,
                ..
            })
        ));
        window.send(Client::Hello(Hello::local(capabilities)));
        window.send(Client::Resize { cols: 80, rows: 24 });
        window
    }
    fn send(&mut self, msg: Client) {
        codec::send(self.child.stdin.as_mut().unwrap(), &msg).unwrap()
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
        })))
    }
    fn chars(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c))
        }
    }
    fn apply(&mut self, frame: Frame) {
        self.opening.get_or_insert((frame.seq, frame.rows.len()));
        let seq = self.mirror.apply(frame).expect("valid bridge frame");
        // the session may have closed already (it said Bye after this frame)
        let _ = codec::send(
            self.child.stdin.as_mut().unwrap(),
            &Client::FrameAck { seq },
        );
    }
    /// Read until the screen satisfies `condition`.
    fn until(&mut self, what: &str, condition: impl Fn(&Mirror) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < deadline, "never saw {what}");
            match self.recv() {
                Server::Frame(frame) => {
                    self.apply(frame);
                    if condition(&self.mirror) {
                        return;
                    }
                }
                other => panic!("expected a frame while waiting for {what}, got {other:?}"),
            }
        }
    }
    fn shows(&mut self, text: &str) {
        self.until(text, |mirror| contains(mirror, text));
    }
    fn wait_success(&mut self) {
        let status = self.child.wait().unwrap();
        let mut stderr = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut pipe, &mut stderr);
        }
        assert!(status.success(), "attach exited with {status}: {stderr}");
    }
    /// The next message that is not a frame, acknowledging frames on the way.
    fn next_bye(&mut self) -> strop_bridge::Bye {
        loop {
            match self.recv() {
                Server::Frame(frame) => self.apply(frame),
                Server::Bye(bye) => return bye,
                other => panic!("expected a Bye, got {other:?}"),
            }
        }
    }
}
fn contains(mirror: &Mirror, needle: &str) -> bool {
    (0..mirror.rows().len()).any(|row| mirror.row_text(row).contains(needle))
}

const DETACH: &[Capability] = &[Capability::Detach, Capability::Title];

/// serve, attach, type, detach, reattach: the buffer, the undo history and the registers are
/// as they were (DETACH-7), and the first frame of the new connection is full (DETACH-10).
#[test]
fn detach_then_reattach_keeps_buffer_undo_and_registers() {
    let env = Env::new();
    let serve = Serve::start(&env, "work", &[]);
    let mut first = Window::attach(&env, "work", DETACH);
    first.until("an empty buffer", |m| !m.rows().is_empty());
    first.chars("ihello");
    first.key(KeyCode::Escape);
    first.chars("\"ayy");
    first.shows("hello");
    first.send(Client::Detach);
    let bye = first.next_bye();
    assert_eq!(bye.kind, ByeKind::Detached);
    first.wait_success();

    let mut second = Window::attach(&env, "work", DETACH);
    second.shows("hello");
    let (seq, rows) = second.opening.unwrap();
    assert_eq!(seq, 1, "a new connection counts its frames from 1");
    assert_eq!(rows, 24, "the first frame of a connection is full");
    // the undo history survived: one `u` takes the whole insert back
    second.chars("u");
    second.until("the insert undone", |rows| !contains(rows, "hello"));
    // and so did register a
    second.chars("\"ap");
    second.shows("hello");
    drop(serve);
}

/// The end of the client's output detaches too, with nothing said (DETACH rule 4).
#[test]
fn a_vanished_window_detaches_and_the_session_goes_on() {
    let env = Env::new();
    let _serve = Serve::start(&env, "gone", &[]);
    let mut first = Window::attach(&env, "gone", &[]);
    first.chars("ikept");
    first.shows("kept");
    // the window is killed: its pipes close
    first.child.kill().unwrap();
    first.child.wait().unwrap();
    let mut second = Window::attach(&env, "gone", &[]);
    second.shows("kept");
}

/// A second attach takes over: the first gets `Bye(Detached, "attached elsewhere")` and
/// exits, a refused connection displaces no one, and what the first typed is still there.
#[test]
fn a_second_attach_takes_over_and_a_refused_one_does_not() {
    let env = Env::new();
    let _serve = Serve::start(&env, "shared", &[]);
    let mut first = Window::attach(&env, "shared", DETACH);
    first.chars("ione");
    first.shows("one");

    // an incompatible peer on the same socket is refused and displaces no one
    let mut raw = UnixStream::connect(env.sockets().join("shared.sock")).unwrap();
    assert!(matches!(
        codec::receive::<Server>(&mut raw).unwrap(),
        Some(Server::Hello(_))
    ));
    let old = Hello {
        protocol: 1,
        lowest: 1,
        cap_bits: 0,
        color_depth: ColorDepth::TrueColor,
        strop_version: "0".into(),
    };
    codec::send(&mut raw, &Client::Hello(old)).unwrap();
    match codec::receive::<Server>(&mut raw).unwrap() {
        Some(Server::Bye(bye)) => assert_eq!(bye.kind, ByeKind::Mismatch),
        other => panic!("expected Bye(Mismatch), got {other:?}"),
    }
    first.chars("two");
    first.shows("onetwo");

    let mut second = Window::attach(&env, "shared", DETACH);
    let bye = first.next_bye();
    assert_eq!(bye.kind, ByeKind::Detached);
    assert_eq!(bye.detail, "attached elsewhere");
    first.wait_success();
    second.shows("onetwo");
    second.chars("three");
    second.shows("onetwothree");
}

/// `Close` keeps its meaning: quit as `:qa` would. With a modified buffer it is refused and the
/// client stays attached; `:qa` with nothing unsaved ends the session and the server exits.
#[test]
fn close_is_refused_while_modified_and_qa_ends_the_session() {
    let env = Env::new();
    let serve = Serve::start(&env, "qa", &[]);
    let mut window = Window::attach(&env, "qa", DETACH);
    window.chars("idirty");
    window.shows("dirty");
    window.send(Client::Close);
    window.shows("unsaved");
    window.chars("!");
    window.shows("dirty!");
    window.key(KeyCode::Escape);
    window.chars(":qa!");
    window.key(KeyCode::Enter);
    assert_eq!(window.next_bye().kind, ByeKind::Quit);
    assert!(serve.wait().success());
    assert!(!env.sockets().join("qa.sock").exists());
}

#[test]
fn stop_does_not_need_the_client_to_read() {
    use std::io::Write;
    let env = Env::new();
    let serve = Serve::start(&env, "unread", &[]);
    let mut client = UnixStream::connect(env.sockets().join("unread.ctl")).unwrap();
    let (exit, status) = mpsc::channel();
    let waiter = thread::spawn(move || exit.send(serve.wait()));
    writeln!(client, "stop --force").unwrap();
    assert!(status
        .recv_timeout(Duration::from_millis(250))
        .unwrap()
        .success());
    waiter.join().unwrap().unwrap();
}

/// `session stop` is `:qa`: refused with an unsaved buffer, and `--force` quits anyway.
#[test]
fn stop_refuses_with_unsaved_buffers_and_force_works() {
    let env = Env::new();
    let serve = Serve::start(&env, "stopme", &[]);
    let mut window = Window::attach(&env, "stopme", DETACH);
    window.chars("iunsaved");
    window.shows("unsaved");
    let refused = env.strop(&["session", "stop", "stopme"]).output().unwrap();
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("unsaved") && said.contains("--force"),
        "{said}"
    );
    let list = env.strop(&["session", "list"]).output().unwrap();
    let listed = String::from_utf8_lossy(&list.stdout);
    assert!(
        listed.starts_with("stopme\t") && listed.contains("attached"),
        "{listed}"
    );

    let forced = env
        .strop(&["session", "stop", "--force", "stopme"])
        .status()
        .unwrap();
    assert!(forced.success());
    assert_eq!(window.next_bye().kind, ByeKind::Quit);
    assert!(serve.wait().success());
    let after = env.strop(&["session", "list"]).output().unwrap();
    assert!(after.stdout.is_empty());
}

/// A socket whose server was killed is removed and reported when next used, never reused.
#[test]
fn a_stale_socket_is_detected_removed_and_reported() {
    let env = Env::new();
    let mut serve = Serve::start(&env, "dead", &[]);
    let mut window = Window::attach(&env, "dead", &[]);
    window.chars("ix");
    window.shows("x");
    serve.child.kill().unwrap();
    serve.child.wait().unwrap();
    drop(window);
    assert!(
        env.sockets().join("dead.sock").exists(),
        "a killed server leaves its socket"
    );

    let list = env.strop(&["session", "list"]).output().unwrap();
    assert!(list.status.success());
    assert!(list.stdout.is_empty());
    assert!(String::from_utf8_lossy(&list.stderr).contains("stale"));
    assert!(!env.sockets().join("dead.sock").exists());

    // `serve` over a stale socket says so and replaces it
    let mut dead = Serve::start(&env, "again", &[]);
    dead.child.kill().unwrap();
    dead.child.wait().unwrap();
    let mut serve = env
        .strop(&["session", "serve", "again"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = String::new();
    let mut stderr = BufReader::new(serve.stderr.take().unwrap());
    stderr.read_line(&mut said).unwrap();
    assert!(said.contains("stale"), "{said}");
    said.clear();
    stderr.read_line(&mut said).unwrap();
    assert!(said.contains("listening"), "{said}");
    let _ = serve.kill();
    let _ = serve.wait();
}

/// One server per name: a second `serve` of a running session is refused.
#[test]
fn a_second_serve_of_one_name_is_refused() {
    let env = Env::new();
    let _serve = Serve::start(&env, "one", &[]);
    let second = env.strop(&["session", "serve", "one"]).output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));
}

/// The directory of sockets is private to the user.
#[test]
fn the_socket_directory_is_mode_0700() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let _serve = Serve::start(&env, "private", &[]);
    for path in [env.path().join("run/strop"), env.sockets()] {
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}", path.display());
    }
}

/// #409 over a session: an `Open` through `strop session attach` opens the file in the one
/// session, a refused one (a modified buffer) leaves it as it was, and the next window finds
/// the dropped file open.
#[test]
fn a_drop_over_attach_opens_in_the_session_and_a_modified_buffer_refuses_it() {
    let env = Env::new();
    fs::write(env.path().join("dropped.txt"), "dropped body\n").unwrap();
    let _serve = Serve::start(&env, "drops", &[]);
    let caps = [Capability::Open, Capability::Detach];
    let open = |name: &str| Client::Open {
        path: env.path().join(name).to_str().unwrap().into(),
    };
    let mut window = Window::attach(&env, "drops", &caps);
    window.chars("iunsaved ");
    window.shows("unsaved");
    window.send(open("dropped.txt"));
    window.shows("unsaved changes");
    window.key(KeyCode::Escape);
    window.chars("u");
    window.until("the edit undone", |rows| !contains(rows, "unsaved "));
    window.send(open("dropped.txt"));
    window.shows("dropped body");
    window.send(Client::Detach);
    assert_eq!(window.next_bye().kind, ByeKind::Detached);
    let mut next = Window::attach(&env, "drops", &caps);
    next.shows("dropped body");
}

/// DETACH-4: a client that did not agree on `detach` cannot detach cleanly; the server fails
/// that connection with `Bye(Failed)` and keeps the session running for the next client.
#[test]
fn detach_without_capability_is_refused_and_session_continues() {
    let env = Env::new();
    let _serve = Serve::start(&env, "nodetach", &[]);
    let mut first = Window::attach(&env, "nodetach", &[]);
    first.chars("ikept");
    first.shows("kept");
    first.send(Client::Detach);
    let bye = first.next_bye();
    assert_eq!(bye.kind, ByeKind::Failed);
    let mut second = Window::attach(&env, "nodetach", DETACH);
    second.shows("kept");
}

/// DETACH-6: after a take-over displaces a client, any input still arriving on the old
/// connection is rejected or dropped and never reaches the editor.
#[test]
fn displaced_client_input_is_never_applied() {
    let env = Env::new();
    let _serve = Serve::start(&env, "stale", &[]);
    let mut first = Window::attach(&env, "stale", DETACH);
    first.chars("ione");
    first.shows("one");
    let mut second = Window::attach(&env, "stale", DETACH);
    let bye = first.next_bye();
    assert_eq!(bye.kind, ByeKind::Detached);
    // Try sending input on the displaced client's socket after Bye(Detached).
    let _ = codec::send(
        first.child.stdin.as_mut().unwrap(),
        &Client::Input(Input::Key(KeyEvent {
            code: KeyCode::Char('Z'),
            kind: KeyKind::Press,
            modifiers: Default::default(),
            state: Default::default(),
        })),
    );
    second.shows("one");
    second.chars("two");
    second.shows("two");
    assert!(
        !contains(&second.mirror, "Z"),
        "displaced client's input must never reach the editor"
    );
    assert!(contains(&second.mirror, "onetwo"));
}
