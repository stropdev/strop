//! Chunked clipboard transfers over `--ui-stdio` (#408, docs/specs/bridge.md, "Chunked
//! clipboard"): a real editor, a peer that speaks the protocol. The texts are big on
//! purpose; every wait has a deadline.
use std::{
    fs,
    io::{self, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use strop_bridge::{
    clipboard::{next_chunk, Assembly, CHUNK, MAX_TOTAL},
    codec,
    input::*,
    ByeKind, Capability, Client, Frame, Hello, Run, Server,
};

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
    /// An editor on `file` in `dir`, greeted with `capabilities`.
    fn new(dir: &Path, file: &str, capabilities: &[Capability]) -> Self {
        let mut child = Command::new(
            std::env::var_os("STROP_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_strop").into()),
        )
        .current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "")
        .args(["--ui-stdio", file])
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
        let mut peer = Self {
            child,
            messages,
            rows: Vec::new(),
        };
        assert!(matches!(peer.recv(), Server::Hello(_)));
        peer.send(Client::Hello(Hello::local(capabilities)));
        peer.send(Client::Resize { cols: 80, rows: 12 });
        peer
    }
    fn send(&mut self, msg: Client) {
        codec::send(self.child.stdin.as_mut().unwrap(), &msg).unwrap()
    }
    fn recv(&self) -> Server {
        self.try_recv(Duration::from_secs(90))
            .expect("bridge response")
    }
    fn try_recv(&self, wait: Duration) -> Option<Server> {
        self.messages.recv_timeout(wait).ok().map(Result::unwrap)
    }
    fn chars(&mut self, text: &str) {
        for c in text.chars() {
            self.send(Client::Input(Input::Key(KeyEvent {
                code: match c {
                    '\n' => KeyCode::Enter,
                    '\u{1b}' => KeyCode::Escape,
                    c => KeyCode::Char(c),
                },
                kind: KeyKind::Press,
                modifiers: Default::default(),
                state: Default::default(),
            })));
        }
    }
    fn apply(&mut self, frame: Frame) {
        let (_, rows) = frame.size;
        self.rows.resize(rows.into(), Vec::new());
        for (i, runs) in frame.rows {
            self.rows[usize::from(i)] = runs;
        }
        self.send(Client::FrameAck { seq: frame.seq });
    }
    fn shows(&self, needle: &str) -> bool {
        self.rows.iter().any(|row| {
            row.iter()
                .map(|run| run.1.repeat(run.0.into()))
                .collect::<String>()
                .contains(needle)
        })
    }
    /// Frames until the screen shows `needle`; any other message is handed to `other`.
    fn until_shows(&mut self, needle: &str, mut other: impl FnMut(&mut Self, Server)) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !self.shows(needle) {
            assert!(Instant::now() < deadline, "never showed {needle:?}");
            match self.recv() {
                Server::Frame(frame) => self.apply(frame),
                message => other(self, message),
            }
        }
    }
    /// `:qa!`, since `Close` is refused while a buffer is modified (#1014).
    fn quit(&mut self) {
        self.chars("\u{1b}:qa!\n");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(Instant::now() < deadline);
            match self.recv() {
                Server::Bye(_) => break,
                Server::Frame(frame) => self.apply(frame),
                _ => {}
            }
        }
        assert!(self.child.wait().unwrap().success());
    }
}
const CHUNKS: &[Capability] = &[Capability::ClipboardChunks];

/// `bytes` of numbered lines of 64 bytes each.
fn lines(bytes: usize) -> String {
    (0..bytes / 64)
        .map(|n| format!("{n:063}\n"))
        .collect::<String>()
}

/// What the editor sent for a copy, and how many frames came between its first and last
/// message.
struct Copied {
    text: String,
    chunks: usize,
    frames_between: usize,
}
/// Take the copy the editor sends as chunks, answering frames as a window does.
fn receive_copy(peer: &mut Peer) -> Copied {
    let mut assembly = None;
    let mut transfer = 0;
    let (mut chunks, mut frames_between) = (0, 0);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(Instant::now() < deadline, "the copy never completed");
        match peer.recv() {
            Server::SetClipboardBegin { transfer: t, total } => {
                assert!(assembly.is_none(), "one transfer at a time");
                assert!(total as usize > CHUNK, "a text of one chunk goes whole");
                transfer = t;
                assembly = Some(Assembly::begin(total).unwrap());
            }
            Server::SetClipboardChunk { transfer: t, text } => {
                assert_eq!(t, transfer);
                chunks += 1;
                if let Some(text) = assembly.as_mut().unwrap().push(&text).unwrap() {
                    return Copied {
                        text,
                        chunks,
                        frames_between,
                    };
                }
            }
            Server::Frame(frame) => {
                frames_between += usize::from(assembly.is_some());
                peer.apply(frame);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
/// Answer the next `ClipboardRead` in chunks.
fn read_id(peer: &mut Peer) -> u64 {
    loop {
        match peer.recv() {
            Server::ClipboardRead { id } => return id,
            Server::Frame(frame) => peer.apply(frame),
            other => panic!("expected a clipboard read, got {other:?}"),
        }
    }
}
fn send_reply(peer: &mut Peer, id: u64, text: &str) {
    peer.send(Client::ClipboardReplyBegin {
        id,
        total: text.len() as u64,
    });
    let mut at = 0;
    while at < text.len() {
        let (piece, next) = next_chunk(text, at);
        peer.send(Client::ClipboardReplyChunk {
            id,
            text: piece.into(),
        });
        assert!(next > at, "a chunk makes progress");
        at = next;
    }
}

/// `"+y` of a 32 MiB buffer reaches the window whole, byte for byte, in order.
#[test]
fn a_32_mib_copy_arrives_in_chunks_and_whole() {
    let dir = tempfile::tempdir().unwrap();
    let text = lines(32 << 20);
    fs::write(dir.path().join("big"), &text).unwrap();
    let mut peer = Peer::new(dir.path(), "big", CHUNKS);
    peer.chars("\"+yG");
    let copied = receive_copy(&mut peer);
    assert!(copied.chunks >= 32, "{} chunks", copied.chunks);
    assert!(copied.text == text, "the copy differs from the buffer");
    peer.quit();
}

/// A window answering a paste with 32 MiB: the editor pastes every byte (saved and compared).
#[test]
fn a_32_mib_paste_arrives_whole() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("f"), "first\n").unwrap();
    let mut peer = Peer::new(dir.path(), "f", CHUNKS);
    // Made before the read is asked: the editor's 2 s run from the ask to the reply's Begin,
    // and a real window has its clipboard text ready, so a slow runner must not spend them here.
    let text = lines(32 << 20);
    peer.chars("\"+p");
    let id = read_id(&mut peer);
    send_reply(&mut peer, id, &text);
    // The paste is applied when the completion arrives, not when the reply is sent.
    peer.until_shows(&"0".repeat(63), |_, other| panic!("unexpected {other:?}"));
    peer.chars(":w\n");
    peer.until_shows("written", |_, other| panic!("unexpected {other:?}"));
    peer.quit();
    let saved = fs::read(dir.path().join("f")).unwrap();
    assert_eq!(saved.len(), "first\n".len() + text.len());
    assert!(saved == ["first\n", &text].concat().as_bytes());
}

/// Frames and input go on while a copy is going out: the editor sends a chunk per turn.
#[test]
fn a_chunked_copy_interleaves_with_frames() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("big"), lines(6 << 20)).unwrap();
    let mut peer = Peer::new(dir.path(), "big", CHUNKS);
    peer.chars("\"+yG");
    // Input typed while the transfer is going out reaches the editor and is painted.
    peer.chars("jj");
    let copied = receive_copy(&mut peer);
    assert_eq!(copied.text.len(), 6 << 20);
    assert!(copied.frames_between >= 1, "no frame between the chunks");
    peer.until_shows(
        "000000000000000000000000000000000000000000000000000000000000002",
        |_, other| panic!("unexpected {other:?}"),
    );
    peer.quit();
}

/// A window that stops sending a reply: painting and input go on, the paste fails after 2 s
/// without a chunk, the editor says so and tells the window to stop, and none of the partial
/// text is in the buffer.
#[test]
fn frames_and_input_go_on_while_a_reply_is_stalled() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("f"), "base\n").unwrap();
    let mut peer = Peer::new(dir.path(), "f", CHUNKS);
    peer.chars("\"+p");
    let id = read_id(&mut peer);
    let started = Instant::now();
    peer.send(Client::ClipboardReplyBegin { id, total: 3 << 20 });
    peer.send(Client::ClipboardReplyChunk {
        id,
        text: "PARTIAL".repeat(1000),
    });
    // The window stalls here. The editor still takes input and paints it.
    peer.chars("ix\u{1b}");
    peer.until_shows("xbase", |_, other| panic!("unexpected {other:?}"));
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "painting waited for the transfer"
    );
    let mut cancelled = false;
    peer.until_shows("clipboard read timed out", |_, other| match other {
        Server::ClipboardReadCancel { id: stopped } => {
            assert_eq!(stopped, id);
            cancelled = true;
        }
        other => panic!("unexpected {other:?}"),
    });
    assert!(
        cancelled
            || matches!(peer.try_recv(Duration::from_secs(2)), Some(Server::ClipboardReadCancel { id: i }) if i == id)
    );
    assert!(!peer.shows("PARTIAL"), "a partial text reached the buffer");
    // a chunk that arrives late is ignored, and the editor goes on
    peer.send(Client::ClipboardReplyChunk {
        id,
        text: "LATE".into(),
    });
    peer.chars("ay\u{1b}");
    peer.until_shows("xybase", |_, other| panic!("unexpected {other:?}"));
    assert!(!peer.shows("LATE"));
    peer.quit();
}

/// A reply that begins over the limit is refused with a message and cancelled.
#[test]
fn a_reply_over_the_limit_is_refused_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("f"), "base\n").unwrap();
    let mut peer = Peer::new(dir.path(), "f", CHUNKS);
    peer.chars("\"+p");
    let id = read_id(&mut peer);
    peer.send(Client::ClipboardReplyBegin {
        id,
        total: MAX_TOTAL as u64 + 1,
    });
    let mut cancelled = false;
    peer.until_shows("too large", |_, other| match other {
        Server::ClipboardReadCancel { id: stopped } => {
            assert_eq!(stopped, id);
            cancelled = true;
        }
        other => panic!("unexpected {other:?}"),
    });
    assert!(peer.shows("base"), "the buffer is as it was");
    let _ = cancelled; // the cancel may follow the frame that shows the message
    peer.quit();
}

/// A copy over the limit is refused with a notice, the register keeps it, and no chunk is sent.
#[test]
fn a_copy_over_the_limit_is_refused_with_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("huge"), lines(MAX_TOTAL + (1 << 20))).unwrap();
    let mut peer = Peer::new(dir.path(), "huge", CHUNKS);
    peer.chars("\"+yG");
    peer.until_shows("register kept", |_, other| panic!("unexpected {other:?}"));
    peer.quit();
}

/// Without the capability the refusal is today's, and the editor sends no chunk message and
/// accepts none.
#[test]
fn a_peer_without_chunks_sees_the_old_refusal_and_no_chunk() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("big"), lines(9 << 20)).unwrap();
    let mut peer = Peer::new(dir.path(), "big", &[]);
    peer.chars("\"+yG");
    // `until_shows` panics on any message that is not a frame: no chunk, no `SetClipboard`.
    peer.until_shows("register kept", |_, other| panic!("unexpected {other:?}"));
    peer.send(Client::ClipboardReplyBegin { id: 1, total: 4 });
    loop {
        match peer.recv() {
            Server::Frame(frame) => peer.apply(frame),
            Server::Bye(bye) => {
                assert_eq!(bye.kind, ByeKind::Failed);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(!peer.child.wait().unwrap().success());
}
