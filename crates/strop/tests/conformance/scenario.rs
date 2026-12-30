//! One scenario is a headless script plus expectations (#486). `strop headless`
//! runs it and is the oracle: its cells, cursor and text at each `frame` line are
//! what the bridge and the terminal must paint for the same inputs.
//!
//! `scenarios/<name>.strop` is an ordinary headless script, so it also runs under
//! `strop headless` on its own. Lines that start with `#! ` set the case up and
//! state what it expects; any other `#` line is a comment.
//!
//! - `#! file PATH JSON_STRING` writes a file into the project directory first.
//! - `#! staged` puts those files in the index of a new Git repository.
//! - `#! conflict PATH` merges two edits of that file, leaving a real unmerged index.
//! - `#! open PATH` is the file the editor starts on.
//! - `#! completion-server` runs the Rust member fixture in the driver's own XDG config.
//! - `#! expect JSON_STRING` must appear in the text of the last `frame`.
//! - `#! expect-frame JSON_STRING` checks the preceding `frame` before replaying it live.
//! - `#! expect-terminal JSON_STRING` and `#! expect-no-terminal JSON_STRING` do
//!   the same for the build with and without the embedded terminal, respectively.
//! - `#! reply JSON_STRING` is what a client answers when the editor reads its clipboard.
//! - `#! clipboard JSON_STRING` is the last text the editor asks the host to copy:
//!   checked on the bridge and the terminal (headless has no host clipboard).
//! - `#! generate PATH zalgo COLUMNS ROWS MARKS` writes a ROWS-line file of COLUMNS
//!   clusters, each a letter with MARKS combining marks that differ from cell to cell.
//! - `#! wide-cells-share-background`: in the bridge's cells, the cell a wide glyph
//!   covers has the glyph's background (the terminal never sees that cell).
//! - `#! cursor-style SHAPE` (block, bar, underline) is the last shape the host was told.
//! - `#! mouse-capture off` is whether the host was last told to stop reporting the mouse.
//! - `#! bridge-only` : only the bridge runs it, against the `#! expect` text (the
//!   comment says why: the headless frame cannot show it).
//! - `#! text-only`: compare row text, not cells or cursor (the headless log omits a
//!   terminal pane's cells and cursor, as the tape does for private content).
//! - `#! size COLUMNS ROWS`: with `bridge-only`, the grid size the awaited frame has.
//! - `#! exits` means the script ends by quitting: the exit status is checked too.
//! - `#! gap DRIVER ISSUE WHY` lists a known difference: that driver must still
//!   fail this scenario, and the test fails once it passes, so the gap is closed on purpose.
//!
//! The directives a live driver replays are `keys`, `key`, `input`, `paste`,
//! `resize` and `frame` (a checkpoint that compares; headless waits for the analysis worker
//! first, so its indent guides are the ones a live session settles on, #621). `settle` and `wait`
//! only matter to headless; the live drivers wait on what they must paint.

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use strop_bridge::Run;

pub const DRIVERS: [&str; 4] = ["headless", "bridge", "tui", "attached-pty"];

pub enum Op {
    /// One `strop_core::frontend_input::Input`, as JSON (the wire and the engine agree).
    Input(Value),
    Resize(u16, u16),
    /// Compare with the headless frame of this number (1-based).
    Frame(usize),
}

pub struct Gap {
    pub driver: String,
    pub issue: u32,
    pub why: String,
}

pub struct Scenario {
    pub name: String,
    script: String,
    pub files: Vec<(String, String)>,
    staged: bool,
    conflict: Option<String>,
    pub open: Option<String>,
    completion_server: bool,
    frame_expect: Vec<Vec<String>>,
    pub expect: Vec<String>,
    pub reply: Option<String>,
    pub clipboard: Option<String>,
    pub exits: bool,
    /// Only the bridge can run this (see the scenario's comment): it waits for the
    /// `#! expect` text instead of the headless frame, and the terminal skips it.
    pub bridge_only: bool,
    /// Compare the text only: the headless log leaves a terminal pane's cells and cursor out.
    pub text_only: bool,
    /// With `bridge-only`: the grid size the frame must have.
    pub size: Option<(u16, u16)>,
    pub generate: Vec<(String, usize, usize, usize)>,
    pub wide_cells_share_background: bool,
    pub cursor_style: Option<String>,
    pub mouse_capture_off: bool,
    pub gaps: Vec<Gap>,
    pub ops: Vec<Op>,
}

pub struct Project {
    temp: tempfile::TempDir,
    runs: std::cell::Cell<u32>,
}

/// One run's directories: the project to start in, and an environment of its own.
pub struct Dirs {
    pub base: PathBuf,
    pub work: PathBuf,
    pub env: PathBuf,
}
impl Dirs {
    pub fn home(&self) -> PathBuf {
        self.env.join("home")
    }
    /// The environment every driver starts with, so none differs from another.
    pub fn apply(&self, command: &mut Command) {
        command
            .current_dir(&self.work)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("SHELL", "/bin/sh")
            .env("HOME", self.home())
            .env("XDG_CONFIG_HOME", self.home().join("config"))
            .env("XDG_STATE_HOME", self.env.join("state"))
            .env("XDG_CACHE_HOME", self.env.join("cache"))
            .env("XDG_DATA_HOME", self.env.join("data"))
            .env("TERM", "xterm-256color");
    }
}

/// What one frame showed.
#[derive(Clone, Debug)]
pub struct Observed {
    /// One string per row, trailing blanks trimmed.
    pub rows: Vec<String>,
    /// The cells with their styles (headless and bridge only).
    pub cells: Vec<Vec<Run>>,
    pub cursor: Option<(u16, u16)>,
}

impl Observed {
    pub fn text(&self) -> String {
        self.rows.join("\n")
    }
}

pub fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance/scenarios")
}

pub fn names() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory())
        .expect("tests/conformance/scenarios")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "strop"))
        .map(|path| {
            path.file_stem()
                .unwrap()
                .to_string_lossy()
                .replace('-', "_")
        })
        .collect();
    names.sort();
    names
}

fn json_string(text: &str, name: &str) -> String {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{name}: {text}: {error}"))
}

#[path = "../fixtures/member_server.rs"]
mod member_server;

impl Scenario {
    pub fn load(ident: &str) -> Self {
        let path = directory().join(format!("{}.strop", ident.replace('_', "-")));
        let script =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Self::parse(ident, script)
    }

    pub fn parse(name: &str, script: String) -> Self {
        let mut me = Self {
            name: name.to_owned(),
            script: String::new(),
            files: Vec::new(),
            staged: false,
            conflict: None,
            open: None,
            completion_server: false,
            frame_expect: Vec::new(),
            expect: Vec::new(),
            reply: None,
            clipboard: None,
            exits: false,
            bridge_only: false,
            text_only: false,
            size: None,
            generate: Vec::new(),
            wide_cells_share_background: false,
            cursor_style: None,
            mouse_capture_off: false,
            gaps: Vec::new(),
            ops: Vec::new(),
        };
        for line in script.lines() {
            if let Some(rest) = line.strip_prefix("#! ") {
                let (word, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                match word {
                    "file" => {
                        let (path, json) = rest.split_once(' ').expect("#! file PATH JSON_STRING");
                        me.files.push((path.to_owned(), json_string(json, name)));
                    }
                    "staged" => me.staged = true,
                    "conflict" => me.conflict = Some(rest.trim().to_owned()),
                    "open" => me.open = Some(rest.trim().to_owned()),
                    "completion-server" => me.completion_server = true,
                    "expect" => me.expect.push(json_string(rest, name)),
                    "expect-frame" => me
                        .frame_expect
                        .last_mut()
                        .expect("#! expect-frame must follow a frame")
                        .push(json_string(rest, name)),
                    "reply" => me.reply = Some(json_string(rest, name)),
                    "clipboard" => me.clipboard = Some(json_string(rest, name)),
                    "exits" => me.exits = true,
                    "bridge-only" => me.bridge_only = true,
                    "text-only" => me.text_only = true,
                    "size" => {
                        let n: Vec<u16> = rest
                            .split_whitespace()
                            .map(|n| n.parse().unwrap())
                            .collect();
                        me.size = Some((n[0], n[1]));
                    }
                    "wide-cells-share-background" => me.wide_cells_share_background = true,
                    "cursor-style" => me.cursor_style = Some(rest.trim().to_owned()),
                    "mouse-capture" => {
                        assert_eq!(rest.trim(), "off", "{name}: only `mouse-capture off`");
                        me.mouse_capture_off = true;
                    }
                    "generate" => {
                        let w: Vec<&str> = rest.split_whitespace().collect();
                        assert!(
                            w.len() == 5 && w[1] == "zalgo",
                            "{name}: #! generate PATH zalgo COLUMNS ROWS MARKS"
                        );
                        me.generate.push((
                            w[0].to_owned(),
                            w[2].parse().unwrap(),
                            w[3].parse().unwrap(),
                            w[4].parse().unwrap(),
                        ));
                    }
                    "gap" => {
                        let mut words = rest.splitn(3, ' ');
                        let driver = words.next().unwrap().to_owned();
                        assert!(
                            DRIVERS.contains(&driver.as_str()),
                            "{name}: gap driver {driver}"
                        );
                        let issue = words
                            .next()
                            .and_then(|n| n.parse().ok())
                            .expect("#! gap DRIVER ISSUE WHY");
                        me.gaps.push(Gap {
                            driver,
                            issue,
                            why: words.next().unwrap_or("").to_owned(),
                        });
                    }
                    other => panic!("{name}: unknown #! line {other}"),
                }
                continue;
            }
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            match word {
                "keys" => {
                    for key in strop_core::frontend_input::notation::parse(rest) {
                        let input = strop_core::frontend_input::Input::Key(key);
                        me.ops.push(Op::Input(serde_json::to_value(input).unwrap()));
                    }
                }
                "key" => me
                    .ops
                    .push(Op::Input(serde_json::json!({ "Key": json(rest, name) }))),
                "input" => me.ops.push(Op::Input(json(rest, name))),
                "paste" => me
                    .ops
                    .push(Op::Input(serde_json::json!({ "Paste": json(rest, name) }))),
                "resize" => {
                    let size: Vec<u16> = rest
                        .split_whitespace()
                        .map(|n| n.parse().unwrap())
                        .collect();
                    me.ops.push(Op::Resize(size[0], size[1]));
                }
                "frame" => {
                    me.frame_expect.push(Vec::new());
                    me.ops.push(Op::Frame(me.frame_expect.len()));
                }
                "settle" | "wait" | "state" | "text" => {}
                other => panic!("{name}: the live drivers cannot replay `{other}`"),
            }
        }
        assert!(
            !me.frame_expect.is_empty(),
            "{name}: a scenario needs a frame line"
        );
        me.script = script;
        me
    }

    pub fn gap(&self, driver: &str) -> Option<&Gap> {
        self.gaps.iter().find(|gap| gap.driver == driver)
    }

    /// The scenario's scratch space. Every run gets the same project path (the status
    /// line shows it) and its own home and state, so a run leaves nothing for the next.
    pub fn project(&self) -> Project {
        Project {
            temp: tempfile::tempdir().unwrap(),
            runs: std::cell::Cell::new(0),
        }
    }

    /// A pristine project directory for one run.
    pub fn fresh(&self, project: &Project) -> Dirs {
        let base = project.temp.path().canonicalize().unwrap();
        let run = project.runs.get();
        project.runs.set(run + 1);
        let work = base.join("work");
        let _ = fs::remove_dir_all(&work);
        fs::create_dir(&work).unwrap();
        let env = base.join(format!("run-{run}"));
        // The PTY harness uses $HOME/config; headless and the bridge use it too.
        for dir in ["home/config", "state", "cache", "data"] {
            fs::create_dir_all(env.join(dir)).unwrap();
        }
        if self.completion_server {
            member_server::install(&env.join("home/config"));
        }
        for (path, text) in &self.files {
            let at = work.join(path);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, text).unwrap();
        }
        for (path, columns, rows, marks) in &self.generate {
            let mut text = String::new();
            for row in 0..*rows {
                for column in 0..*columns {
                    text.push('z');
                    for mark in 0..*marks {
                        let offset = (row * 7 + column * 3 + mark) % 112;
                        text.push(char::from_u32(0x300 + offset as u32).unwrap());
                    }
                }
                text.push('\n');
            }
            fs::write(work.join(path), text).unwrap();
        }
        let dirs = Dirs { base, work, env };
        if self.staged || self.conflict.is_some() {
            let git = |args: &[&str], code| {
                let mut git = Command::new("git");
                dirs.apply(&mut git);
                let output = git
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .args([
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                    ])
                    .args(args)
                    .output()
                    .unwrap();
                assert_eq!(output.status.code(), Some(code), "git {args:?}: {output:?}");
            };
            git(&["init", "-q", "-b", "main"], 0);
            git(&["add", "."], 0);
            if let Some(path) = &self.conflict {
                let file = dirs.work.join(path);
                git(&["commit", "-qm", "base"], 0);
                git(&["checkout", "-qb", "side"], 0);
                fs::write(&file, "theirs\n").unwrap();
                git(&["commit", "-qam", "side"], 0);
                git(&["checkout", "-q", "main"], 0);
                fs::write(&file, "ours\n").unwrap();
                git(&["commit", "-qam", "main"], 0);
                git(&["merge", "--no-edit", "side"], 1);
                assert!(fs::read_to_string(file)
                    .unwrap()
                    .starts_with("<<<<<<< HEAD\n"));
            }
        }
        dirs
    }

    /// The headless script cut after its `number`th `frame` line.
    fn script_to(&self, number: usize) -> String {
        let mut frames = 0;
        let mut out = String::new();
        for line in self.script.lines() {
            out.push_str(line);
            out.push('\n');
            if line == "frame" {
                frames += 1;
                if frames == number {
                    break;
                }
            }
        }
        out
    }

    /// The oracle: what `strop headless` paints at every `frame` line, in order.
    pub fn oracle(&self, project: &Project) -> Result<Vec<Observed>, String> {
        (1..=self.frame_expect.len())
            .map(|number| self.headless(project, number))
            .collect()
    }

    fn headless(&self, project: &Project, number: usize) -> Result<Observed, String> {
        let dirs = self.fresh(project);
        let steps = dirs.base.join("steps.strop");
        fs::write(&steps, self.script_to(number)).unwrap();
        let log = dirs.env.join("headless.jsonl");
        let bin = std::env::var_os("STROP_BIN")
            .unwrap_or_else(|| std::ffi::OsString::from(env!("CARGO_BIN_EXE_strop")));
        let mut command = Command::new(bin);
        dirs.apply(&mut command);
        command.arg("headless").arg(&steps);
        if let Some(open) = &self.open {
            command.arg(open);
        }
        let mut flag = std::ffi::OsString::from("--frames=");
        flag.push(&log);
        command.arg(flag);
        let output = command.output().map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        if !output.status.success() {
            return Err(format!(
                "headless {}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let mut lines = stdout.lines();
        let mut rows = Vec::new();
        while let Some(line) = lines.next() {
            if let Some(size) = line.strip_prefix("─── frame ") {
                let height: usize = size.split('×').nth(1).unwrap().parse().unwrap();
                rows = lines
                    .by_ref()
                    .take(height)
                    .map(|row| row.trim_end().to_owned())
                    .collect();
            }
        }
        let mut cells = Vec::new();
        let mut cursor = None;
        for line in fs::read_to_string(&log).unwrap_or_default().lines() {
            let value: Value = serde_json::from_str(line).unwrap();
            if value.get("cells").is_some() {
                cells = serde_json::from_value(value["cells"].clone()).unwrap();
                cursor = serde_json::from_value(value["cursor"].clone()).unwrap();
            }
        }
        let frame = Observed {
            rows: rows.iter().map(|row: &String| untimed_text(row)).collect(),
            cells,
            cursor,
        };
        for needle in &self.frame_expect[number - 1] {
            if !frame.rows.iter().any(|row| row.contains(needle.as_str())) {
                return Err(format!(
                    "frame {number} lacks {needle:?}:\n{}",
                    frame.text()
                ));
            }
        }
        Ok(frame)
    }

    /// The text the scenario expects in its last frame, on every driver.
    pub fn check_expectations(&self, last: &Observed) -> Result<(), String> {
        let text = last.text();
        for needle in &self.expect {
            if !text.contains(needle.as_str()) {
                return Err(format!("the last frame lacks {needle:?}:\n{text}"));
            }
        }
        Ok(())
    }

    /// Text that shows the editor has loaded what it was opened on: input sent before
    /// that is dropped (the headless script cannot race it, a live driver can).
    pub fn ready_marker(&self) -> String {
        let first = self
            .open
            .as_ref()
            .and_then(|open| self.files.iter().find(|(path, _)| path == open))
            .and_then(|(_, text)| text.lines().next());
        let word: String = first
            .unwrap_or("")
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if word.len() >= 3 {
            word
        } else {
            "NORMAL".to_owned()
        }
    }

    /// Run a driver; a listed gap must keep failing, anything else must pass.
    pub fn conform(
        &self,
        driver: &str,
        run: impl FnOnce() -> Result<(), String> + std::panic::UnwindSafe,
    ) {
        let result = match std::panic::catch_unwind(run) {
            Ok(result) => result,
            Err(panic) => Err(panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_else(|| "panicked".into())),
        };
        match (self.gap(driver), result) {
            (None, Ok(())) => {}
            (None, Err(why)) => panic!("{} on {driver}: {why}", self.name),
            (Some(gap), Err(why)) => eprintln!(
                "{} on {driver}: listed gap #{} ({}): {}",
                self.name,
                gap.issue,
                gap.why,
                why.lines().next().unwrap_or("")
            ),
            (Some(gap), Ok(())) => panic!(
                "{} now passes on {driver}: close gap #{} ({}) by deleting its `#! gap` line",
                self.name, gap.issue, gap.why
            ),
        }
    }
}

fn json(text: &str, name: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{name}: {text}: {error}"))
}

/// The first row that differs, as a reviewer wants to see it.
/// A `[Shell Output]` heading without how long the command took: two runs of one command
/// need not agree on it, and only a slow one shows it. The rule fills the freed cells.
pub fn untimed<S: Clone>(mut row: Vec<(String, S)>) -> Vec<(String, S)> {
    let text: String = row.iter().map(|(glyph, _)| glyph.as_str()).collect();
    if !text.contains("[Shell Output]") {
        return row;
    }
    let find = |glyph: &str, end: usize| row[..end].iter().rposition(|(cell, _)| cell == glyph);
    let Some(dot) = find("·", row.len()) else {
        return row;
    };
    let Some(rule) = find("─", dot) else {
        return row;
    };
    let time: Vec<&str> = row[dot + 1..]
        .iter()
        .skip(1)
        .map(|(glyph, _)| glyph.as_str())
        .take_while(|glyph| *glyph != " ")
        .collect();
    let is_time = time
        .first()
        .is_some_and(|glyph| glyph.as_bytes()[0].is_ascii_digit())
        && time.last() == Some(&"s");
    if !is_time {
        return row;
    }
    let time = time.len();
    let timed: Vec<_> = row.drain(dot - 1..dot + 2 + time).collect();
    let filler = row[rule].clone();
    row.splice(rule..rule, timed.iter().map(|_| filler.clone()));
    row
}

/// [`untimed`] for a row's text.
pub fn untimed_text(row: &str) -> String {
    let cells = row.chars().map(|glyph| (glyph.to_string(), ())).collect();
    untimed(cells)
        .into_iter()
        .map(|(glyph, ())| glyph)
        .collect()
}

#[test]
fn a_slow_commands_heading_compares_equal_to_a_quick_ones() {
    let quick = "── [Shell Output] echo · x ─────────────── exit 0 ────";
    let slow = "── [Shell Output] echo · x ─────── exit 0 · 0.11s ────";
    assert_eq!(untimed_text(slow), quick);
    assert_eq!(untimed_text(quick), quick);
    assert_ne!(untimed_text(&slow.replace("exit 0", "exit 1")), quick);
    let other = "a · 0.11s ─ b";
    assert_eq!(untimed_text(other), other, "only the heading is relaxed");
}

pub fn first_row_difference(want: &[String], got: &[String]) -> String {
    for row in 0..want.len().max(got.len()) {
        let (w, g) = (want.get(row), got.get(row));
        if w != g {
            return format!("row {row}:\n  want: {:?}\n  got:  {:?}", w, g);
        }
    }
    "the rows agree".into()
}
