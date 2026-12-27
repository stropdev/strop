//! Exercise the public pipes, including their ordering and EOF, not an editor mock.
use std::{
    fs,
    io::{self, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime},
};
use strop_bridge::{codec, input::*, ByeKind, Client, Frame, Hello, Run, Server, LOWEST, PROTOCOL};

/// The binary under test: `STROP_BIN` names a packaged one (`release-local.sh
/// package`, #520); otherwise the cargo-built debug binary.
fn strop_bin() -> std::path::PathBuf {
    std::env::var_os("STROP_BIN").map_or_else(
        || env!("CARGO_BIN_EXE_strop").into(),
        std::path::PathBuf::from,
    )
}

fn strop(dir: &Path) -> Command {
    let mut cmd = Command::new(strop_bin());
    cmd.current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "");
    cmd
}
struct Peer {
    child: Child,
    messages: mpsc::Receiver<io::Result<Server>>,
    rows: Vec<Vec<Run>>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// With STROP_BRIDGE_LOG_DIR set (models/validate_trace.py), every peer's server
/// writes its wire log there, named for the test.
fn bridge_log_arg() -> Option<String> {
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::var_os("STROP_BRIDGE_LOG_DIR")?;
    let test = thread::current()
        .name()
        .unwrap_or("test")
        .replace("::", "-");
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = Path::new(&dir).join(format!("{test}-{n}.jsonl"));
    Some(format!("--bridge-log={}", path.display()))
}
impl Peer {
    fn new(dir: &Path, args: &[&str]) -> Self {
        let mut child = strop(dir)
            .arg("--ui-stdio")
            .args(bridge_log_arg())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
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
        let peer = Self {
            child,
            messages,
            rows: Vec::new(),
        };
        assert!(matches!(
            peer.recv(),
            Server::Hello(Hello {
                protocol: PROTOCOL,
                ..
            })
        ));
        peer
    }
    fn send(&mut self, msg: Client) {
        codec::send(self.child.stdin.as_mut().unwrap(), &msg).unwrap()
    }
    fn recv(&self) -> Server {
        self.messages
            .recv_timeout(Duration::from_secs(10))
            .expect("bridge response")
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
        let (cols, rows) = frame.size;
        self.rows.resize(rows.into(), Vec::new());
        for (i, runs) in frame.rows {
            assert_eq!(
                runs.iter().map(|run| usize::from(run.0)).sum::<usize>(),
                usize::from(cols)
            );
            self.rows[usize::from(i)] = runs;
        }
        self.send(Client::FrameAck { seq: frame.seq });
    }
    fn until(&mut self, condition: impl Fn(&[Vec<Run>]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(
                Instant::now() < deadline,
                "bridge never painted the expected state"
            );
            match self.recv() {
                Server::Frame(frame) => {
                    self.apply(frame);
                    if condition(&self.rows) {
                        return;
                    }
                }
                other => panic!("expected frame, got {other:?}"),
            }
        }
    }
    /// End the session with `:qa!`: `Close` is refused while a buffer is modified (#1014).
    fn close(&mut self) {
        self.key(KeyCode::Escape);
        self.chars(":qa!");
        self.key(KeyCode::Enter);
        while !matches!(self.recv(), Server::Bye(_)) {}
        assert!(self.child.wait().unwrap().success());
    }
}
fn contains(rows: &[Vec<Run>], needle: &str) -> bool {
    rows.iter().any(|row| {
        row.iter()
            .map(|run| run.1.repeat(run.0.into()))
            .collect::<String>()
            .contains(needle)
    })
}
/// The window's drag over whole wide glyphs selects the same cells as the TUI golden
/// (`render::golden_mouse_tests`); the engine owns the selection, the window sends cells.
#[test]
fn mouse_drag_selects_the_same_whole_wide_glyphs_as_the_tui() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide");
    fs::write(&path, "let 名前 = \"山田太郎\";\nlet age = 42;\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["wide"]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.send(Client::Resize { cols: 48, rows: 8 });
    peer.until(|rows| rows.len() == 8 && contains(rows, "let 名"));
    let (row, runs) = peer
        .rows
        .iter()
        .enumerate()
        .find(|(_, runs)| runs.iter().any(|r| r.1 == "名"))
        .unwrap();
    let start: u16 = runs.iter().take_while(|r| r.1 != "名").map(|r| r.0).sum();
    // The trailing cells of 前 and 田.
    let left = MouseButton::Left;
    for (kind, offset) in [
        (MouseKind::Press(left), 3),
        (MouseKind::Drag(left), 10),
        (MouseKind::Release(left), 10),
    ] {
        peer.send(Client::Input(Input::Mouse(MouseEvent {
            kind,
            column: start + offset,
            row: row as u16,
            modifiers: Modifiers::default(),
            clicks: 1,
        })));
    }
    peer.chars("d:w");
    peer.key(KeyCode::Enter);
    peer.until(|rows| contains(rows, "written"));
    peer.close();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "let 名太郎\";\nlet age = 42;\n"
    );
}
#[test]
fn incompatible_hello_precedes_the_file_read_and_all_editor_actions() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("resource");
    fs::write(&path, "not opened").unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH))
        .unwrap();
    let mut peer = Peer::new(temp.path(), &["resource", "--log=log", "--log-content"]);
    // A peer that speaks only a later protocol: the ranges do not meet.
    let mut later = Hello::local(&[]);
    (later.protocol, later.lowest) = (PROTOCOL + 2, PROTOCOL + 1);
    peer.send(Client::Hello(later.clone()));
    let Server::Bye(bye) = peer.recv() else {
        panic!("expected a Bye(Mismatch)")
    };
    assert_eq!(bye.kind, ByeKind::Mismatch);
    // Both ranges and the way to update.
    assert!(
        bye.detail.contains(&format!("{LOWEST}-{PROTOCOL}")),
        "{}",
        bye.detail
    );
    assert!(bye
        .detail
        .contains(&format!("{}-{}", later.lowest, later.protocol)));
    assert!(bye.detail.contains("strop update"));
    assert!(!peer.child.wait().unwrap().success());
    assert_eq!(
        path.metadata().unwrap().accessed().unwrap(),
        SystemTime::UNIX_EPOCH
    );
    let log = fs::read_to_string(temp.path().join("log")).unwrap();
    assert!(log
        .lines()
        .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap())
        .all(|ev| ev["event"] != "replay" && ev["event"] != "service"));
}
/// BRIDGE-3, the older peer: a protocol 1 `Hello` is refused with a `Mismatch` that names both
/// ranges and which side is older.
#[test]
fn a_protocol_1_client_is_refused_with_the_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = Peer::new(dir.path(), &[]);
    let mut old = Hello::local(&[]);
    (old.protocol, old.lowest, old.strop_version) = (1, 1, String::new());
    peer.send(Client::Hello(old));
    let Server::Bye(bye) = peer.recv() else {
        panic!("expected a Bye(Mismatch)")
    };
    assert_eq!(bye.kind, ByeKind::Mismatch);
    assert!(bye.detail.contains("1-1") && bye.detail.contains("the peer is the older one"));
    assert!(!peer.child.wait().unwrap().success());
}

/// BRIDGE-10: a `Bye` from the client mid-session is its last message; the session ends with
/// one `Bye(Quit)`, as for the end of its output.
#[test]
fn a_client_bye_mid_session_ends_it_with_one_quit() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = Peer::new(dir.path(), &[]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.send(Client::Bye(strop_bridge::Bye::new(
        ByeKind::Failed,
        "frame check",
    )));
    loop {
        match peer.recv() {
            Server::Bye(bye) => {
                assert_eq!(bye.kind, ByeKind::Quit);
                break;
            }
            Server::Frame(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(peer.child.wait().unwrap().success());
}

/// #533, a scenario for each fact: the title, the theme and mouse capture arrive with the first
/// frame when their capabilities were agreed, and mouse capture again when `:set mouse=` changes
/// it. A peer that agreed none gets none (BRIDGE-4).
#[test]
fn facts_arrive_with_the_frame_for_each_agreed_capability() {
    use strop_bridge::Capability::{MouseCapture, Theme, Title};
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("note.txt"), "text\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["note.txt"]);
    peer.send(Client::Hello(Hello::local(&[Title, Theme, MouseCapture])));
    let first = match peer.recv() {
        Server::Frame(frame) => {
            let facts = frame.facts.clone();
            peer.apply(frame);
            facts.expect("the first frame carries the facts")
        }
        other => panic!("expected a frame, got {other:?}"),
    };
    let title = first.title.expect("title agreed");
    assert_eq!((title.name.as_str(), title.dirty), ("note.txt", false));
    let theme = first.theme.expect("theme agreed");
    let palette = strop_core::theme::ThemeId::default().palette();
    for (field, sent, rgb) in [
        ("base", theme.base, palette.bg.base),
        ("text", theme.text, palette.fg.text),
        ("accent", theme.accent, palette.accent),
    ] {
        assert_eq!(sent.to_be_bytes(), [0, rgb.r, rgb.g, rgb.b], "{field}");
    }
    assert_eq!(theme.cursor, theme.text, "block cursor uses text ink");
    assert_eq!(first.mouse_capture, Some(true));
    peer.chars(":set mouse=");
    peer.key(KeyCode::Enter);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            Instant::now() < deadline,
            "no frame carried the new mouse capture"
        );
        let Server::Frame(frame) = peer.recv() else {
            panic!("expected a frame")
        };
        let facts = frame.facts.clone();
        peer.apply(frame);
        if let Some(facts) = facts {
            // The facts that changed come with the ones that did not.
            assert_eq!(facts.mouse_capture, Some(false));
            assert_eq!(facts.theme, Some(theme));
            assert_eq!(facts.title.map(|t| t.name).as_deref(), Some("note.txt"));
            break;
        }
    }
    peer.close();
}

#[test]
fn a_peer_that_agreed_no_capability_gets_no_facts() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("note.txt"), "text\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["note.txt"]);
    peer.send(Client::Hello(Hello::local(&[])));
    for key in [None, Some('i'), Some('x')] {
        if let Some(key) = key {
            peer.chars(&key.to_string());
        }
        let Server::Frame(frame) = peer.recv() else {
            panic!("expected a frame")
        };
        assert_eq!(frame.facts, None);
        peer.apply(frame);
    }
    peer.close();
}

#[test]
fn shorter_rows_erase_the_old_tail_even_after_a_resize() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("note.txt"), "prefix discarded\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["note.txt"]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.send(Client::Resize { cols: 91, rows: 27 });
    peer.until(|rows| rows.len() == 27 && contains(rows, "prefix discarded"));
    peer.chars("wD");
    peer.until(|rows| contains(rows, "prefix") && !contains(rows, "discarded"));
    peer.chars(":q!");
    peer.key(KeyCode::Enter);
    while !matches!(peer.recv(), Server::Bye(_)) {}
    assert!(peer.child.wait().unwrap().success());
}

#[test]
fn oversized_yank_refuses_only_the_copy_and_preserves_the_whole_register() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("yank");
    // Backslashes double in JSON: check the encoded limit, not String::len().
    let chunk = format!("{}\n", "\\".repeat(255));
    let text = chunk.repeat(codec::MAX_PAYLOAD / (2 * chunk.len()) + 1);
    fs::write(&path, &text).unwrap();
    let mut peer = Peer::new(dir.path(), &["yank"]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.chars("\"+yG");
    peer.until(|rows| contains(rows, "register kept"));
    // Put the unnamed register after the final line and save, on the same connection.
    peer.chars("Gp:w");
    peer.key(KeyCode::Enter);
    peer.until(|rows| contains(rows, "written"));
    peer.close();
    let saved = fs::read(&path).unwrap();
    assert_eq!(saved.len(), text.len() * 2);
    assert!(saved == text.repeat(2).as_bytes());
}
/// The cells themselves are scenario 1 of the conformance suite (tests/conformance,
/// `edit-insert`); this keeps what a scenario cannot: a clipboard reply that pastes,
/// and a recorded bridge session that replays.
#[test]
fn clipboard_reply_pastes_and_the_recorded_session_replays() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("file"), "original\n").unwrap();
    let mut peer = Peer::new(root, &["file", "--log=bridge", "--log-content"]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.send(Client::Resize { cols: 61, rows: 12 });
    peer.chars("iZ");
    peer.until(|rows| contains(rows, "Zoriginal"));
    peer.key(KeyCode::Escape);
    peer.chars("\"+yy");
    loop {
        match peer.recv() {
            Server::SetClipboard { text } => {
                assert_eq!(text, "Zoriginal\n");
                break;
            }
            Server::Frame(frame) => peer.apply(frame),
            other => panic!("expected clipboard write, got {other:?}"),
        }
    }
    peer.chars("\"+p");
    loop {
        match peer.recv() {
            Server::ClipboardRead { id } => {
                peer.send(Client::ClipboardReply {
                    id,
                    result: Ok("from-client".into()),
                });
                break;
            }
            Server::Frame(frame) => peer.apply(frame),
            other => panic!("expected clipboard request, got {other:?}"),
        }
    }
    peer.until(|rows| contains(rows, "Zfrom-clientoriginal"));
    peer.close();
    assert!(strop(root)
        .args(["replay", "bridge"])
        .stdout(Stdio::null())
        .status()
        .unwrap()
        .success());
}

/// The session the model is validated against (models/validate_trace.py): paints
/// and a resize arrive while the first frame is unacknowledged. A server that
/// sends a second frame before the acknowledgement (`mutant-early-flight`) or
/// repeats a frame number (`mutant-frame-seq-stuck`) writes a log the model rejects.
#[test]
fn bridge_log_session_with_unacknowledged_paints_and_a_resize() {
    let mutant = cfg!(feature = "mutant-early-flight") || cfg!(feature = "mutant-frame-seq-stuck");
    let temp = tempfile::tempdir().unwrap();
    fs::write(temp.path().join("file"), "one\ntwo\n").unwrap();
    let mut peer = Peer::new(temp.path(), &["file"]);
    peer.send(Client::Hello(Hello::local(&[])));
    let Server::Frame(first) = peer.recv() else {
        panic!("expected the first frame")
    };
    assert_eq!(first.seq, 1);
    // Paints while the first frame is in flight: at most one frame, so none yet.
    peer.chars("iab");
    peer.send(Client::Resize {
        cols: 100,
        rows: 30,
    });
    peer.key(KeyCode::Escape);
    if !mutant {
        assert!(
            peer.messages
                .recv_timeout(Duration::from_millis(600))
                .is_err(),
            "a frame arrived before the first was acknowledged"
        );
    } else {
        thread::sleep(Duration::from_millis(600));
    }
    peer.apply(first);
    let mut full_after_resize = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !full_after_resize && Instant::now() < deadline {
        match peer.messages.recv_timeout(Duration::from_secs(1)) {
            Ok(Ok(Server::Frame(frame))) => {
                full_after_resize = frame.size == (100, 30) && frame.rows.len() == 30;
                peer.apply(frame);
            }
            Ok(Ok(other)) => panic!("unexpected {other:?}"),
            _ => break,
        }
    }
    assert!(
        full_after_resize || mutant,
        "the frame after a resize carries every row"
    );
    peer.close();
}

/// #442: an event that changes nothing the client can see (a key release, a modifier-only key)
/// costs no frame and no acknowledgement; the next real key still produces one.
#[test]
fn events_that_change_nothing_visible_send_no_frame() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("note.txt"), "text\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["note.txt"]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.until(|_| true);
    peer.chars("iQZ");
    // Settled includes the completion popup, which the session shows a moment after typing.
    peer.until(|rows| contains(rows, "▌ QZtext") && contains(rows, "dismiss"));
    assert!(
        peer.messages
            .recv_timeout(Duration::from_millis(200))
            .is_err(),
        "a frame arrived with nothing left to show"
    );
    let release = Input::Key(KeyEvent {
        code: KeyCode::Char('Z'),
        kind: KeyKind::Release,
        modifiers: Default::default(),
        state: Default::default(),
    });
    let shift = |kind| {
        Input::Key(KeyEvent {
            code: KeyCode::Modifier(ModifierKey::LeftShift),
            kind,
            modifiers: Default::default(),
            state: Default::default(),
        })
    };
    for input in [release, shift(KeyKind::Press), shift(KeyKind::Release)] {
        peer.send(Client::Input(input));
    }
    assert!(
        peer.messages
            .recv_timeout(Duration::from_millis(200))
            .is_err(),
        "a release or a modifier-only key sent a frame"
    );
    peer.chars("W");
    peer.until(|rows| contains(rows, "QZWtext"));
    peer.close();
}

/// A peer that agreed `open`, on a directory with `note.txt` open and `dropped.txt` beside it.
fn open_peer(dir: &Path) -> Peer {
    fs::write(dir.join("note.txt"), "note body\n").unwrap();
    fs::write(dir.join("dropped.txt"), "dropped body\n").unwrap();
    let mut peer = Peer::new(dir, &["note.txt"]);
    peer.send(Client::Hello(Hello::local(&[
        strop_bridge::Capability::Open,
    ])));
    peer.until(|rows| contains(rows, "note body"));
    peer
}
fn open_path(dir: &Path, name: &str) -> Client {
    Client::Open {
        path: dir.join(name).to_str().unwrap().into(),
    }
}

/// #409: `Open` opens the file in this session, in the one window, as `:e` would.
#[test]
fn a_drop_opens_the_file_in_the_current_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = open_peer(dir.path());
    peer.send(open_path(dir.path(), "dropped.txt"));
    peer.until(|rows| contains(rows, "dropped body"));
    assert!(
        !contains(&peer.rows, "note body"),
        "no second window: the one window shows the dropped file"
    );
    peer.close();
}

/// #409: a modified buffer refuses the drop with `:e`'s rule and keeps its edit.
#[test]
fn a_drop_with_unsaved_edits_is_refused_and_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = open_peer(dir.path());
    peer.chars("iEDITED ");
    peer.until(|rows| contains(rows, "EDITED note body"));
    peer.send(open_path(dir.path(), "dropped.txt"));
    peer.until(|rows| contains(rows, "unsaved changes"));
    assert!(contains(&peer.rows, "EDITED note body"));
    assert!(!contains(&peer.rows, "dropped body"));
    peer.key(KeyCode::Escape);
    peer.chars(":qa!");
    peer.key(KeyCode::Enter);
    while !matches!(peer.recv(), Server::Bye(_)) {}
    assert!(peer.child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(dir.path().join("note.txt")).unwrap(),
        "note body\n",
        "nothing was written"
    );
}

/// #409: a path the server refuses leaves the session as it was, with a message.
#[test]
fn a_refused_or_failed_drop_leaves_the_session_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = open_peer(dir.path());
    for (path, message) in [
        ("dropped.txt", "not an absolute path"),
        ("", "not a usable path"),
        ("ssh://host/dropped.txt", "not an absolute path"),
        ("file:///dropped.txt", "not an absolute path"),
    ] {
        peer.send(Client::Open { path: path.into() });
        peer.until(|rows| contains(rows, message));
        assert!(
            contains(&peer.rows, "note body"),
            "{path:?} changed the buffer"
        );
    }
    // Under a regular file there is nothing to open: `:e`'s own refusal, the buffer stays.
    let under = dir.path().join("note.txt/inside");
    peer.send(Client::Open {
        path: under.to_str().unwrap().into(),
    });
    peer.chars("ix");
    peer.until(|rows| contains(rows, "xnote body"));
    peer.close();
}

/// BRIDGE-4: a peer that did not agree `open` has no `Open`; one that sends it anyway ends its
/// connection, and nothing is opened.
#[test]
fn an_open_without_the_capability_ends_the_connection() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("note.txt"), "note body\n").unwrap();
    fs::write(dir.path().join("dropped.txt"), "dropped body\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["note.txt"]);
    peer.send(Client::Hello(Hello::local(&[])));
    peer.send(open_path(dir.path(), "dropped.txt"));
    loop {
        match peer.recv() {
            Server::Bye(bye) => {
                assert_eq!(bye.kind, ByeKind::Failed);
                break;
            }
            Server::Frame(frame) => {
                peer.apply(frame);
                assert!(!contains(&peer.rows, "dropped body"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// #409: a drop while the embedded terminal owns input opens the file and types nothing into
/// the terminal's child: all it receives, kept in a file, is the key typed before it.
#[cfg(feature = "terminal")]
#[test]
fn a_drop_while_a_terminal_owns_input_never_reaches_the_terminal() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("dropped.txt"), "dropped body\n").unwrap();
    let mut peer = Peer::new(dir.path(), &[]);
    peer.send(Client::Hello(Hello::local(&[
        strop_bridge::Capability::Open,
    ])));
    peer.chars(":terminal /bin/sh -c 'stty raw -echo; /bin/cat > typed.txt'");
    peer.key(KeyCode::Enter);
    peer.until(|rows| contains(rows, "terminal"));
    // The child is up once it has made the file.
    let typed = dir.path().join("typed.txt");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !typed.exists() {
        assert!(
            Instant::now() < deadline,
            "the terminal child never started"
        );
        thread::sleep(Duration::from_millis(20));
    }
    peer.send(open_path(dir.path(), "dropped.txt"));
    peer.until(|rows| contains(rows, "dropped body"));
    peer.chars(":qa!");
    peer.key(KeyCode::Enter);
    while !matches!(peer.recv(), Server::Bye(_)) {}
    assert!(peer.child.wait().unwrap().success());
    assert_eq!(
        fs::read(&typed).unwrap(),
        b"",
        "the terminal received input"
    );
}

/// #1014: `Close` is `:qa` as a request, as in the session server. With a modified buffer it is
/// refused with the editor's message on the grid, the buffer survives and the session goes on.
#[test]
fn close_with_an_unsaved_buffer_is_refused_and_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = open_peer(dir.path());
    peer.chars("iEDITED ");
    peer.until(|rows| contains(rows, "EDITED note body"));
    peer.send(Client::Close);
    peer.until(|rows| contains(rows, "note.txt has unsaved changes."));
    assert!(contains(&peer.rows, ":wqa"));
    assert!(contains(&peer.rows, "EDITED note body"));
    // still serving: a key reaches the editor, and the session is not over
    peer.key(KeyCode::Escape);
    peer.chars(":qa!");
    peer.key(KeyCode::Enter);
    while !matches!(peer.recv(), Server::Bye(_)) {}
    assert!(peer.child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(dir.path().join("note.txt")).unwrap(),
        "note body\n",
        "nothing was written"
    );
}

/// #1014: with nothing modified `Close` quits, with one `Bye(Quit)`.
#[test]
fn close_when_clean_quits() {
    let dir = tempfile::tempdir().unwrap();
    let mut peer = open_peer(dir.path());
    peer.send(Client::Close);
    loop {
        match peer.recv() {
            Server::Bye(bye) => {
                assert_eq!(bye.kind, ByeKind::Quit);
                break;
            }
            Server::Frame(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(peer.child.wait().unwrap().success());
}
