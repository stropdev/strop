//! What the user feels (#519): scenarios that run the shipped `strop`
//! binary over `--ui-stdio`, not the engine in process.
//!
//! - `bridge`: a full frame of combining-mark-heavy text at 160x50 and at
//!   400x120, encoded by the server and decoded here (#436: a frame over
//!   the 8 MiB message cap ended the session).
//! - `paste`: a producer that writes pastes without waiting, and the
//!   resident memory the editor reaches (#435: the byte bound on queued
//!   paste text was never applied).
//! - `cold_start`: process start to the first frame.
//!
//! The binary is `STROP_BENCH_BINARY`, else `strop` beside `strop-dev`.
//! `release-local.sh package` points it at the extracted tarball, so the
//! numbers are the shipped program's. A failure is worded as an overrun
//! ("is over its ... budget") so the package reports it and goes on.

use super::Bench;
use std::io::{self, BufReader};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use strop_host::cap::LocalFs;

use strop_bridge::{codec, input::Input, Client, Frame, Hello, Server, StyledSpan};

use super::Fixture;

const RESIZES: usize = 8;
const FRAME_WAIT: Duration = Duration::from_secs(20);
/// A full frame, encoded and decoded, past this is over budget.
const FRAME_BUDGET: Duration = Duration::from_secs(2);
const COLD_START_BUDGET: Duration = Duration::from_millis(1_500);
const PASTES: usize = 32;
const PASTE_BYTES: usize = 4 << 20;

pub(super) fn binary(bench: &Bench) -> io::Result<PathBuf> {
    if let Some(path) = &bench.binary {
        return Ok(path.clone());
    }
    let own = std::env::current_exe()?;
    own.parent()
        .map(|dir| dir.join("strop"))
        .filter(|path| bench.caps.files.exists(path))
        .ok_or_else(|| io::Error::other("no strop binary: set STROP_BENCH_BINARY"))
}

/// A server and a thread that decodes what it says.
struct Peer {
    files: LocalFs,
    child: Child,
    messages: mpsc::Receiver<io::Result<Option<Server>>>,
    reader: Option<thread::JoinHandle<()>>,
    last_bytes: usize,
    show_frames: bool,
}

impl Peer {
    fn spawn(bench: &Bench, dir: &std::path::Path, args: &[&str]) -> io::Result<Self> {
        let mut child = bench
            .caps
            .programs
            .command(binary(bench)?)?
            .arg("--ui-stdio")
            .args(args)
            .current_dir(dir)
            .env_clear()
            .env("HOME", dir)
            .env("PATH", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stream = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("no stdout"))?,
        );
        let (tx, messages) = mpsc::channel();
        let reader = thread::spawn(move || loop {
            let message = codec::receive::<Server>(&mut stream);
            let last = !matches!(message, Ok(Some(_)));
            if tx.send(message).is_err() || last {
                break;
            }
        });
        Ok(Self {
            files: bench.caps.files,
            child,
            messages,
            reader: Some(reader),
            last_bytes: 0,
            show_frames: bench.show_frames,
        })
    }

    fn send(&mut self, message: &Client) -> io::Result<()> {
        let stdin = self
            .child
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::other("no stdin"))?;
        codec::send(stdin, message)
    }

    /// The next message, or why there is none.
    fn recv(&self, wait: Duration) -> Result<Server, String> {
        match self.messages.recv_timeout(wait) {
            Ok(Ok(Some(Server::Bye(bye)))) => Err(format!("the session ended: {}", bye.detail)),
            Ok(Ok(Some(message))) => Ok(message),
            Ok(Ok(None)) => Err("the session ended (EOF)".into()),
            Ok(Err(error)) => Err(format!("the session's output did not decode: {error}")),
            Err(_) => Err(format!("no message within {wait:?}")),
        }
    }

    /// Hello both ways, then the first frame.
    fn handshake(&mut self) -> Result<(), String> {
        match self.recv(FRAME_WAIT)? {
            Server::Hello(_) => {}
            other => return Err(format!("expected Hello, got {other:?}")),
        }
        self.send(&Client::Hello(Hello::local(&[])))
            .map_err(|e| e.to_string())
    }

    fn frame(&mut self, wait: Duration) -> Result<Frame, String> {
        loop {
            if let Server::Frame(frame) = self.recv(wait)? {
                if self.show_frames {
                    eprintln!("{:?}", frame.rows.iter().take(3).collect::<Vec<_>>());
                }
                self.last_bytes =
                    codec::encode(&Server::Frame(frame.clone())).map_or(0, |bytes| bytes.len());
                self.send(&Client::FrameAck { seq: frame.seq })
                    .map_err(|e| e.to_string())?;
                return Ok(frame);
            }
        }
    }

    fn peak_resident(&self) -> Option<u64> {
        // The kernel's account of the child, not a user's file (a developer-tool exception, FS-1).
        let mut status = String::new();
        std::io::Read::read_to_string(
            &mut self
                .files
                .open(format!("/proc/{}/status", self.child.id()))
                .ok()?,
            &mut status,
        )
        .ok()?;
        let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib << 10)
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn over(what: &str, budget: &str, why: String) -> io::Error {
    io::Error::other(format!("{what} is over its {budget} budget: {why}"))
}

/// `lines` lines of `cells` graphemes, each a base letter and `marks`
/// combining marks, a space between them (adjacent marked clusters are
/// painted as one).
fn marked_text(lines: usize, cells: usize, marks: usize) -> String {
    let cell: String = std::iter::once('a')
        .chain(std::iter::repeat_n('\u{0301}', marks))
        .collect();
    let line = format!("{cell} ").repeat(cells);
    let mut text = String::with_capacity((line.len() + 1) * lines);
    for _ in 0..lines {
        text.push_str(&line);
        text.push('\n');
    }
    text
}

// A capped frame carries a prefix of each grapheme (#436). Its wire size
// is not a lower bound on the amount of text that reached the screen.
fn has_marked_text(rows: &[(u16, Vec<StyledSpan>)]) -> bool {
    rows.iter()
        .any(|(_, spans)| spans.iter().any(|span| span.text.starts_with("a\u{0301}")))
}

fn bridge_at(bench: &Bench, cols: u16, rows: u16, marks: usize) -> io::Result<()> {
    let what = format!("bridge {cols}x{rows} marks={marks}");
    let fixture = Fixture::new(bench, "felt_bridge")?;
    fixture.write(
        "marked.txt",
        &marked_text(usize::from(rows) + 8, usize::from(cols) + 8, marks),
    )?;
    let mut peer = Peer::spawn(bench, &fixture.dir, &["marked.txt"])?;
    let fail = |why: String| over(&what, "frame delivery", why);
    peer.handshake().map_err(fail)?;
    peer.send(&Client::Resize { cols, rows })?;
    // The file arrives after the first frames: wait for a screen that
    // carries the marks, or the scenario measures a blank one.
    let deadline = bench.now() + FRAME_WAIT;
    loop {
        let frame = peer.frame(FRAME_WAIT).map_err(fail)?;
        if frame.size == (cols, rows) && has_marked_text(&frame.rows) {
            break;
        }
        if bench.now() > deadline {
            return Err(over(
                &what,
                "frame delivery",
                "the file never reached the screen".into(),
            ));
        }
    }
    let mut op = bench.op("frame");
    let mut bytes = 0;
    // Every resize paints the whole screen: the first one is the cold one.
    for n in 0..RESIZES {
        let (cols, rows) = (cols - u16::from(n % 2 == 0), rows);
        let started = bench.now();
        peer.send(&Client::Resize { cols, rows })?;
        loop {
            let frame = peer.frame(FRAME_WAIT).map_err(fail)?;
            if frame.size == (cols, rows) {
                if !has_marked_text(&frame.rows) {
                    return Err(over(&what, "frame delivery", "missing marked text".into()));
                }
                break;
            }
        }
        op.samples.push(started.elapsed());
        bytes = peer.last_bytes;
    }
    println!(
        "bridge {cols}x{rows}, {marks} combining marks per cell, a full frame is {} KiB of the 8192 KiB message cap",
        bytes >> 10
    );
    op.report();
    if op.pct(95) > FRAME_BUDGET.as_secs_f64() * 1000.0 {
        return Err(over(
            &what,
            "frame delivery",
            format!(
                "p95 {:.0} ms against {} ms",
                op.pct(95),
                FRAME_BUDGET.as_millis()
            ),
        ));
    }
    Ok(())
}

#[test]
fn a_capped_grapheme_identifies_the_fixture_but_a_blank_or_plain_grid_does_not() {
    let span = |symbol: &str| StyledSpan {
        style_idx: 0,
        cell_width: 1,
        text: symbol.into(),
    };
    assert!(!has_marked_text(&[(0, vec![span(""), span("a")])]));
    assert!(has_marked_text(&[
        (0, vec![span("")]),
        (1, vec![span(""), span("a\u{0301}\u{0301}")]),
    ]));
}

/// Both sizes always run; the first failure is the one reported.
pub(super) fn bridge(bench: &Bench) -> io::Result<()> {
    let small = bridge_at(bench, 160, 50, 24);
    let large = bridge_at(bench, 400, 120, 180);
    small.and(large)
}

/// The editor's peak resident growth while a producer writes `PASTES`
/// pastes without waiting for it.
fn paste_growth(bench: &Bench) -> io::Result<u64> {
    let what = "paste memory";
    let fixture = Fixture::new(bench, "felt_paste")?;
    fixture.write("file.txt", "text\n")?;
    let mut peer = Peer::spawn(bench, &fixture.dir, &["file.txt"])?;
    let fail = |why: String| over(what, "resident-memory", why);
    peer.handshake().map_err(fail)?;
    peer.frame(FRAME_WAIT).map_err(fail)?;
    peer.send(&Client::Input(Input::Key(strop_bridge::input::KeyEvent {
        code: strop_bridge::input::KeyCode::Char('i'),
        kind: strop_bridge::input::KeyKind::Press,
        modifiers: Default::default(),
        state: Default::default(),
    })))?;
    peer.frame(FRAME_WAIT).map_err(fail)?;
    let idle = peer
        .peak_resident()
        .ok_or_else(|| io::Error::other("the resident size is read from /proc: Linux only"))?;
    let text = format!("{}\n", "x".repeat(79)).repeat(PASTE_BYTES / 80);
    // Encoded once: the producer's pace is the pipe's, not the serializer's.
    let encoded = codec::encode(&Client::Input(Input::Paste(text)))?;
    let mut stdin = peer
        .child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("no stdin"))?;
    let producer = thread::spawn(move || {
        for _ in 0..PASTES {
            if std::io::Write::write_all(&mut stdin, &encoded).is_err() {
                return;
            }
        }
    });
    let started = bench.now();
    let mut peak = idle;
    while !producer.is_finished() && started.elapsed() < Duration::from_secs(120) {
        thread::sleep(Duration::from_millis(10));
        peak = peak.max(peer.peak_resident().unwrap_or(peak));
    }
    peak = peak.max(peer.peak_resident().unwrap_or(peak));
    drop(peer);
    let _ = producer.join();
    Ok(peak.saturating_sub(idle))
}

/// Resident growth for pastes written without waiting: the pasted text
/// once in the editor and once more while it waits is the ceiling (#435).
/// On 0.81.0 the queue admits them all, and applying a paste costs several
/// times its size on top: the peak is about five times the bytes written.
pub(super) fn paste(bench: &Bench) -> io::Result<()> {
    let written = (PASTES * PASTE_BYTES) as u64;
    let ceiling = 2 * written;
    let grew = paste_growth(bench)?;
    println!(
        "paste ({PASTES} x {} MiB written without waiting): resident +{} MiB (ceiling +{} MiB, twice the bytes written)",
        PASTE_BYTES >> 20,
        grew >> 20,
        ceiling >> 20
    );
    if grew > ceiling {
        return Err(over(
            "paste memory",
            "resident-memory",
            format!("+{} MiB against +{} MiB", grew >> 20, ceiling >> 20),
        ));
    }
    Ok(())
}

pub(super) fn cold_start(bench: &Bench) -> io::Result<()> {
    let fixture = Fixture::new(bench, "felt_cold")?;
    fixture.write("file.txt", "text\n")?;
    let mut op = bench.op("first_frame");
    for _ in 0..10 {
        let started = bench.now();
        let mut peer = Peer::spawn(bench, &fixture.dir, &["file.txt"])?;
        let fail = |why: String| over("cold start", "first-frame", why);
        peer.handshake().map_err(fail)?;
        peer.frame(FRAME_WAIT).map_err(fail)?;
        op.samples.push(started.elapsed());
    }
    println!("cold_start (process start to the first frame, over --ui-stdio)");
    op.report();
    if op.pct(95) > COLD_START_BUDGET.as_secs_f64() * 1000.0 {
        return Err(over(
            "cold start",
            "first-frame",
            format!(
                "p95 {:.0} ms against {} ms",
                op.pct(95),
                COLD_START_BUDGET.as_millis()
            ),
        ));
    }
    Ok(())
}
