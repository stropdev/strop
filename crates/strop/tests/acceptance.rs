//! Acceptance scripts: one headless script per user-visible feature, run
//! against the real binary, with the screen, state and text it prints
//! compared with a golden file (docs/scripting.md, "Acceptance scripts").
//!
//! `tests/acceptance/<feature>/<case>.strop` is a headless script;
//! `<case>.out` is what `strop headless` printed for it. Lines at the top
//! of the script that start with `# ` set the case up:
//!
//! - `# file PATH JSON_STRING` writes a file before the run. `PATH` is
//!   relative to the project directory, which is the working directory;
//!   `../config/strop/config.toml` is the user's config and `../state/..`
//!   the saved state.
//! - `# open PATH` passes the file to `strop headless` as its argument.
//!
//! Every case runs in its own temporary directory with `HOME` and the XDG
//! directories inside it, so nothing reads the real home and nothing needs
//! the network. The directory's name never reaches a golden: it is printed
//! as `<tmp>`.
//!
//! `STROP_UPDATE_GOLDEN=1 cargo test -p strop-editor --test acceptance`
//! writes the `.out` files (as the renderer's goldens do); review the diff.
//! `ACCEPTANCE_ONLY=substring` runs only the cases whose name contains it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The case's name as reported: `feature/case`.
struct Case {
    name: String,
    script: PathBuf,
}

/// The binary under test: `STROP_BIN` names a packaged one (`release-local.sh
/// package`, #520); otherwise the cargo-built debug binary.
fn strop_bin() -> std::path::PathBuf {
    std::env::var_os("STROP_BIN").map_or_else(
        || env!("CARGO_BIN_EXE_strop").into(),
        std::path::PathBuf::from,
    )
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/acceptance")
}

/// Every `.strop` under the root, one directory deep, in name order.
fn discover() -> Vec<Case> {
    let mut cases = Vec::new();
    for feature in std::fs::read_dir(root()).expect("tests/acceptance") {
        let feature = feature.unwrap().path();
        if !feature.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&feature).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "strop") {
                cases.push(Case {
                    name: format!(
                        "{}/{}",
                        feature.file_name().unwrap().to_string_lossy(),
                        path.file_stem().unwrap().to_string_lossy()
                    ),
                    script: path,
                });
            }
        }
    }
    cases.sort_by(|a, b| a.name.cmp(&b.name));
    cases
}

/// The setup lines at the top of a script: files to write, the file to open.
struct Setup {
    files: Vec<(String, String)>,
    open: Option<String>,
}

fn setup(script: &str, name: &str) -> Setup {
    let mut setup = Setup {
        files: Vec::new(),
        open: None,
    };
    for line in script.lines() {
        let Some(rest) = line.strip_prefix("# ") else {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            break;
        };
        if let Some(rest) = rest.strip_prefix("file ") {
            let (path, json) = rest
                .split_once(' ')
                .unwrap_or_else(|| panic!("{name}: `# file PATH JSON_STRING`"));
            let text: String = serde_json::from_str(json)
                .unwrap_or_else(|error| panic!("{name}: file {path}: {error}"));
            assert!(
                !path.starts_with('/'),
                "{name}: file paths are relative to the project directory"
            );
            setup.files.push((path.to_owned(), text));
        } else if let Some(path) = rest.strip_prefix("open ") {
            setup.open = Some(path.trim().to_owned());
        }
    }
    setup
}

/// Run one case and return what the binary printed, with the temporary
/// directory's name replaced.
fn run(case: &Case) -> Result<String, String> {
    let script = std::fs::read_to_string(&case.script).unwrap();
    let setup = setup(&script, &case.name);
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let work = base.join("work");
    for dir in ["work", "home", "config", "state", "cache", "data"] {
        std::fs::create_dir(base.join(dir)).unwrap();
    }
    for (path, text) in &setup.files {
        let at = work.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    let steps = base.join("steps.strop");
    std::fs::write(&steps, &script).unwrap();
    let mut command = Command::new(strop_bin());
    command
        .current_dir(&work)
        .env_clear()
        // A fixed PATH: what is installed on the machine must not change a golden.
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", base.join("home"))
        .env("XDG_CONFIG_HOME", base.join("config"))
        .env("XDG_STATE_HOME", base.join("state"))
        .env("XDG_CACHE_HOME", base.join("cache"))
        .env("XDG_DATA_HOME", base.join("data"))
        .env("TERM", "xterm-256color")
        .arg("headless")
        .arg(&steps);
    if let Some(open) = &setup.open {
        command.arg(open);
    }
    let output = command.output().expect("strop runs");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        return Err(format!(
            "strop {}\n{}\nstdout so far:\n{stdout}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(normalise(&stdout).replace(base.to_str().unwrap(), "<tmp>"))
}

/// The state lines without `completion`: its worker counters count
/// background work, so they depend on timing. Everything else in the
/// observation is a function of the script.
fn normalise(stdout: &str) -> String {
    let mut out = String::new();
    for line in stdout.lines() {
        match line.strip_prefix("─── state ") {
            Some(json) => {
                let mut state: serde_json::Value = serde_json::from_str(json).unwrap();
                state.as_object_mut().unwrap().remove("completion");
                out.push_str(&format!("─── state {state}\n"));
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// The first line where the two differ, as a reviewer wants to see it.
fn first_difference(want: &str, got: &str) -> String {
    let mut wanted = want.lines();
    let mut gotten = got.lines();
    let mut line = 1;
    loop {
        match (wanted.next(), gotten.next()) {
            (Some(w), Some(g)) if w == g => line += 1,
            (None, None) => return "the files differ only in their last newline".to_owned(),
            (w, g) => {
                return format!(
                    "line {line}:\n  want: {}\n  got:  {}",
                    w.unwrap_or("<end>"),
                    g.unwrap_or("<end>")
                )
            }
        }
    }
}

#[test]
fn acceptance_scripts_match_their_goldens() {
    let only = std::env::var("ACCEPTANCE_ONLY").ok();
    let update = std::env::var_os("STROP_UPDATE_GOLDEN").is_some();
    let all = discover();
    let cases: Vec<&Case> = all
        .iter()
        .filter(|case| only.as_deref().is_none_or(|only| case.name.contains(only)))
        .collect();
    assert!(!cases.is_empty(), "no acceptance case matches");

    let next = AtomicUsize::new(0);
    let failures: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());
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
                let Some(case) = cases.get(index) else { return };
                let golden = case.script.with_extension("out");
                let failure = match run(case) {
                    Err(error) => Some(error),
                    Ok(got) if update => {
                        std::fs::write(&golden, got).unwrap();
                        None
                    }
                    Ok(got) => match std::fs::read_to_string(&golden) {
                        Err(error) => Some(format!(
                            "no golden {}: {error}\nrun with STROP_UPDATE_GOLDEN=1 to record it",
                            golden.display()
                        )),
                        Ok(want) if want == got => None,
                        Ok(want) => Some(format!(
                            "differs from {}\n{}",
                            golden.display(),
                            first_difference(&want, &got)
                        )),
                    },
                };
                if let Some(failure) = failure {
                    failures
                        .lock()
                        .unwrap()
                        .push((index, format!("=== {}\n{failure}", case.name)));
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    let report: Vec<&str> = failures.iter().map(|(_, text)| text.as_str()).collect();
    assert!(
        failures.is_empty(),
        "{} of {} acceptance cases failed (STROP_UPDATE_GOLDEN=1 accepts the new output):\n\n{}",
        failures.len(),
        cases.len(),
        report.join("\n\n")
    );
}

/// A golden with no script is a case someone deleted half of.
#[test]
fn every_golden_has_a_script_and_the_floor_holds() {
    let cases = discover();
    for case in &cases {
        assert!(
            case.script.with_extension("out").exists()
                || std::env::var_os("STROP_UPDATE_GOLDEN").is_some(),
            "{} has no golden; run with STROP_UPDATE_GOLDEN=1",
            case.name
        );
    }
    for feature in std::fs::read_dir(root()).unwrap() {
        let feature = feature.unwrap().path();
        if !feature.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&feature).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "out") {
                assert!(
                    path.with_extension("strop").exists(),
                    "{} has no script",
                    path.display()
                );
            }
        }
    }
    // The seed: lowering it needs a stated reason in the diff.
    assert!(
        cases.len() >= 30,
        "{} acceptance scripts, 30 expected",
        cases.len()
    );
}
