//! Tier 1 differential harness (0001 §5.10, 0006, 0095): the same key
//! sequence drives strop (headless) and nvim (`-u NONE -i NONE -n`) — the
//! Neovim of the Docker `test` image is the oracle (0095 §3); final text, cursor, mode, the unnamed register, the lifecycle
//! registers (`"0 "1 "2 "- "a "b`, plan 0092), 'modified', the window
//! tree with the current window (plan 0104) and the tab pages with the
//! current one (plan 0113) must agree.
//!
//! The corpus is these lists: `hand` (cases somebody once got wrong),
//! `critique` (the everyday sequences of plan 0091 §2), `keys` (what
//! plan 0095 added), `ex` (the commands), `cmdline` (the line's own keys,
//! plan 0110), `generated` (each operator × each motion or text object ×
//! count × Normal, Visual and dot-repeat), `windows` (plan 0104), `tabs`
//! (plan 0113) and `widths` (the indent detection RFC: a file indented by
//! two spaces that stores eight columns as a tab, under `shiftwidth=2
//! tabstop=8`).
//!
//! Deviations are bugs by doctrine (0001 pillar 1). Intended ones live
//! in `divergences::KNOWN` with a reason — the list is capped, and a
//! listed case that agrees again fails the run.
//!
//! One key follows Helix (AGENTS.md doctrine 1), so a corpus names it and
//! each side spells its own: `<mark>` is Neovim's `m` (set a mark) and
//! strop's `gm`. The mark cases keep diffing against Neovim instead of
//! joining the divergence list.
//!
//! Skips (with a notice) when nvim is absent; `STROP_REQUIRE_NVIM=1`
//! turns that skip into a failure — the docker gate installs nvim and
//! sets it, so CI always runs this. `DIFF_ONLY=substring` runs only the
//! cases whose name contains it.
//!
//! `DIFF_SAMPLE=N` (with `DIFF_SEED=S`, default 1) runs a seeded sample of N
//! of them; the packaged-binary check (`release-local.sh package`, #520)
//! repeats the same sample for a seed.

use std::io::Write;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

mod cmdline;
mod coverage;
mod critique;
mod divergences;
mod documented;
mod ex;
mod generated;
mod gq_reflow;
mod hand;
mod keys;
mod span_lowering;
mod sweep;
mod tabs;
mod widths;
mod windows;
mod wrap_motions;

/// A written case: name, initial buffer text, strop-token keys.
type Case = (&'static str, &'static str, &'static str);

/// The Neovim options a case runs under unless it says otherwise. Neovim
/// detects nothing, so strop pins these cases with `:tab-size 4` and
/// `:indent-style spaces`: spaces, indent width and tab width 4, whatever
/// the fixture's text shows.
pub const OPTIONS: &str = "shiftwidth=4 tabstop=4 expandtab";

/// One case as the runner sees it; generated cases own their strings.
/// `vim` is the `:set` line Neovim runs it under; strop reads the same
/// widths from the text (the indent detection RFC).
pub struct Run {
    pub name: String,
    pub text: String,
    pub keys: String,
    pub vim: &'static str,
}

/// The binary under test: `STROP_BIN` names a packaged one (`release-local.sh
/// package`, #520); otherwise the cargo-built debug binary.
fn strop_bin() -> std::path::PathBuf {
    std::env::var_os("STROP_BIN").map_or_else(
        || env!("CARGO_BIN_EXE_strop").into(),
        std::path::PathBuf::from,
    )
}

fn corpus() -> Vec<Run> {
    let written = |prefix: &str, cases: &[Case]| -> Vec<Run> {
        cases
            .iter()
            .map(|(name, text, keys)| Run {
                name: format!("{prefix}{name}"),
                text: (*text).to_owned(),
                keys: (*keys).to_owned(),
                vim: OPTIONS,
            })
            .collect()
    };
    let mut runs = written("", hand::CASES);
    runs.extend(critique::CASES.iter().map(|(name, keys)| Run {
        name: format!("critique/{name}"),
        text: critique::TEXT.to_owned(),
        keys: (*keys).to_owned(),
        vim: OPTIONS,
    }));
    runs.extend(written("keys/", keys::CASES));
    runs.extend(written("documented/", documented::CASES));
    runs.extend(written("ex/", ex::CASES));
    runs.extend(written("cmdline/", cmdline::CASES));
    runs.extend(generated::cases());
    runs.extend(windows::cases());
    runs.extend(tabs::cases());
    runs.extend(widths::cases());
    runs.extend(sweep::cases());
    runs
}

/// strop script tokens → raw bytes for nvim's feedkeys(). As in strop's
/// own notation, an unknown `<token>` is literal text.
fn keys_to_bytes(keys: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = keys;
    while let Some(c) = rest.chars().next() {
        if let Some((bytes, len)) = token(rest) {
            out.extend_from_slice(bytes);
            rest = &rest[len..];
            continue;
        }
        let mut buf = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A leading `<name>` token: its bytes and its length in the source.
/// Keys with no byte of their own are Neovim's internal key codes
/// (`K_SPECIAL`, what `"\<Left>"` evaluates to).
fn token(text: &str) -> Option<(&'static [u8], usize)> {
    const CONTROL: [[u8; 1]; 26] = {
        let mut bytes = [[0u8; 1]; 26];
        let mut at = 0;
        while at < 26 {
            bytes[at][0] = at as u8 + 1;
            at += 1;
        }
        bytes
    };
    let end = text.strip_prefix('<')?.find('>')?;
    let bytes: &[u8] = match &text[1..=end] {
        "cr" | "enter" => b"\r",
        "c-^" => b"\x1e",
        "esc" => b"\x1b",
        // Ctrl-H: a raw DEL byte is not Backspace to feedkeys()
        "bs" => b"\x08",
        "tab" => b"\t",
        "space" => b" ",
        "lt" => b"<",
        "gt" => b">",
        "left" => b"\x80kl",
        "right" => b"\x80kr",
        "up" => b"\x80ku",
        "down" => b"\x80kd",
        "home" => b"\x80kh",
        "end" => b"\x80@7",
        "delete" => b"\x80kD",
        "s-tab" => b"\x80kB",
        // the keys strop spells its own way (`strop_keys`)
        "mark" => b"m",
        "match" => b"%",
        control if control.len() == 3 && control.starts_with("c-") => {
            let key = control.as_bytes()[2];
            if !key.is_ascii_lowercase() {
                return None;
            }
            &CONTROL[usize::from(key - b'a')]
        }
        _ => return None,
    };
    Some((bytes, end + 2))
}

#[derive(PartialEq, Eq)]
struct State {
    text: String,
    line: usize,
    col: usize,
    mode: String,
    register: String,
    registers: std::collections::BTreeMap<String, String>,
    modified: bool,
    /// `[tree, current window]`, vim's `winlayout()` with window numbers.
    windows: String,
    /// `[[tree of each tab page], current tab page]`.
    tabs: String,
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "text={:?} cursor={}:{} mode={} register={:?} registers={:?} modified={} windows={} tabs={}",
            self.text,
            self.line,
            self.col,
            self.mode,
            self.register,
            self.registers,
            self.modified,
            self.windows,
            self.tabs
        )
    }
}

/// No real `$HOME`: both editors see only the case's own directory.
fn hermetic(command: &mut Command, dir: &std::path::Path) {
    command
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_DATA_HOME", dir.join("data"));
}

/// Neovim's answer, or why there is none (a hung or failed oracle).
fn nvim_state(text: &str, keys: &str, vim: &str, dir: &std::path::Path) -> Result<State, String> {
    let file = dir.join("fixture.txt");
    std::fs::write(&file, text).unwrap();
    std::fs::write(dir.join("keys.bin"), keys_to_bytes(keys)).unwrap();
    let driver = "call feedkeys(join(readfile('keys.bin', 'b'), \"\\n\"), 'xt')";
    let dump = "call writefile(getline(1,'$') + ['MOD:'.&modified, 'MODE:'.mode(), 'POS:'.line('.').':'.col('.'), 'REGS:'.json_encode({'0':getreg('0'),'1':getreg('1'),'2':getreg('2'),'-':getreg('-'),'a':getreg('a'),'b':getreg('b')}), 'REG:'.json_encode(getreg('\"')), 'WIN:'.json_encode([L(winlayout()), winnr()]), 'TAB:'.json_encode([map(range(1, tabpagenr('$')), 'L(winlayout(v:val))'), tabpagenr()])], 'dump.txt')";
    // the window tree with window numbers (each in its own tab page), as
    // strop's `layout` outline
    std::fs::write(
        dir.join("win.vim"),
        "function! L(l)\n  return a:l[0] ==# 'leaf' ? win_id2tabwin(a:l[1])[1] : [a:l[0], map(copy(a:l[1]), 'L(v:val)')]\nendfunction\n",
    )
    .unwrap();
    let mut command = Command::new("timeout");
    command
        .args(["10", "nvim", "--headless", "-u", "NONE", "-i", "NONE", "-n"])
        .args([
            "+set noswapfile",
            "+set splitbelow splitright",
            "+source win.vim",
        ])
        .arg(format!("+set {vim}"))
        .arg(format!("+{driver}"))
        .arg(format!("+{dump}"))
        .arg("+qa!")
        .arg("fixture.txt");
    hermetic(&mut command, dir);
    let out = command.output().expect("nvim runs");
    let dumped = std::fs::read_to_string(dir.join("dump.txt")).map_err(|error| {
        format!(
            "no dump ({error}; status {}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    // dump layout: text lines…, then "MOD:0|1", "MODE:m", "POS:L:C", the
    // JSON-encoded lifecycle registers, the unnamed register, the window
    // tree and the tab pages.
    let mut lines: Vec<&str> = dumped.lines().collect();
    let tabs = lines.pop().unwrap().strip_prefix("TAB:").unwrap();
    let tabs = serde_json::from_str::<serde_json::Value>(tabs)
        .unwrap()
        .to_string();
    let windows = lines.pop().unwrap().strip_prefix("WIN:").unwrap();
    let windows = serde_json::from_str::<serde_json::Value>(windows)
        .unwrap()
        .to_string();
    let register = lines.pop().unwrap().strip_prefix("REG:").unwrap();
    let register: String = serde_json::from_str(register).unwrap();
    let registers = lines.pop().unwrap().strip_prefix("REGS:").unwrap();
    let registers = serde_json::from_str(registers).unwrap();
    let pos = lines.pop().unwrap().trim_start_matches("POS:");
    let (line, col) = pos.split_once(':').unwrap();
    let mode = match lines.pop().unwrap().strip_prefix("MODE:").unwrap() {
        "n" => "NORMAL",
        "v" => "VISUAL",
        "V" => "V-LINE",
        "\u{16}" => "V-BLOCK",
        "i" => "INSERT",
        // a command line still open (strop's state says so too)
        "c" => "COMMAND",
        other => other,
    }
    .to_owned();
    let modified = lines.pop().unwrap().strip_prefix("MOD:").unwrap() == "1";
    Ok(State {
        text: lines.join("\n"),
        line: line.parse().unwrap(),
        col: col.parse().unwrap(),
        mode,
        register,
        registers,
        modified,
        windows,
        tabs,
    })
}

/// Neovim's 'fileformats' detection: every line of the file ends CRLF.
fn is_crlf(text: &str) -> bool {
    text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count()
}

/// A corpus key sequence as strop spells it: marks are set with `gm`.
fn strop_keys(keys: &str) -> String {
    keys.replace("<mark>", "gm")
}

fn strop_state(text: &str, keys: &str, vim: &str, dir: &std::path::Path) -> Result<State, String> {
    let keys = strop_keys(keys);
    let crlf = is_crlf(text);
    // Neovim detects nothing: pin strop's indent as `OPTIONS` states it.
    let pin = if vim == OPTIONS {
        "keys :tab-size 4<cr>:indent-style spaces<cr>\n"
    } else {
        ""
    };
    let file = dir.join("fixture.txt");
    std::fs::write(&file, text).unwrap();
    let script = dir.join("script.strop");
    // The state JSON carries no text: the `text` directive prints the buffer.
    writeln!(
        std::fs::File::create(&script).unwrap(),
        "resize 80 23
{pin}keys {keys}
settle 5000
state
text"
    )
    .unwrap();
    let mut command = Command::new(strop_bin());
    command.arg("headless").arg(&script).arg("fixture.txt");
    hermetic(&mut command, dir);
    let out = command.output().expect("strop runs");
    if !out.status.success() {
        // A partial run may already have printed `state` but not `text`.
        // It cannot be compared with the oracle.
        return Err(format!(
            "strop {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let json = stdout
        .lines()
        .find(|l| l.starts_with("─── state "))
        .ok_or_else(|| {
            format!(
                "no state line; stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })?;
    let v: serde_json::Value = serde_json::from_str(json.trim_start_matches("─── state ")).unwrap();
    let observed_text: String = serde_json::from_str(
        stdout
            .lines()
            .find_map(|l| l.strip_prefix("─── text "))
            .expect("no text line"),
    )
    .unwrap();
    // Neovim reads a CRLF file as 'fileformat' dos: its lines and
    // registers carry no `\r`. strop keeps the bytes; compare the lines.
    let lines = |text: &str| {
        if crlf {
            text.replace("\r\n", "\n")
        } else {
            text.to_owned()
        }
    };
    let registers: std::collections::BTreeMap<String, String> =
        serde_json::from_value(v["registers"].clone()).unwrap();
    Ok(State {
        text: {
            let text = lines(&observed_text);
            text.strip_suffix('\n').unwrap_or(&text).to_owned()
        },
        line: v["line"].as_u64().unwrap() as usize,
        col: v["col"].as_u64().unwrap() as usize,
        mode: v["mode"].as_str().unwrap().to_owned(),
        register: lines(v["register"].as_str().unwrap()),
        registers: registers
            .into_iter()
            .map(|(name, text)| (name, lines(&text)))
            .collect(),
        modified: v["dirty"].as_bool().unwrap(),
        windows: serde_json::json!([v["layout"], v["active_pane"].as_u64().unwrap() + 1])
            .to_string(),
        tabs: serde_json::json!([v["tabs"], v["active_tab"].as_u64().unwrap() + 1]).to_string(),
    })
}

fn have_nvim() -> bool {
    Command::new("nvim")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `Some(report)` when the two editors disagree on this case.
fn divergence(run: &Run, scratch: &std::path::Path) -> Option<String> {
    let dir = tempfile::tempdir_in(scratch).unwrap();
    let strop_dir = dir.path().join("strop");
    let nvim_dir = dir.path().join("nvim");
    std::fs::create_dir_all(&strop_dir).unwrap();
    std::fs::create_dir_all(&nvim_dir).unwrap();
    let nvim = nvim_state(&run.text, &run.keys, run.vim, &nvim_dir);
    let strop = strop_state(&run.text, &run.keys, run.vim, &strop_dir);
    if nvim.is_ok() && nvim == strop {
        return None;
    }
    let show = |state: &Result<State, String>| match state {
        Ok(state) => state.to_string(),
        Err(error) => format!("FAILED: {error}"),
    };
    Some(format!(
        "=== {} diverges\n  keys: {:?}\n  nvim:  {}\n  strop: {}",
        run.name,
        run.keys,
        show(&nvim),
        show(&strop)
    ))
}

/// `DIFF_SAMPLE=N`: keep N cases chosen by a splitmix64 shuffle seeded with
/// `DIFF_SEED`, in corpus order. Same seed and corpus, same cases.
fn sample(runs: Vec<Run>) -> Vec<Run> {
    let Some(count) = std::env::var("DIFF_SAMPLE")
        .ok()
        .map(|n| n.parse::<usize>().expect("DIFF_SAMPLE is a number"))
    else {
        return runs;
    };
    let mut state: u64 = std::env::var("DIFF_SEED")
        .ok()
        .map_or(1, |n| n.parse().expect("DIFF_SEED is a number"));
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut order: Vec<usize> = (0..runs.len()).collect();
    for i in (1..order.len()).rev() {
        let j = usize::try_from(next() % (i as u64 + 1)).unwrap_or(0);
        order.swap(i, j);
    }
    order.truncate(count);
    order.sort_unstable();
    let mut keep = order.into_iter().peekable();
    runs.into_iter()
        .enumerate()
        .filter(|(index, _)| {
            let take = keep.peek() == Some(index);
            if take {
                keep.next();
            }
            take
        })
        .map(|(_, run)| run)
        .collect()
}

/// Neovim's own words when `timeout` ends it.
const NVIM_KILLED: &str = "nvim:  FAILED: no dump";
/// Strop gave no state either: that report stands.
const STROP_FAILED: &str = "\n  strop: FAILED";
/// More cases than this without an answer is not a busy machine.
const MOST_UNANSWERED: usize = 64;

/// A case whose Neovim was killed at its deadline has no answer to compare: on
/// a busy machine a few of thousands starve. Each is asked once more, with no
/// other case running, and that report stands. Strop is never asked again.
fn ask_again(reports: &mut Vec<(usize, String)>, ask: impl Fn(usize) -> Option<String>) {
    let killed = |report: &str| {
        report.contains(NVIM_KILLED)
            && report.contains("Caught deadly signal 'SIGTERM'")
            && !report.contains(STROP_FAILED)
    };
    let unanswered = reports.iter().filter(|(_, report)| killed(report)).count();
    if unanswered == 0 || unanswered > MOST_UNANSWERED {
        return;
    }
    writeln!(
        std::io::stderr().lock(),
        "differential: nvim was killed at its deadline in {unanswered} cases; asking again"
    )
    .unwrap();
    *reports = std::mem::take(reports)
        .into_iter()
        .filter_map(|(index, report)| {
            if killed(&report) {
                ask(index).map(|report| (index, report))
            } else {
                Some((index, report))
            }
        })
        .collect();
}

#[test]
fn only_a_killed_nvim_is_asked_again() {
    let killed = "  nvim:  FAILED: no dump (x): Nvim: Caught deadly signal 'SIGTERM'\n  strop: c";
    let both_hung =
        "  nvim:  FAILED: no dump (x): Nvim: Caught deadly signal 'SIGTERM'\n  strop: FAILED: x";
    let first = |count: usize| -> Vec<(usize, String)> {
        let mut reports = vec![(0, "nvim:  a\n strop: b".to_owned()), (1, both_hung.into())];
        reports.extend((2..2 + count).map(|index| (index, killed.to_owned())));
        reports
    };
    // 2 agrees now, 3 disagrees, 4 is killed again
    let mut reports = first(3);
    ask_again(&mut reports, |index| match index {
        2 => None,
        3 => Some("nvim:  c\n strop: d".into()),
        4 => Some(killed.into()),
        _ => panic!("case {index} had an answer"),
    });
    let kept: Vec<usize> = reports.iter().map(|(index, _)| *index).collect();
    assert_eq!(kept, [0, 1, 3, 4]);
    assert_eq!(reports[2].1, "nvim:  c\n strop: d");
    // a broken oracle fails at once
    let mut reports = first(MOST_UNANSWERED + 1);
    ask_again(&mut reports, |index| panic!("asked {index}"));
    assert_eq!(reports.len(), MOST_UNANSWERED + 3);
}

#[test]
fn differential_vs_nvim() {
    if !have_nvim() {
        // The Docker gate installs nvim and sets STROP_REQUIRE_NVIM=1, so a
        // missing oracle there is a failure, never a quiet pass (0086 F3).
        assert!(
            std::env::var_os("STROP_REQUIRE_NVIM").as_deref() != Some(std::ffi::OsStr::new("1")),
            "differential: STROP_REQUIRE_NVIM=1 but nvim is not runnable"
        );
        // Straight to stderr: libtest captures eprintln!, which would hide it.
        writeln!(
            std::io::stderr().lock(),
            "differential: nvim not installed — skipped (set STROP_REQUIRE_NVIM=1 to require it)"
        )
        .unwrap();
        return;
    }
    let only = std::env::var("DIFF_ONLY").ok();
    let runs: Vec<Run> = corpus()
        .into_iter()
        .filter(|run| only.as_deref().is_none_or(|only| run.name.contains(only)))
        .collect();
    let sampled = std::env::var("DIFF_SAMPLE").is_ok();
    let runs = sample(runs);
    let mut names = std::collections::BTreeSet::new();
    for run in &runs {
        assert!(
            names.insert(run.name.as_str()),
            "duplicate case {}",
            run.name
        );
    }
    if only.is_none() && !sampled {
        assert!(
            runs.len() >= divergences::MINIMUM_CASES,
            "the corpus shrank to {} cases",
            runs.len()
        );
        assert_eq!(
            divergences::KNOWN.len(),
            divergences::MAXIMUM_KNOWN,
            "known divergences must match the cap: fix one before listing another"
        );
    }

    // The final :w observes buffer text, not disk durability. Compose puts
    // this corpus on tmpfs so thousands of fsyncs do not stall unrelated
    // cases on the same backing disk. Store and SSH tests use their usual FS.
    let scratch = std::env::var_os("STROP_DIFF_TMPDIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    // Each case starts real, multithreaded editors and waits for disk I/O.
    // Bound concurrent process pairs, not coverage or the hang deadlines.
    let next = AtomicUsize::new(0);
    let reports: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());
    let workers = std::env::var("STROP_DIFF_WORKERS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map_or(4, usize::from)
                .min(24)
        });
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(run) = runs.get(index) else {
                    return;
                };
                if let Some(report) = divergence(run, &scratch) {
                    reports.lock().unwrap().push((index, report));
                }
            });
        }
    });
    let mut reports = reports.into_inner().unwrap();
    ask_again(&mut reports, |index| divergence(&runs[index], &scratch));
    reports.sort();

    let mut failures = Vec::new();
    let mut explained = std::collections::BTreeSet::new();
    for (index, report) in &reports {
        let name = runs[*index].name.as_str();
        match divergences::reason(name) {
            Some(_) => {
                explained.insert(name);
            }
            None => failures.push(report.as_str()),
        }
    }
    writeln!(
        std::io::stderr().lock(),
        "differential: {} cases, {} explained divergences, {} unexplained",
        runs.len(),
        explained.len(),
        failures.len()
    )
    .unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    if only.is_none() && !sampled {
        // The list only shrinks: a named case that agrees again, or a
        // family with no diverging case left, must be delisted.
        for (cases, _) in divergences::KNOWN {
            for case in *cases {
                // the offset sweep runs a sample in the pull-request lane: a
                // listed case that was not run is not judged there
                let ran = match case.strip_suffix('*') {
                    Some(prefix) => runs.iter().any(|run| run.name.starts_with(prefix)),
                    None => runs.iter().any(|run| run.name == *case),
                };
                if !ran {
                    continue;
                }
                let still = match case.strip_suffix('*') {
                    Some(prefix) => explained.iter().any(|name| name.starts_with(prefix)),
                    None => explained.contains(case),
                };
                assert!(
                    still,
                    "{case:?} is listed as divergent but agrees now — delist it"
                );
            }
        }
    }
}

/// `DUMP_CORPUS=file cargo test -p strop-editor --test differential dump_corpus`
/// writes the corpus as JSON: the input of `strop-server`'s oracle tables
/// (crates/strop-server/tests/behaviour/oracle/gen.py). A no-op otherwise.
#[test]
fn dump_corpus() {
    let Some(path) = std::env::var_os("DUMP_CORPUS") else {
        return;
    };
    let rows: Vec<serde_json::Value> = corpus()
        .into_iter()
        .map(|run| {
            serde_json::json!({
                "name": run.name,
                "text": run.text,
                "keys": run.keys,
                "vim": run.vim == OPTIONS,
                "known": divergences::reason(&run.name).is_some(),
            })
        })
        .collect();
    std::fs::write(path, serde_json::to_string(&rows).unwrap()).unwrap();
}
