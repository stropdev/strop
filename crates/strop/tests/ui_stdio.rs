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
use strop_bridge::{codec, input::*, Client, Frame, Run, Server, PROTOCOL};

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
            Server::Hello {
                protocol: PROTOCOL,
                ..
            }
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
    fn close(&mut self) {
        self.send(Client::Close);
        while !matches!(self.recv(), Server::Bye { .. }) {}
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
    peer.send(Client::Hello {
        protocol: PROTOCOL + 1,
    });
    assert_eq!(
        peer.recv(),
        Server::Bye {
            reason: strop_bridge::mismatch(PROTOCOL + 1).unwrap()
        }
    );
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
#[test]
fn oversized_yank_refuses_only_the_copy_and_preserves_the_whole_register() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("yank");
    // Backslashes double in JSON: check the encoded limit, not String::len().
    let chunk = format!("{}\n", "\\".repeat(255));
    let text = chunk.repeat(codec::MAX_PAYLOAD / (2 * chunk.len()) + 1);
    fs::write(&path, &text).unwrap();
    let mut peer = Peer::new(dir.path(), &["yank"]);
    peer.send(Client::Hello { protocol: PROTOCOL });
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
#[test]
fn edits_match_headless_cells_and_clipboard_reply_pastes_and_replays() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("file"), "original\n").unwrap();
    fs::write(root.join("script"), "resize 61 12\nkeys iZ\nframe\n").unwrap();
    let status = strop(root)
        .args([
            "headless",
            "script",
            "file",
            "--log=headless",
            "--log-content",
        ])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let expected: Vec<Vec<Run>> = fs::read_to_string(root.join("headless"))
        .unwrap()
        .lines()
        .filter_map(|line| {
            let event: serde_json::Value = serde_json::from_str(line).unwrap();
            event
                .pointer("/fields/value/cells")
                .cloned()
                .map(|rows| serde_json::from_value(rows).unwrap())
        })
        .next_back()
        .unwrap();
    assert!(contains(&expected, "Zoriginal"));
    let mut peer = Peer::new(root, &["file", "--log=bridge", "--log-content"]);
    peer.send(Client::Hello { protocol: PROTOCOL });
    peer.send(Client::Resize { cols: 61, rows: 12 });
    peer.chars("iZ");
    peer.until(|rows| rows == expected);
    peer.key(KeyCode::Escape);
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
    peer.send(Client::Hello { protocol: PROTOCOL });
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
