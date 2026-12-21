//! The `--ui-stdio` runner: the scenario's inputs go over the bridge, and each
//! `frame` line waits until the painted grid is the headless one.
use crate::scenario::{Dirs, Observed, Op, Scenario};
use std::{
    io::{self, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use strop_bridge::{codec, Client, ClipboardError, Frame, Hello, Run, Server, PROTOCOL};

struct Peer {
    child: Child,
    messages: mpsc::Receiver<io::Result<Server>>,
    rows: Vec<Vec<Run>>,
    cursor: Option<(u16, u16)>,
    style: Option<strop_bridge::CursorShape>,
    copied: Vec<String>,
    reply: Option<String>,
    ended: bool,
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Peer {
    fn start(scenario: &Scenario, dirs: &Dirs) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_strop"));
        dirs.apply(&mut command);
        command.arg("--ui-stdio");
        if let Some(dir) = std::env::var_os("STROP_BRIDGE_LOG_DIR") {
            // The validator's input (models/validate_trace.py): one wire log per scenario.
            let path =
                std::path::Path::new(&dir).join(format!("conformance-{}.jsonl", scenario.name));
            command.arg(format!("--bridge-log={}", path.display()));
        }
        if let Some(open) = &scenario.open {
            command.arg(open);
        }
        let mut child = command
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
            cursor: None,
            style: None,
            copied: Vec::new(),
            reply: scenario.reply.clone(),
            ended: false,
        };
        peer.send(Client::Hello(Hello::local(&[])));
        match peer.next(Duration::from_secs(10)) {
            Ok(Server::Hello(Hello {
                protocol: PROTOCOL, ..
            })) => {}
            other => panic!("expected the bridge hello, got {other:?}"),
        }
        peer
    }
    fn send(&mut self, msg: Client) {
        // A session that has ended (a gap: #436 ends it) leaves a closed pipe.
        let _ = codec::send(self.child.stdin.as_mut().unwrap(), &msg);
    }
    fn next(&mut self, wait: Duration) -> Result<Server, String> {
        match self.messages.recv_timeout(wait) {
            Ok(Ok(msg)) => Ok(msg),
            Ok(Err(error)) => Err(format!("bridge read: {error}")),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("no bridge message in time".into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("the bridge closed its output".into()),
        }
    }
    /// Take every message that is waiting for `wait`, applying frames, answering
    /// the clipboard, and returning how the session stands.
    fn pump(&mut self, wait: Duration) -> Result<(), String> {
        match self.next(wait)? {
            Server::Frame(frame) => self.apply(frame),
            Server::ClipboardRead { id } => {
                let result = self.reply.clone().ok_or(ClipboardError::Unavailable);
                self.send(Client::ClipboardReply { id, result });
            }
            Server::SetClipboard { text } => self.copied.push(text),
            Server::Bye(strop_bridge::Bye { detail: reason, .. }) => {
                self.ended = true;
                return Err(format!("the bridge ended the session: {reason}"));
            }
            Server::Hello { .. } => return Err("a second hello".into()),
            // This peer agrees no capability, so none of these may come (BRIDGE-4).
            other @ (Server::SetClipboardBegin { .. }
            | Server::SetClipboardChunk { .. }
            | Server::SetClipboardCancel { .. }
            | Server::ClipboardReadCancel { .. }) => {
                return Err(format!("a chunk message that was not agreed: {other:?}"));
            }
        }
        Ok(())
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
        self.cursor = frame.cursor;
        self.style = Some(frame.cursor_style.shape);
        self.send(Client::FrameAck { seq: frame.seq });
    }
    fn row_text(runs: &[Run]) -> String {
        runs.iter()
            .map(|run| run.1.repeat(run.0.into()))
            .collect::<String>()
            .trim_end()
            .to_owned()
    }
    fn matches(&self, want: &Observed, text_only: bool) -> bool {
        if text_only {
            return self
                .rows
                .iter()
                .map(|r| Self::row_text(r))
                .eq(want.rows.iter().cloned());
        }
        self.rows == want.cells && self.cursor == want.cursor
    }
}

/// What only the bridge's cells can show: the cell a wide glyph covers is painted with the
/// glyph's own background (`#! wide-cells-share-background`).
fn check_cells(scenario: &Scenario, cells: &[Vec<Run>]) -> Result<(), String> {
    if !scenario.wide_cells_share_background {
        return Ok(());
    }
    for (row, runs) in cells.iter().enumerate() {
        let flat: Vec<(&str, u32)> = runs
            .iter()
            .flat_map(|run| std::iter::repeat_n((run.1.as_str(), run.3), usize::from(run.0)))
            .collect();
        for (column, pair) in flat.windows(2).enumerate() {
            let (glyph, background) = pair[0];
            if ratatui::text::Span::raw(glyph).width() == 2 && pair[1].1 != background {
                return Err(format!(
                    "row {row}, column {column}: the cell {glyph:?} covers has background {}, not {background}",
                    pair[1].1
                ));
            }
        }
    }
    Ok(())
}

pub fn conform(name: &str) {
    let scenario = Scenario::load(name);
    scenario.conform("bridge", || run(&scenario));
}

fn run(scenario: &Scenario) -> Result<(), String> {
    let project = scenario.project();
    let oracle = if scenario.bridge_only {
        Vec::new()
    } else {
        scenario.oracle(&project)?
    };
    let dirs = scenario.fresh(&project);
    let mut peer = Peer::start(scenario, &dirs);
    let ready = scenario.ready_marker();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !peer
        .rows
        .iter()
        .any(|row| Peer::row_text(row).contains(&ready))
    {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(format!(
                "the bridge never showed {ready:?} before any input"
            ));
        }
        peer.pump(left)?;
    }
    let mut last = None;
    for op in &scenario.ops {
        match op {
            Op::Input(input) => {
                let input =
                    serde_json::from_value(input.clone()).map_err(|e| format!("{input}: {e}"))?;
                peer.send(Client::Input(input));
            }
            Op::Resize(cols, rows) => peer.send(Client::Resize {
                cols: *cols,
                rows: *rows,
            }),
            Op::Frame(number) => {
                if scenario.bridge_only {
                    let deadline = Instant::now() + Duration::from_secs(60);
                    loop {
                        let text = peer
                            .rows
                            .iter()
                            .map(|r| Peer::row_text(r))
                            .collect::<Vec<_>>()
                            .join("\n");
                        let sized = scenario.size.is_none_or(|(columns, rows)| {
                            peer.rows.len() == usize::from(rows)
                                && peer.rows[0].iter().map(|run| run.0).sum::<u16>() == columns
                        });
                        if sized
                            && scenario
                                .expect
                                .iter()
                                .all(|needle| text.contains(needle.as_str()))
                        {
                            last = Some(Observed {
                                rows: Vec::new(),
                                cells: peer.rows.clone(),
                                cursor: peer.cursor,
                            });
                            break;
                        }
                        let left = deadline.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            return Err(format!(
                                "frame {number}: the bridge never showed {:?}\n{text}",
                                scenario.expect
                            ));
                        }
                        peer.pump(left)?;
                    }
                    continue;
                }
                // The window's cells give a covered cell its glyph's colours (#437); the
                // headless observation is the tape's and does not.
                let mut want = oracle[*number - 1].clone();
                strop_server::extend_covered_cells(&mut want.cells);
                let deadline = Instant::now() + Duration::from_secs(60);
                while !peer.matches(&want, scenario.text_only) {
                    let left = deadline.saturating_duration_since(Instant::now());
                    let pumped = if left.is_zero() {
                        Err("the deadline".to_owned())
                    } else {
                        peer.pump(left)
                    };
                    if let Err(why) = pumped {
                        let got: Vec<String> =
                            peer.rows.iter().map(|r| Peer::row_text(r)).collect();
                        return Err(format!(
                            "frame {number}: the bridge never painted the headless cells ({why}; cursor {:?}, want {:?})\n{}",
                            peer.cursor,
                            want.cursor,
                            {
                                let text = crate::scenario::first_row_difference(&want.rows, &got);
                                let style = (0..want.cells.len().max(peer.rows.len()))
                                    .find(|&i| want.cells.get(i) != peer.rows.get(i))
                                    .map(|i| format!("\nfirst differing cells, row {i}:\n  want {:?}\n  got  {:?}", want.cells.get(i), peer.rows.get(i)))
                                    .unwrap_or_default();
                                format!("{text}{style}")
                            }
                        ));
                    }
                }
                last = Some(want);
            }
        }
    }
    if !scenario.bridge_only {
        scenario.check_expectations(&last.expect("a frame"))?;
    }
    if !scenario.text_only {
        check_cells(scenario, &peer.rows)?;
    }
    if let Some(shape) = &scenario.cursor_style {
        if peer
            .style
            .map(|s| format!("{s:?}").to_lowercase())
            .as_deref()
            != Some(shape.as_str())
        {
            return Err(format!(
                "the bridge's cursor shape is {:?}, not {shape}",
                peer.style
            ));
        }
    }
    if scenario.mouse_capture_off {
        return Err("a bridge frame carries no mouse-capture fact".into());
    }
    if let Some(want) = &scenario.clipboard {
        // The write travels beside the frame that shows it; give it a moment.
        let deadline = Instant::now() + Duration::from_secs(5);
        while peer.copied.last() != Some(want) && Instant::now() < deadline {
            if peer.pump(Duration::from_millis(200)).is_err() && peer.ended {
                break;
            }
        }
        if peer.copied.last() != Some(want) {
            return Err(format!(
                "the bridge asked the client to copy {:?}, not {want:?}",
                peer.copied
            ));
        }
    }
    if !scenario.exits {
        // `Close` is `:qa`, refused while a scenario leaves a buffer modified (#1014).
        peer.send(Client::Bye(strop_bridge::Bye::new(
            strop_bridge::ByeKind::Quit,
            "scenario over",
        )));
    }
    // The session ends with a Bye, then the process exits 0.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !peer.ended {
        let left = deadline.saturating_duration_since(Instant::now());
        match peer.next(left) {
            Ok(Server::Bye(_)) => peer.ended = true,
            Ok(Server::Frame(frame)) => peer.apply(frame),
            Ok(Server::SetClipboard { text }) => peer.copied.push(text),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    drop(peer.child.stdin.take());
    let status = peer.child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("the bridge exited {status}"));
    }
    Ok(())
}
