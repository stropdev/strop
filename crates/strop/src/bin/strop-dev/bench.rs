//! The perf gate (0025): `strop-dev bench [scenario|all]`.
//!
//! Deterministic synthetic data, the production `feed` + render path,
//! `Instant` timing, percentile report. No network, no bench framework.
//! Most scenarios are measurement, not assertion — wall clock varies by
//! machine; they are the surface any perf claim re-runs and diffs. The
//! budgeted scenarios fail past their budgets: `find` and `search`
//! (0093 §7), `symbols` (0099 §7), and from the
//! measured-performance plan (2026-11-28) the in-buffer search of
//! `nav_100k`, `search_500mb` and `search_pathological` (D4), the open
//! peak of `open_100mb` (D7), `indent` (D2), `status` (D6), `hunks`
//! (#315), and `frame` and `input_frame` (D3). Local release
//! qualification runs those. The frame budgets are on the 95th percentile;
//! every scenario prints p50, p95, p99 and max. `bridge`, `paste` and
//! `cold_start` drive the shipped `strop` over `--ui-stdio` (#519), and
//! `STROP_BENCH_RECORD` / `STROP_BENCH_PREVIOUS` write and compare the
//! numbers against the previous release on the same host.
//!
//! Two scenario families:
//! - Buffer scenarios drive `Editor::feed` + `strop_server::frame_string`
//!   on in-memory text.
//! - Stress scenarios (picker streams, project replace, cancel/reopen,
//!   stale-worker drops) need the async services, so they generate
//!   deterministic fixtures in a tempdir and drive the SAME event loop
//!   the headless driver uses: one `Event` channel, the shared
//!   handlers, `async_pending` as the settle barrier — no competing
//!   editor loop, no sleeps for correctness.

mod cmdline;
mod completion;
mod felt;
mod find;
mod frame;
mod git;
mod hunks;
mod indent;
mod open_file;
mod search_500mb;
mod status;
mod symbols;

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::Buffer;

use crate::editor::events::{Event, EventSender, Request};
use crate::editor::frontend::HostOutputs;
use crate::editor::io::OpenIntent;
use crate::editor::Editor;
use strop_core::frontend_input::Key;
use strop_server::{Delivery, Session, Step, Turn, WaitError};

/// Settle budgets are backstops, not timing: a settle that outlives
/// them is a hung worker, surfaced as an error — never a sleep.
const SETTLE: Duration = Duration::from_secs(300);

/// Source-shaped line of ~80 bytes, deterministic.
fn gen_source(lines: usize) -> String {
    let mut s = String::with_capacity(lines * 82);
    for i in 0..lines {
        s.push_str(&format!(
            "fn work_{i:07}(x: i32) -> i32 {{ let v = x * {}; v + {} }} // pad\n",
            i % 97,
            i % 13
        ));
    }
    s
}

/// Every reported op's p50 and p95 in milliseconds, for the release record
/// and the comparison with the previous release (#519 e).
static RECORD: std::sync::Mutex<Vec<(String, f64, f64)>> = std::sync::Mutex::new(Vec::new());

fn record(op: &Op) {
    let Ok(mut all) = RECORD.lock() else { return };
    let seen = all
        .iter()
        .filter(|(name, ..)| name.split('#').next() == Some(op.name))
        .count();
    let name = if seen == 0 {
        op.name.to_string()
    } else {
        format!("{}#{}", op.name, seen + 1)
    };
    all.push((name, op.pct(50), op.pct(95)));
}

/// How much slower than the previous release, on this host, is over budget.
const RATIO: f64 = 1.5;

/// The input-to-frame budget (D3), on the 95th percentile.
const INPUT_FRAME: Duration = Duration::from_micros(1_500);
/// Below this a difference is noise, not a regression (ms).
const RATIO_FLOOR: f64 = 0.05;

/// `STROP_BENCH_RECORD=file` writes this run's numbers; `STROP_BENCH_PREVIOUS=file`
/// (the previous release's record from the same host) turns each into a
/// budget of `RATIO` times its p95. The previous run is measured, so the
/// budget moves with the host instead of being a fixed number of microseconds.
fn record_and_compare() -> io::Result<()> {
    let all = RECORD
        .lock()
        .map_err(|error| io::Error::other(format!("record poisoned: {error}")))?;
    if let Some(path) = std::env::var_os("STROP_BENCH_RECORD") {
        // One invocation per scenario: keep what the others recorded.
        let mut ops: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value["ops"].as_object().cloned())
            .unwrap_or_default();
        ops.extend(
            all.iter().map(|(name, p50, p95)| {
                (name.clone(), serde_json::json!({"p50": p50, "p95": p95}))
            }),
        );
        let body = serde_json::to_string_pretty(&serde_json::json!({ "ops": ops }))
            .map_err(io::Error::other)?;
        std::fs::write(path, body + "\n")?;
    }
    let Some(path) = std::env::var_os("STROP_BENCH_PREVIOUS").filter(|path| !path.is_empty())
    else {
        return Ok(());
    };
    let previous: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path)?).map_err(io::Error::other)?;
    let mut over = Vec::new();
    for (name, _, p95) in all.iter() {
        let Some(before) = previous["ops"][name.as_str()]["p95"].as_f64() else {
            continue;
        };
        let limit = (before * RATIO).max(before + RATIO_FLOOR);
        if *p95 > limit {
            over.push(format!(
                "{name} p95 {p95:.3} ms is over its {limit:.3} ms budget ({RATIO}x the previous release's {before:.3} ms)"
            ));
        }
    }
    if over.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(over.join("\n")))
    }
}

/// One measured op: name + collected samples.
struct Op {
    name: &'static str,
    samples: Vec<Duration>,
}

impl Op {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            samples: vec![],
        }
    }

    fn time(&mut self, f: impl FnOnce()) {
        let t0 = Instant::now();
        f();
        self.samples.push(t0.elapsed());
    }

    fn try_time(&mut self, f: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let t0 = Instant::now();
        f()?;
        self.samples.push(t0.elapsed());
        Ok(())
    }

    fn pct(&self, p: usize) -> f64 {
        let mut v: Vec<Duration> = self.samples.clone();
        v.sort();
        let idx = (p * v.len().saturating_sub(1)) / 100;
        v[idx].as_secs_f64() * 1000.0
    }

    fn report(&self) {
        record(self);
        println!(
            "  {:<14} n={:<4} p50={:>8.2} p95={:>8.2} p99={:>8.2} max={:>8.2} ms",
            self.name,
            self.samples.len(),
            self.pct(50),
            self.pct(95),
            self.pct(99),
            self.pct(100)
        );
    }
}

/// A deterministic fixture tree under a fresh tempdir; removed on drop.
/// Content is a pure function of the scenario — only the location is
/// per-run (pid), and a stale tree from a killed run is reclaimed.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("strop-bench-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    fn write(&self, name: &str, text: &str) -> io::Result<PathBuf> {
        let path = self.dir.join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // a leftover scratch directory is a temp-dir leak, not a measurement
        match std::fs::remove_dir_all(&self.dir) {
            Ok(()) | Err(_) => {}
        }
    }
}

/// The headless driver's loop (0006/0018) as a bench harness: one
/// `Event` channel via `connect_events`, the shared per-event
/// handlers, fairness-bounded turns, and `async_pending` as the settle
/// barrier. Stress scenarios measure the production engine/render
/// path, not a parallel reimplementation.
struct Drive {
    session: Session,
    terminal: Terminal<TestBackend>,
    sender: EventSender,
    /// A full repaint the engine asked for and no frame has honoured yet.
    repaint: bool,
}

impl Drive {
    fn new(mut editor: Editor, cols: u16, rows: u16) -> io::Result<Self> {
        // Fixture editors are built with their own cwd, not through the
        // CLI constructor. Install the same file picker without test-support.
        editor.set_picker_io(std::sync::Arc::new(strop_picker_io::LocalPickerIo));
        strop_server::git::install(&mut editor);
        editor.set_session_policy(crate::session::SessionPolicy::Disabled);
        let (session, sender) = Session::scripted_with_sender(editor, Delivery::ReducerOnly);
        let mut drive = Self {
            session,
            terminal: Terminal::new(TestBackend::new(cols, rows))?,
            sender,
            repaint: false,
        };
        drive.draw()?;
        Ok(drive)
    }

    fn editor(&self) -> &Editor {
        self.session.editor()
    }

    fn editor_mut(&mut self) -> &mut Editor {
        self.session.editor_mut()
    }

    /// One external event through the shared handler, then a
    /// fairness-bounded turn and a frame — the headless `input` step.
    fn input(&mut self, event: impl Into<Event>) -> io::Result<()> {
        let host = self.session.apply_event(event)?;
        self.note(host);
        self.drain()?;
        self.draw()
    }

    fn key(&mut self, key: Key) -> io::Result<()> {
        self.input(Request::key(key))
    }

    /// One fairness-bounded turn of queued events (EVENTS_PER_TURN /
    /// TURN_BUDGET, as the live loop and the headless drain apply them).
    fn drain(&mut self) -> io::Result<()> {
        loop {
            let Turn { step, host } = self.session.turn(Instant::now())?;
            self.repaint |= host.repaint;
            if step != Step::Applied {
                break;
            }
        }
        if let Some(host) = self.session.completion_wake()? {
            self.note(host);
        }
        Ok(())
    }

    fn note(&mut self, host: HostOutputs) {
        self.repaint |= host.repaint;
    }

    fn draw(&mut self) -> io::Result<()> {
        let host = self.session.host_outputs();
        self.repaint |= host.repaint;
        if !host.quit && self.session.editor().has_documents() {
            if std::mem::take(&mut self.repaint) {
                self.terminal.clear()?;
            }
            strop_server::paint(&mut self.terminal, |frame| self.session.draw(frame, false))?;
        }
        Ok(())
    }

    /// Pump until the editor reports no outstanding finite work — the
    /// headless `wait jobs` barrier.
    fn settle(&mut self, budget: Duration) -> io::Result<()> {
        self.wait_session(budget, |session| !session.pending())
    }

    /// [`Drive::wait_session`] on the editor's state alone.
    fn wait_until(&mut self, budget: Duration, done: impl Fn(&Editor) -> bool) -> io::Result<()> {
        self.wait_session(budget, |session| done(session.editor()))
    }

    /// Pump events, drawing between turns, until `done` observes the
    /// editor state or the budget runs out. Parking uses the channel's
    /// owner wake, never a poll sleep.
    fn wait_session(
        &mut self,
        budget: Duration,
        done: impl Fn(&Session) -> bool,
    ) -> io::Result<()> {
        let deadline = Instant::now().checked_add(budget).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "wait duration exceeds the clock range",
            )
        })?;
        loop {
            self.drain()?;
            self.draw()?;
            if done(&self.session) {
                return Ok(());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "editor jobs did not settle",
                ));
            }
            let retiring = self.session.editor().completion_retiring();
            let wait = if retiring {
                remaining.min(crate::editor::events::QUIESCENCE_POLL)
            } else {
                remaining
            };
            match self.session.wait(wait) {
                Ok(host) => self.note(host),
                Err(WaitError::Timeout) if retiring => {
                    if let Some(host) = self.session.completion_wake()? {
                        self.note(host);
                    }
                }
                Err(WaitError::Timeout) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "editor jobs did not settle",
                    ));
                }
                Err(WaitError::Failed(error)) => return Err(error),
                Err(WaitError::Disconnected) => {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "editor event channel disconnected",
                    ));
                }
            }
        }
    }
}

/// A picker stream that settled with a sticky error means the scenario
/// measured a failure path (rg missing, dead worker) — refuse to
/// report timings for it.
fn picker_settled_ok(drive: &Drive) -> io::Result<()> {
    match drive
        .editor()
        .picker()
        .and_then(|g| g.picker.error.as_ref())
    {
        Some(error) => Err(io::Error::other(format!("picker stream failed: {error}"))),
        None => Ok(()),
    }
}

/// One buffer-size scenario: open, a 100-keystroke insert session at the
/// middle line, 10× dd, 10× u.
fn bench_buffer(lines: usize, label: &str) {
    let text = gen_source(lines);
    let mut open = Op::new("open");
    let mut session = Op::new("insert_100");
    let mut dd = Op::new("dd");
    let mut undo = Op::new("u");
    for _ in 0..3 {
        let t0 = Instant::now();
        let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&text));
        open.samples.push(t0.elapsed());
        e.feed_text(&format!(":{}\r", lines / 2));
        session.time(|| {
            e.feed_text("i");
            e.feed_text(&"x".repeat(100));
            e.feed(Key::Esc);
        });
        for _ in 0..10 {
            dd.time(|| e.feed_text("dd"));
        }
        for _ in 0..10 {
            undo.time(|| e.feed_text("u"));
        }
    }
    println!("{label} ({lines} lines, {:.1} MB)", text.len() as f64 / 1e6);
    open.report();
    session.report();
    dd.report();
    undo.report();
}

/// The worst-case `/needle` (only on the last line, lower case so
/// smartcase folds) on 6.4 MB (plan 2026-11-28 D4).
const NAV_SEARCH: Duration = Duration::from_millis(20);

/// 100k-line navigation: G, gg, 500j, and a worst-case search (needle
/// only on the last line). The search carries a budget.
fn bench_nav_100k() -> io::Result<()> {
    let mut text = gen_source(100_000);
    text.push_str("needle_zzz\n");
    let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&text));
    let mut g = Op::new("G");
    let mut gg = Op::new("gg");
    let mut j500 = Op::new("500j");
    let mut search = Op::new("/needle");
    for _ in 0..3 {
        g.time(|| e.feed_text("G"));
        gg.time(|| e.feed_text("gg"));
        j500.time(|| e.feed_text("500j"));
        search.time(|| e.feed_text("/needle_zzz\r"));
    }
    println!("nav_100k (100001 lines, {:.1} MB)", text.len() as f64 / 1e6);
    g.report();
    gg.report();
    j500.report();
    search.report();
    find::within(&search, NAV_SEARCH)
}

/// 1k cursors: `gb` takes the next `foo` 999 times, then one cascaded insert.
fn bench_cursors_1k() {
    let lines: String = (0..1200).map(|i| format!("foo work_{i}\n")).collect();
    let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&lines));
    let mut add = Op::new("add_cursor");
    for _ in 0..999 {
        add.time(|| e.feed_text("gb"));
    }
    let mut edit = Op::new("cascade_iZ");
    edit.time(|| {
        e.feed_text("i");
        e.feed_text("Z");
        e.feed(Key::Esc);
    });
    println!("cursors_1k (1200 lines)");
    add.report();
    edit.report();
}

/// Input-to-frame: 500 insert-mode keystrokes, each followed by a full
/// 160×50 frame render. The user-perceived latency number, budgeted at
/// the 95th percentile (D3, #519).
fn bench_input_frame() -> io::Result<()> {
    let text = gen_source(10_000);
    let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&text));
    e.feed_text(":5000\r");
    e.feed_text("i");
    let frame = frame::best_round(|| {
        let mut frame = Op::new("key+frame");
        for i in 0..500 {
            let c = (b'a' + (i % 26) as u8) as char;
            frame.time(|| {
                e.feed(Key::Char(c));
                consume(strop_server::frame_string(&mut e, 160, 50));
            });
        }
        Ok(frame)
    })?;
    e.feed(Key::Esc);
    println!("input_frame (10k lines, 160x50)");
    frame.report();
    frame::p95_within(&frame, INPUT_FRAME)
}

/// Exactly 1 MiB, one line, no newline: source-shaped words with a
/// single MARKZ sentinel at ~90% for the worst-case find.
/// `STROP_BENCH_SMOKE` (tests/bench_smoke.rs) checks that a scenario runs, not
/// that it scales: fixtures shrink to `small`.
pub(crate) fn scaled(full: usize, small: usize) -> usize {
    if std::env::var_os("STROP_BENCH_SMOKE").is_some() {
        small
    } else {
        full
    }
}

fn gen_long_line() -> String {
    const MIB: usize = 1_048_576;
    let mut text = String::with_capacity(MIB + 64);
    let mut i = 0;
    while text.len() < scaled(900_000, 20_000) {
        text.push_str(&format!(
            "let value_{i:07} = compute(input_{:02}); ",
            i % 89
        ));
        i += 1;
    }
    text.push_str("MARKZ ");
    while text.len() < MIB {
        text.push_str(&format!("tail_{i:07} = v + {:02}; ", i % 31));
        i += 1;
    }
    text.truncate(MIB);
    text
}

/// A 1 MiB single-line buffer: end/home motions, a worst-case char
/// find, word motion, and a frame rendered with the cursor at the far
/// end of the line (the horizontal-trim stress).
fn bench_line_1mb() {
    let text = gen_long_line();
    let mut open = Op::new("open");
    let mut end = Op::new("$");
    let mut frame = Op::new("frame_end");
    let mut home = Op::new("0");
    let mut find = Op::new("fZ");
    let mut words = Op::new("500w");
    for _ in 0..3 {
        let t0 = Instant::now();
        let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&text));
        open.samples.push(t0.elapsed());
        end.time(|| e.feed_text("$"));
        frame.time(|| {
            consume(strop_server::frame_string(&mut e, 120, 40));
        });
        home.time(|| e.feed_text("0"));
        find.time(|| e.feed_text("fZ"));
        words.time(|| e.feed_text("500w"));
    }
    println!("line_1mb (1 line, {:.1} MB)", text.len() as f64 / 1e6);
    open.report();
    end.report();
    frame.report();
    home.report();
    find.report();
    words.report();
}

/// 100k-result picker stream: one grep request over a generated tree,
/// settled through the real event loop, then a frame with the full
/// result list loaded.
fn bench_picker_100k() -> io::Result<()> {
    let fixture = Fixture::new("picker-100k")?;
    // 200 files x 500 hits = 100k streamed items.
    for f in 0..200 {
        let mut text = String::with_capacity(500 * 64);
        for i in 0..500 {
            text.push_str(&format!(
                "let needle_hit_{f:03}_{i:03} = compute(x); // padding pad\n"
            ));
        }
        fixture.write(&format!("src_{f:03}.txt"), &text)?;
    }
    let mut drive = Drive::new(
        Editor::new_in(Buffer::from_text(""), fixture.dir.clone()),
        120,
        40,
    )?;
    let mut stream = Op::new("stream+settle");
    let mut frame = Op::new("frame_full");
    for _ in 0..3 {
        drive
            .editor_mut()
            .open_picker(strop_picker::Listing::Search);
        stream.try_time(|| {
            drive.input(Request::Input(strop_core::frontend_input::Input::Paste(
                "needle_hit_".into(),
            )))?;
            drive.settle(SETTLE)
        })?;
        picker_settled_ok(&drive)?;
        frame.try_time(|| drive.draw())?;
        drive.editor_mut().close_picker();
    }
    println!("picker_100k (200 files x 500 hits)");
    stream.report();
    frame.report();
    Ok(())
}

/// Measure the actual Search -> Review -> Apply -> Save cutover separately.
/// Repeated fresh editor instances include cold source loading; on-disk
/// witnesses prevent reporting a fast refusal/no-op as successful replacement.
fn bench_replace_project() -> io::Result<()> {
    let files = scaled(300, 10);
    const HITS: usize = 50;
    let runs = scaled(8, 1);
    let fixture = Fixture::new("replace-project")?;
    let mut search = Op::new("search+settle");
    let mut review = Op::new("review+settle");
    let mut apply = Op::new("apply+frame");
    let mut save = Op::new("save+settle");
    let mut retire = Op::new("retire");
    for _ in 0..runs {
        for f in 0..files {
            let mut text = String::with_capacity(HITS * 64);
            for i in 0..HITS {
                text.push_str(&format!(
                    "// needle_todo {f:03}/{i:03} padding padding padding\n"
                ));
            }
            fixture.write(&format!("mod_{f:03}.txt"), &text)?;
        }
        let mut drive = Drive::new(
            Editor::new_in(Buffer::from_text(""), fixture.dir.clone()),
            120,
            40,
        )?;
        drive.editor_mut().open_search(true);
        search.try_time(|| {
            drive.input(Request::Input(strop_core::frontend_input::Input::Paste(
                "needle_todo".into(),
            )))?;
            drive.settle(SETTLE)
        })?;
        picker_settled_ok(&drive)?;
        review.try_time(|| {
            drive.key(Key::Tab)?;
            drive.input(Request::Input(strop_core::frontend_input::Input::Paste(
                "fixed_done".into(),
            )))?;
            drive.key(Key::Enter)?;
            drive.settle(SETTLE)
        })?;
        apply.try_time(|| drive.key(Key::Enter))?;
        save.try_time(|| drive.settle(SETTLE))?;
        for f in 0..files {
            let text = std::fs::read_to_string(fixture.dir.join(format!("mod_{f:03}.txt")))?;
            if text.matches("fixed_done").count() != HITS || text.contains("needle_todo") {
                return Err(io::Error::other(format!(
                    "replacement/save did not reach mod_{f:03}.txt"
                )));
            }
        }
        retire.time(|| drop(drive));
    }
    println!("replace_project ({files} files x {HITS} hits; {runs} fresh runs)");
    search.report();
    review.report();
    apply.report();
    save.report();
    retire.report();
    Ok(())
}

/// Repeated cancel/reopen of a large file: start a load, supersede it
/// before it lands (the real impatience path — `request_target`
/// cancels the pending navigation and its late completion is dropped),
/// then settle the replacement. A plain worker open per iteration is
/// the reference.
fn bench_reopen_cancel() -> io::Result<()> {
    let fixture = Fixture::new("reopen-cancel")?;
    for i in 0..3 {
        for side in ["cancelled", "opened", "plain"] {
            fixture.write(&format!("big_{i}_{side}.txt"), &gen_source(100_000))?;
        }
    }
    let mut drive = Drive::new(
        Editor::new_in(Buffer::from_text(""), fixture.dir.clone()),
        120,
        40,
    )?;
    let mut cancel = Op::new("cancel+open");
    let mut open = Op::new("open");
    for i in 0..3 {
        drive.editor_mut().request_open(
            fixture.dir.join(format!("big_{i}_cancelled.txt")),
            OpenIntent::Switch { readonly: false },
        );
        cancel.try_time(|| {
            drive.editor_mut().request_open(
                fixture.dir.join(format!("big_{i}_opened.txt")),
                OpenIntent::Switch { readonly: false },
            );
            drive.settle(SETTLE)
        })?;
        open.try_time(|| {
            drive.editor_mut().request_open(
                fixture.dir.join(format!("big_{i}_plain.txt")),
                OpenIntent::Switch { readonly: false },
            );
            drive.settle(SETTLE)
        })?;
    }
    println!("reopen_cancel (8 MB file, cancel mid-load + reopen)");
    cancel.report();
    open.report();
    Ok(())
}

/// Dropping a large worker result while newer work is active: prime a
/// 50k-item stream, then edit the query — every keystroke revokes the
/// in-flight stream, its queued batches drain through ticket rejection
/// (never the model), and the replacement stream delivers underneath.
fn bench_drop_stale() -> io::Result<()> {
    let fixture = Fixture::new("drop-stale")?;
    // 50k alpha + 50k beta hits interleaved across 200 files.
    for f in 0..200 {
        let mut text = String::with_capacity(500 * 64);
        for i in 0..500 {
            let side = if (f + i) % 2 == 0 { "alpha" } else { "beta" };
            text.push_str(&format!(
                "needle_{side} hit {f:03}/{i:03} padding padding\n"
            ));
        }
        fixture.write(&format!("mix_{f:03}.txt"), &text)?;
    }
    let mut drive = Drive::new(
        Editor::new_in(Buffer::from_text(""), fixture.dir.clone()),
        120,
        40,
    )?;
    let mut prime = Op::new("prime_10k");
    let mut supersede = Op::new("supersede+settle");
    for _ in 0..3 {
        drive
            .editor_mut()
            .open_picker(strop_picker::Listing::Search);
        prime.try_time(|| {
            drive.input(Request::Input(strop_core::frontend_input::Input::Paste(
                "needle_alpha".into(),
            )))?;
            // Consume until 10k items have landed; the rest of the 50k
            // is still in flight — that tail is what gets dropped.
            drive.wait_until(SETTLE, |e| {
                e.picker()
                    .is_none_or(|g| !g.picker.streaming || g.picker.items.len() >= 10_000)
            })
        })?;
        picker_settled_ok(&drive)?;
        supersede.try_time(|| {
            // "needle_alpha" → "needle_" (one revoke+respawn per
            // keystroke) → "needle_beta"; the alpha backlog drains
            // through ticket rejection while the beta stream delivers.
            for _ in 0..5 {
                drive.key(Key::Backspace)?;
            }
            drive.input(Request::Input(strop_core::frontend_input::Input::Paste(
                "beta".into(),
            )))?;
            drive.settle(SETTLE)
        })?;
        picker_settled_ok(&drive)?;
        drive.editor_mut().close_picker();
    }
    println!("drop_stale (50k-item stream revoked mid-flight)");
    prime.report();
    supersede.report();
    Ok(())
}

pub fn run(which: &str) -> io::Result<()> {
    let ran = run_scenarios(which);
    let compared = record_and_compare();
    match (ran, compared) {
        (Ok(()), compared) => compared,
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(slower)) => Err(io::Error::other(format!("{error}\n{slower}"))),
    }
}

fn run_scenarios(which: &str) -> io::Result<()> {
    let all = which == "all";
    if all || which.starts_with("buffer_") {
        for (lines, label) in [
            (12_500, "buffer_1mb"),
            (125_000, "buffer_10mb"),
            (1_250_000, "buffer_100mb"),
        ] {
            if all || which == label {
                bench_buffer(lines, label);
            }
        }
    }
    if all || which == "nav_100k" {
        bench_nav_100k()?;
    }
    if all || which == "open_100mb" {
        open_file::run()?;
    }
    if all || which == "search_500mb" {
        search_500mb::run()?;
    }
    if all || which == "search_pathological" {
        search_500mb::pathological()?;
    }
    if all || which == "cursors_1k" {
        bench_cursors_1k();
    }
    if all || which == "input_frame" {
        bench_input_frame()?;
    }
    if all || which == "frame" {
        frame::run()?;
    }
    if all || which == "picker_100k" {
        bench_picker_100k()?;
    }
    if all || which == "line_1mb" {
        bench_line_1mb();
    }
    if all || which == "replace_project" {
        bench_replace_project()?;
    }
    if all || which == "reopen_cancel" {
        bench_reopen_cancel()?;
    }
    if all || which == "drop_stale" {
        bench_drop_stale()?;
    }
    if all || which == "find" {
        find::finder()?;
    }
    if all || which == "search" {
        find::search()?;
    }
    if all || which == "symbols" {
        symbols::run()?;
    }
    if all || which == "indent" {
        indent::run()?;
    }
    if all || which == "status" {
        status::run()?;
    }
    if all || which == "hunks" {
        hunks::run()?;
    }
    // The shipped binary over --ui-stdio (#519). The first two fail on 0.81.0
    // until #436 and #435 land; they are reported, not skipped.
    let mut felt = Vec::new();
    for (name, scenario) in [
        ("bridge", felt::bridge as fn() -> io::Result<()>),
        ("paste", felt::paste),
        ("cold_start", felt::cold_start),
    ] {
        if all || which == name {
            if let Err(error) = scenario() {
                felt.push(error);
            }
        }
    }
    if all || which == "completion" {
        completion::run()?;
    }
    if all || which == "cmdline" {
        cmdline::run();
    }
    match felt.len() {
        0 => Ok(()),
        _ => Err(io::Error::other(
            felt.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )),
    }
}

/// A frame built only to be timed: the value is kept from being optimised away,
/// and a failed frame is as good as a built one for the measurement.
pub(crate) fn consume<T, E>(frame: Result<T, E>) {
    match frame {
        Ok(frame) => {
            std::hint::black_box(frame);
        }
        Err(error) => {
            std::hint::black_box(error);
        }
    }
}
