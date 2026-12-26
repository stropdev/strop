//! `strop-dev bench frame` (RFC 2026-11-28 D3, #323): the frames a user sees.
//! A generated repository — a highlighted Rust file of 10,000 lines,
//! prose, a few commits, a staged and an unstaged change — driven through
//! [`Drive`], and each view's steady frame painted through the live
//! presenter (`terminal/present.rs`) into one persistent terminal over a
//! sink at 160×50, as the native frontend paints it. Reports the
//! unchanged frame per view and, for the file, a typed character and its
//! frame. Three carry budgets on their 95th percentile (D3, #519): the highlighted
//! file's unchanged frame, a typed character with its frame, and the
//! commit log's unchanged frame.

use std::io::{self, Write};
use std::mem::Discriminant;
use std::path::Path;
use std::time::Duration;

use crossterm::cursor::SetCursorStyle;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{Terminal, TerminalOptions, Viewport};
use strop_core::frontend_input::Key;
use strop_core::Buffer;

use super::{gen_source, Drive, Fixture, Op, SETTLE};
use crate::editor::events::Request;
use crate::editor::io::OpenIntent;
use crate::editor::{Editor, Surface};
use crate::terminal::present;
use strop_server::Delivery;

const COLUMNS: u16 = 160;
const ROWS: u16 = 50;
fn frames() -> usize {
    super::scaled(300, 10)
}

const FILE: Duration = Duration::from_micros(600);
const FILE_INSERT: Duration = Duration::from_micros(900);
const LOG: Duration = Duration::from_micros(1_500);

/// Past its budget at the 95th percentile is an error: the median hides the
/// frames a user notices (#519).
pub(super) fn p95_within(op: &Op, budget: Duration) -> io::Result<()> {
    let p95 = op.pct(95);
    let limit = budget.as_secs_f64() * 1000.0;
    if p95 > limit {
        return Err(io::Error::other(format!(
            "{} p95 {p95:.3} ms is over its {limit:.3} ms budget",
            op.name
        )));
    }
    Ok(())
}

/// A shared workstation deschedules a process for milliseconds: a p95 over
/// 300 microsecond frames then measures the neighbours. Each view is
/// measured in `ROUNDS` rounds and the round with the lowest p95 is kept,
/// so a budget fails only when every round is over it (#519: `bench frame`
/// passes repeatedly at a load average above 10).
const ROUNDS: usize = 5;

pub(super) fn best_round(mut round: impl FnMut() -> io::Result<Op>) -> io::Result<Op> {
    let mut best = round()?;
    for _ in 1..ROUNDS {
        let next = round()?;
        if next.pct(95) < best.pct(95) {
            best = next;
        }
    }
    Ok(best)
}

/// The terminal's bytes, dropped.
struct Sink;

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// One view: the engine's loop for settling, and the measured frames on
/// a terminal that lives as long as the view.
struct Live {
    drive: Drive,
    terminal: Terminal<CrosstermBackend<io::BufWriter<Sink>>>,
    sent: Option<Discriminant<SetCursorStyle>>,
}

impl Live {
    fn open(root: &Path, file: &str) -> io::Result<Self> {
        let mut editor = Editor::new_in(Buffer::from_text(""), root.to_path_buf());
        editor.set_state_dir(None);
        let mut drive = Drive::new(editor, COLUMNS, ROWS)?;
        drive
            .editor_mut()
            .request_open(root.join(file), OpenIntent::Switch { readonly: false });
        drive.settle(SETTLE)?;
        drive.wait_until(SETTLE, |editor| editor.git().is_some())?;
        let terminal = Terminal::with_options(
            CrosstermBackend::new(present::output(Sink)),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, COLUMNS, ROWS)),
            },
        )?;
        Ok(Self {
            drive,
            terminal,
            sent: None,
        })
    }

    /// Each key settles before the next: Enter on the log needs its rows.
    fn keys(&mut self, text: &str) -> io::Result<()> {
        for c in text.chars() {
            let key = match c {
                '\r' => Key::Enter,
                '\u{17}' => Key::CtrlW,
                c => Key::Char(c),
            };
            self.drive.key(key)?;
            self.drive.settle(SETTLE)?;
        }
        Ok(())
    }

    fn frame(&mut self) -> io::Result<()> {
        let session = &mut self.drive.session;
        present::present(
            &mut self.terminal,
            SetCursorStyle::SteadyBlock,
            &mut self.sent,
            self.drive.host.take_repaint(),
            |frame| session.draw(frame, false),
        )
    }

    /// The unchanged frame, after two to fill both of ratatui's buffers.
    fn steady(&mut self, name: &'static str) -> io::Result<Op> {
        self.frame()?;
        self.frame()?;
        best_round(|| {
            let mut op = Op::new(name);
            for _ in 0..frames() {
                op.try_time(|| self.frame())?;
            }
            Ok(op)
        })
    }
}

fn git(root: &Path, args: &[&str]) -> io::Result<()> {
    let mut all = vec![
        "-c",
        "user.name=Bench",
        "-c",
        "user.email=bench@example.invalid",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend_from_slice(args);
    super::git::git(root, &all, None)
}

/// Ten thousand lines of prose, about 120 cells each.
fn prose() -> String {
    let mut text = String::new();
    for n in 0..10_000 {
        text.push_str(&format!(
            "Paragraph {n} says what the editor does, in plain words that run on past the middle of a wide terminal row.\n"
        ));
    }
    text
}

/// The repository: a screen of commits, then a staged and an unstaged
/// change.
fn repository(fixture: &Fixture) -> io::Result<()> {
    let root = &fixture.dir;
    std::fs::create_dir_all(root.join("src"))?;
    git(root, &["init", "-q", "-b", "main"])?;
    fixture.write("src/main.rs", &gen_source(10_000))?;
    fixture.write("notes.txt", &prose())?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-qm", "base: the generated tree"])?;
    for n in 1..=4 {
        fixture.write(&format!("src/part_{n}.rs"), &gen_source(40 * n))?;
        git(root, &["add", "."])?;
        git(
            root,
            &["commit", "-qm", &format!("part {n}: one more module")],
        )?;
    }
    for n in 0..60 {
        let subject = format!("history {n}: a commit with a subject of ordinary length");
        git(root, &["commit", "-q", "--allow-empty", "-m", &subject])?;
    }
    fixture.write("src/part_1.rs", &gen_source(41))?;
    git(root, &["add", "src/part_1.rs"])?;
    fixture.write("src/part_2.rs", &gen_source(79))?;
    Ok(())
}

/// A scenario that measured some other screen would report a lie.
fn shows(live: &Live, name: &str, shown: impl Fn(&Editor) -> bool) -> io::Result<()> {
    if shown(live.drive.editor()) {
        Ok(())
    } else {
        // What the editor holds when the view is missing, so a recurrence says whether the
        // surface never opened, was still loading or failed (#989).
        let editor = live.drive.editor();
        let surface = match editor.surface() {
            Some(Surface::CommitLog { rows, .. }) => format!("a log of {} rows", rows.len()),
            Some(_) => "another surface".to_owned(),
            None => "no surface".to_owned(),
        };
        let text: String = editor.buf().text().to_string().chars().take(80).collect();
        Err(io::Error::other(format!(
            "the {name} view did not open: {surface}, log loading: {}, pending: {}, text {text:?}, message {:?}",
            editor.log_loading(),
            live.drive.session.pending(),
            editor.message(),
        )))
    }
}

pub(super) fn run() -> io::Result<()> {
    let fixture = Fixture::new("frame")?;
    repository(&fixture)?;
    let root = fixture.dir.clone();
    let mut ops = Vec::new();

    let mut live = Live::open(&root, "src/main.rs")?;
    live.keys(":5000\r")?;
    ops.push(live.steady("file")?);
    live.keys("O")?;
    let insert = best_round(|| {
        let mut insert = Op::new("file_insert");
        for i in 0..frames() {
            let c = (b'a' + (i % 26) as u8) as char;
            insert.try_time(|| {
                let outputs = Delivery::ReducerOnly
                    .apply(live.drive.editor_mut(), Request::key(Key::Char(c)).into())?;
                live.drive.host.apply(outputs)?;
                live.drive.drain()?;
                live.frame()
            })?;
        }
        Ok(insert)
    })?;
    ops.push(insert);
    live.drive.key(Key::Esc)?;
    // Ctrl-W v: the Space w menu went with #471, and this scenario was not run since.
    live.keys("u\u{17}v")?;
    shows(&live, "split", |editor| editor.panes().len() == 2)?;
    ops.push(live.steady("split")?);

    type View = (
        &'static str,
        &'static str,
        &'static str,
        fn(&Editor) -> bool,
    );
    let views: [View; 8] = [
        ("prose", "notes.txt", "", |_| true),
        ("help", "src/main.rs", " ?", |editor| {
            editor.help_page(editor.current()).is_some()
        }),
        ("status", "src/main.rs", " gg", |editor| {
            matches!(editor.surface(), Some(Surface::Status { .. }))
        }),
        (
            "log",
            "src/main.rs",
            " gl",
            |editor| matches!(editor.surface(), Some(Surface::CommitLog { rows, .. }) if rows.len() > 60),
        ),
        ("commit_files", "src/main.rs", " gl\r", |editor| {
            matches!(editor.surface(), Some(Surface::ChangedFiles { .. }))
        }),
        ("blame", "src/main.rs", " gB", |editor| {
            editor.blame_gutter_for(editor.current()).is_some()
        }),
        ("folder", "src/main.rs", " e", |editor| {
            editor
                .doc(editor.current())
                .directory_metadata_ref()
                .is_some()
        }),
        ("finder", "src/main.rs", " f", |editor| {
            editor
                .picker()
                .is_some_and(|glue| glue.picker.kind == strop_picker::Kind::Files)
        }),
    ];
    for (name, file, keys, shown) in views {
        let mut live = Live::open(&root, file)?;
        live.keys(keys)?;
        shows(&live, name, shown)?;
        ops.push(live.steady(name)?);
    }

    println!("frame (steady frames through the presenter, {COLUMNS}x{ROWS})");
    for op in &ops {
        op.report();
    }
    for (name, budget) in [("file", FILE), ("file_insert", FILE_INSERT), ("log", LOG)] {
        if let Some(op) = ops.iter().find(|op| op.name == name) {
            p95_within(op, budget)?;
        }
    }
    Ok(())
}
