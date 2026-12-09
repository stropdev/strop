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

fn strop(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_strop"));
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
impl Peer {
    fn new(dir: &Path, args: &[&str]) -> Self {
        let mut child = strop(dir)
            .arg("--ui-stdio")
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
    let mut peer = Peer::new(
        temp.path(),
        &["resource", "--log-file", "log", "--log-content"],
    );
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
fn mouse_drag_selects_the_same_whole_wide_glyphs_as_the_tui() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide");
    fs::write(&path, "let 名前 = \"山田太郎\";\nlet age = 42;\n").unwrap();
    let mut peer = Peer::new(dir.path(), &["wide"]);
    peer.send(Client::Hello { protocol: PROTOCOL });
    peer.send(Client::Resize { cols: 48, rows: 8 });
    peer.until(|rows| rows.len() == 8 && contains(rows, "let 名"));
    let (row, runs) = peer
        .rows
        .iter()
        .enumerate()
        .find(|(_, runs)| runs.iter().any(|r| r.1 == "名"))
        .unwrap();
    let start: u16 = runs.iter().take_while(|r| r.1 != "名").map(|r| r.0).sum();
    // Same trailing cells of 前 and 田 as render::golden_mouse_tests.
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
            "--log-file",
            "headless",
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
    let mut peer = Peer::new(root, &["file", "--log-file", "bridge", "--log-content"]);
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
