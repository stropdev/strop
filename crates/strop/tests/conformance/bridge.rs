//! The `--ui-stdio` runner: the scenario's inputs go over the bridge, and each
//! `frame` line waits until the painted grid is the headless one.
use crate::scenario::{untimed, untimed_text, Dirs, Observed, Op, Scenario};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};
use std::{
    io::{self, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use strop_bridge::{
    codec, frames::Mirror, CellSpan, Client, ClipboardError, Frame, Hello, Run, Server, StyleEntry,
    PROTOCOL,
};

struct Peer {
    child: Child,
    messages: mpsc::Receiver<io::Result<Server>>,
    mirror: Mirror,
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

fn expand_span_row(spans: &[CellSpan]) -> Vec<(String, StyleEntry)> {
    let mut cells = Vec::new();
    for span in spans {
        if span.text.is_empty() {
            for _ in 0..span.cell_width {
                cells.push((" ".to_owned(), span.style));
            }
        } else if span.cell_width == 1 {
            cells.push((span.text.clone(), span.style));
        } else {
            let mut buf = Buffer::empty(Rect::new(0, 0, span.cell_width, 1));
            buf.set_string(0, 0, &span.text, Style::default());
            for x in 0..span.cell_width {
                cells.push((buf[(x, 0)].symbol().to_owned(), span.style));
            }
        }
    }
    cells
}

fn expand_run_row(runs: &[Run]) -> Vec<(String, StyleEntry)> {
    let mut cells = Vec::new();
    for Run(count, symbol, fg, bg, underline, modifiers, _) in runs {
        let style = StyleEntry {
            fg: *fg,
            bg: *bg,
            underline: *underline,
            modifiers: *modifiers,
        };
        for _ in 0..*count {
            cells.push((symbol.clone(), style));
        }
    }
    cells
}

impl Peer {
    fn start(scenario: &Scenario, dirs: &Dirs) -> Self {
        let bin = std::env::var_os("STROP_BIN")
            .unwrap_or_else(|| std::ffi::OsString::from(env!("CARGO_BIN_EXE_strop")));
        let mut command = Command::new(bin);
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
            mirror: Mirror::new(),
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
        // A session that has ended leaves a closed pipe.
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
            Server::Frame(frame) => self.apply(frame)?,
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
    fn apply(&mut self, frame: Frame) -> Result<(), String> {
        let seq = self.mirror.apply(frame).map_err(|e| e.to_string())?;
        self.style = Some(self.mirror.cursor_style().shape);
        self.send(Client::FrameAck { seq });
        Ok(())
    }
    fn row_texts(&self) -> Vec<String> {
        (0..self.mirror.rows().len())
            .map(|row| untimed_text(self.mirror.row_text(row).trim_end()))
            .collect()
    }
    fn expanded_cells(&self) -> Vec<Vec<(String, StyleEntry)>> {
        self.mirror
            .rows()
            .iter()
            .map(|row| untimed(expand_span_row(row)))
            .collect()
    }
    fn matches(&self, want: &Observed, text_only: bool) -> bool {
        if text_only {
            return self.row_texts() == want.rows;
        }
        if self.mirror.cursor() != want.cursor || self.mirror.rows().len() != want.cells.len() {
            return false;
        }
        self.mirror
            .rows()
            .iter()
            .zip(&want.cells)
            .all(|(got, want)| untimed(expand_span_row(got)) == untimed(expand_run_row(want)))
    }
}

/// What only the bridge's cells can show: the cell a wide glyph covers is painted with the
/// glyph's own background (`#! wide-cells-share-background`).
fn check_cells(scenario: &Scenario, cells: &[Vec<(String, StyleEntry)>]) -> Result<(), String> {
    if !scenario.wide_cells_share_background {
        return Ok(());
    }
    for (row, flat) in cells.iter().enumerate() {
        for (column, pair) in flat.windows(2).enumerate() {
            let (glyph, style) = &pair[0];
            if ratatui::text::Span::raw(glyph.as_str()).width() == 2 && pair[1].1.bg != style.bg {
                return Err(format!(
                    "row {row}, column {column}: the cell {glyph:?} covers has background {}, not {}",
                    pair[1].1.bg, style.bg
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
    while !peer.row_texts().iter().any(|row| row.contains(&ready)) {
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
                        let text = peer.row_texts().join("\n");
                        let sized = scenario
                            .size
                            .is_none_or(|(columns, rows)| peer.mirror.size() == (columns, rows));
                        if sized
                            && scenario
                                .expect
                                .iter()
                                .all(|needle| text.contains(needle.as_str()))
                        {
                            last = Some(Observed {
                                rows: Vec::new(),
                                cells: Vec::new(),
                                cursor: peer.mirror.cursor(),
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
                // The bridge's spans give a covered cell its glyph's colours (#437); the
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
                        let got = peer.row_texts();
                        let got_cells = peer.expanded_cells();
                        let want_cells: Vec<_> = want
                            .cells
                            .iter()
                            .map(|r| untimed(expand_run_row(r)))
                            .collect();
                        return Err(format!(
                            "frame {number}: the bridge never painted the headless cells ({why}; cursor {:?}, want {:?})\n{}",
                            peer.mirror.cursor(),
                            want.cursor,
                            {
                                let text = crate::scenario::first_row_difference(&want.rows, &got);
                                let style = (0..want_cells.len().max(got_cells.len()))
                                    .find(|&i| want_cells.get(i) != got_cells.get(i))
                                    .map(|i| format!("\nfirst differing cells, row {i}:\n  want {:?}\n  got  {:?}", want_cells.get(i), got_cells.get(i)))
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
        check_cells(scenario, &peer.expanded_cells())?;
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
            Ok(Server::Frame(frame)) => peer.apply(frame)?,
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
