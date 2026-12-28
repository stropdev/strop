//! The tape's contract (docs/specs/tape.md, #518): golden tapes recorded by the current
//! semantic version, which this version must replay to the byte, and the refusal of any other.
//!
//! `tapes/NAME.script` is a headless script, `tapes/NAME.jsonl` the tape it recorded and
//! `tapes/NAME.out` what `strop replay` prints for it (the editor's final state). After a
//! change that raises the semantic version, or that is meant to change what a tape holds,
//! record them again and review the diff:
//!
//! ```sh
//! STROP_BLESS_TAPES=1 cargo test -p strop-editor --test tapes bless_the_golden_tapes
//! cargo test -p strop-editor --test tapes
//! ```
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A tape is a bug-report attachment; a golden that grows past this is recording too much.
const MAX_TAPE_BYTES: u64 = 200 * 1024;

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tapes")
}

fn strop(work: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_strop"))
        .current_dir(work)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", work.join("home"))
        .env("XDG_CONFIG_HOME", work.join("config"))
        .env("XDG_STATE_HOME", work.join("state"))
        .env("TERM", "xterm-256color")
        .args(args)
        .output()
        .unwrap()
}

fn names(extension: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory())
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension()? == extension)
                .then(|| path.file_stem().unwrap().to_string_lossy().into())
        })
        .collect();
    names.sort();
    names
}

/// Record `script` in a fixed place so the tape does not depend on who recorded it.
fn record(work: &Path, name: &str) -> (String, String) {
    fs::copy(
        directory().join(format!("{name}.script")),
        work.join("script"),
    )
    .unwrap();
    let tape = work.join("tape.jsonl");
    let _ = fs::remove_file(&tape);
    let run = strop(
        work,
        &["headless", "script", "--log=tape.jsonl", "--log-content"],
    );
    assert!(
        run.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let text = fs::read_to_string(&tape).unwrap();
    let replay = strop(work, &["replay", "tape.jsonl"]);
    assert!(
        replay.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&replay.stderr)
    );
    (text, String::from_utf8(replay.stdout).unwrap())
}

/// The one directory a golden tape is recorded in, so it names no one's home, and an exclusive
/// lock on it for as long as the guard lives. The directory is shared by every process that
/// records here (the test binaries of other worktrees too), and each recording writes `script`
/// and `tape.jsonl` there: unlocked, two recordings interleave and the tapes differ for no
/// reason a tape could show.
struct WorkDirectory {
    path: PathBuf,
    _lock: fs::File,
}

impl std::ops::Deref for WorkDirectory {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

fn work_directory() -> WorkDirectory {
    let path = std::env::temp_dir().join("strop-tape-work");
    fs::create_dir_all(&path).unwrap();
    let lock = fs::File::create(std::env::temp_dir().join("strop-tape-work.lock")).unwrap();
    lock.lock().unwrap();
    WorkDirectory { path, _lock: lock }
}

fn semantic_version(tape: &str) -> u64 {
    let (_, rest) = tape
        .split_once("\"semantic_version\":")
        .expect("a tape holds the seed's semantic version");
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap()
}

/// The version this build records: a fresh one-line tape.
fn current_version() -> u64 {
    let directory = tempfile::tempdir().unwrap();
    let work = directory.path();
    fs::write(work.join("script"), "buffer \"x\\n\"\nstate\n").unwrap();
    let run = strop(
        work,
        &["headless", "script", "--log=tape.jsonl", "--log-content"],
    );
    assert!(run.status.success());
    semantic_version(&fs::read_to_string(work.join("tape.jsonl")).unwrap())
}

#[test]
fn bless_the_golden_tapes() {
    if std::env::var_os("STROP_BLESS_TAPES").is_none() {
        return;
    }
    for name in names("script") {
        // A recording in one fixed directory, so a tape names no one's home.
        let fixed = work_directory();
        let (tape, state) = record(&fixed, &name);
        fs::write(directory().join(format!("{name}.jsonl")), tape).unwrap();
        fs::write(directory().join(format!("{name}.out")), state).unwrap();
    }
}

/// #863: recording a script is deterministic. The headless recording has no wall time (a
/// logical clock), the session's own trace file is never watched into the tape, and the startup
/// jobs settle in one order, so two recordings of one script are byte for byte the same, and so
/// is what they replay to.
#[test]
fn recording_a_script_twice_gives_the_same_tape_and_state() {
    let work = work_directory();
    for name in names("script") {
        let (first_tape, first_state) = record(&work, &name);
        let (second_tape, second_state) = record(&work, &name);
        assert_same(&name, "jsonl", &first_tape, &second_tape);
        assert_same(&name, "out", &first_state, &second_state);
    }
}

/// Panic naming the first line two recordings disagree on, not the whole tape.
fn assert_same(name: &str, kind: &str, first: &str, second: &str) {
    if first == second {
        return;
    }
    let (mut left, mut right) = (first.lines(), second.lines());
    for number in 1.. {
        let (a, b) = (left.next(), right.next());
        if a != b {
            panic!(
                "{name}.{kind} differs between two recordings at line {number}:\n  first:  {}\n  second: {}",
                a.unwrap_or("<end>"),
                b.unwrap_or("<end>")
            );
        }
        if a.is_none() {
            break;
        }
    }
}

#[test]
fn every_script_has_a_golden_tape_and_nothing_is_left_over() {
    let scripts = names("script");
    assert!(scripts.len() >= 20, "the corpus is at least twenty tapes");
    assert_eq!(
        scripts,
        names("jsonl"),
        "a script and its tape come as a pair; bless them"
    );
    assert_eq!(
        scripts,
        names("out"),
        "a script and its replay output come as a pair; bless them"
    );
}

#[test]
fn golden_tapes_are_small() {
    for name in names("jsonl") {
        let size = fs::metadata(directory().join(format!("{name}.jsonl")))
            .unwrap()
            .len();
        assert!(size <= MAX_TAPE_BYTES, "{name}.jsonl is {size} bytes");
    }
}

/// TAPE-1, TAPE-3 and TAPE-5: the current version replays every golden with every check equal,
/// and prints the same state each time. A reducer change that moves a recorded request, call or
/// check fails here until the semantic version is raised and the goldens are recorded again.
#[test]
fn golden_tapes_replay_to_the_recorded_state_twice() {
    let work = tempfile::tempdir().unwrap();
    for name in names("jsonl") {
        let tape = directory().join(format!("{name}.jsonl"));
        let want = fs::read_to_string(directory().join(format!("{name}.out"))).unwrap();
        for round in 1..=2 {
            let run = strop(work.path(), &["replay", tape.to_str().unwrap()]);
            assert!(
                run.status.success(),
                "{name} (replay {round}): {}\nIf the reducer changed on purpose, raise SEMANTIC_VERSION \
                 and run STROP_BLESS_TAPES=1 cargo test -p strop-editor --test tapes",
                String::from_utf8_lossy(&run.stderr)
            );
            assert_eq!(
                String::from_utf8(run.stdout).unwrap(),
                want,
                "{name} (replay {round})"
            );
        }
    }
}

/// TAPE-5: the goldens are of the version this build records. Raising the version without
/// recording them again, or recording them with an older build, fails here and says why.
#[test]
fn golden_tapes_are_of_the_current_semantic_version() {
    let current = current_version();
    for name in names("jsonl") {
        let tape = fs::read_to_string(directory().join(format!("{name}.jsonl"))).unwrap();
        assert_eq!(
            semantic_version(&tape),
            current,
            "{name}.jsonl is not of semantic version {current}: run \
             STROP_BLESS_TAPES=1 cargo test -p strop-editor --test tapes bless_the_golden_tapes and review the diff"
        );
    }
}

/// TAPE-4: a tape of another version is refused, and the message says to record again.
#[test]
fn a_tape_of_another_semantic_version_is_refused() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let current = current_version();
    for other in [current - 1, current + 1, 0] {
        let edited = tape.replacen(
            &format!("\"semantic_version\":{}", semantic_version(&tape)),
            &format!("\"semantic_version\":{other}"),
            1,
        );
        fs::write(work.path().join("other.jsonl"), edited).unwrap();
        let run = strop(work.path(), &["replay", "other.jsonl"]);
        assert!(!run.status.success(), "version {other} was replayed");
        let message = String::from_utf8_lossy(&run.stderr);
        assert!(
            message.contains(&format!("unsupported editor semantics version {other}"))
                && message.contains(&format!("expected {current}"))
                && message.contains("re-record"),
            "{message}"
        );
    }
}

/// A tape recorded before the scheduler's `symbols.prepare_server` took an id (version 24) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_the_id_shift_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":24",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 24 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 24")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before `filesystem.apply` took an id of its own (version 25) would replay with
/// its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_apply_took_its_own_id_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":25",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 25 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 25")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before language-server requests took ids of their own (version 26) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_lsp_requests_took_ids_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":26",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 26 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 26")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before `terminal.start` and `terminal.stop` became tickets (version 27) records
/// them as calls, which this editor no longer replays; it is refused by version instead.
#[test]
fn a_tape_recorded_before_terminal_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":27",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 27 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 27")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before a picker close retired its model under a ticket (version 28) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_picker_retirement_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":28",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 28 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 28")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before a language-server client's retirement became a ticket (version 29) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_lsp_retirement_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":29",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 29 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 29")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before the resolution actor's start and stop became tickets (version 30) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_resolution_actor_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":30",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 30 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 30")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before the outline thread's start became a ticket (version 31) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_outline_start_ticket_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":31",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 31 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 31")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before the analysis actor's start and stop became tickets (version 32) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_analysis_actor_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":32",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 32 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 32")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before the completion worker's start and retirement became tickets (version 33) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_completion_worker_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":33",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 33 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 33")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before the gutter worker's start became a ticket (version 34) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_gutter_start_ticket_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":34",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 34 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 34")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before a language server's initialization became a ticket (version 35) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_lsp_initialize_ticket_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":35",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 35 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 35")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before a notify reload became a ticket (version 36) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_notify_reload_ticket_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":36",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 36 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 36")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before completion words and preparations became tickets (version 37) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_completion_tickets_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":37",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 37 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 37")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// A tape recorded before a terminal session became a ticket (version 38) would
/// replay with its later ids shifted; it is refused by version instead, with the way out.
#[test]
fn a_tape_recorded_before_terminal_session_ticket_is_refused_with_the_version_message() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited = tape.replacen(
        &format!("\"semantic_version\":{}", semantic_version(&tape)),
        "\"semantic_version\":38",
        1,
    );
    fs::write(work.path().join("old.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "old.jsonl"]);
    assert!(!run.status.success(), "a version 38 tape was replayed");
    let message = String::from_utf8_lossy(&run.stderr);
    assert!(
        message.contains("unsupported editor semantics version 38")
            && message.contains(&format!("expected {}", current_version()))
            && message.contains("re-record"),
        "{message}"
    );
}

/// An id that shifted is the first difference: replay compares each request's arguments, and the
/// request id is one of them, so a session whose ids moved cannot replay wrongly by accident.
#[test]
fn a_shifted_request_id_fails_the_replay() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    assert!(
        tape.contains("\"request\":1}"),
        "the golden holds a request with id 1"
    );
    let edited = tape.replacen("\"request\":1}", "\"request\":2}", 1);
    fs::write(work.path().join("shifted.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "shifted.jsonl"]);
    assert!(!run.status.success(), "a shifted id was replayed");
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("diverged"),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

/// The corpus is a real check: a recorded key that means something else is the first
/// difference, and the replay stops there.
#[test]
fn a_changed_recording_fails_the_replay() {
    let work = tempfile::tempdir().unwrap();
    let tape = fs::read_to_string(directory().join("insert-and-undo.jsonl")).unwrap();
    let edited: String = tape
        .lines()
        .map(|line| {
            if line.contains("\"kind\":\"action\"") && line.contains("\"Char\":\"a\"") {
                line.replacen("\"Char\":\"a\"", "\"Char\":\"z\"", 1)
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert_ne!(edited, tape, "the tape holds the key it is meant to change");
    fs::write(work.path().join("changed.jsonl"), edited).unwrap();
    let run = strop(work.path(), &["replay", "changed.jsonl"]);
    assert!(!run.status.success());
}

/// TAPE-6 (#1173): golden replay tapes contain zero painted cell grids (`cells`)
/// and zero `Action::Frame` nodes; mutating diagnostic `render` telemetry
/// (palette/chrome `cell_hash`) leaves every golden tape valid under `strop replay`.
#[test]
fn view_only_change_preserves_tape_replay() {
    let work = tempfile::tempdir().unwrap();
    for name in names("jsonl") {
        let tape = fs::read_to_string(directory().join(format!("{name}.jsonl"))).unwrap();
        let want = fs::read_to_string(directory().join(format!("{name}.out"))).unwrap();
        let mut mutated = String::with_capacity(tape.len());
        let mut saw_render = false;
        for line in tape.lines() {
            let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
            if record["event"] == "replay" {
                let kind = record["fields"]["kind"].as_str().unwrap_or_default();
                if kind == "check" {
                    assert!(
                        record["fields"]["value"].get("cells").is_none(),
                        "{name}.jsonl recorded painted cells in a replay Check"
                    );
                }
                if kind == "action" {
                    assert!(
                        record["fields"]["value"].get("Frame").is_none(),
                        "{name}.jsonl recorded legacy Action::Frame"
                    );
                }
            } else if record["event"] == "render" {
                saw_render = true;
                // Simulate a palette colour or strop-view chrome cell change.
                if let Some(fields) = record["fields"].as_object_mut() {
                    fields.insert("cell_hash".into(), serde_json::json!("deadbeefcafebabe"));
                }
            }
            mutated.push_str(&serde_json::to_string(&record).unwrap());
            mutated.push('\n');
        }
        assert!(
            saw_render,
            "{name}.jsonl should exercise at least one rendered frame"
        );
        let path = work.path().join(format!("{name}-mutated.jsonl"));
        fs::write(&path, mutated).unwrap();
        let run = strop(work.path(), &["replay", path.to_str().unwrap()]);
        assert!(
            run.status.success(),
            "{name}: view-only render change broke replay: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8(run.stdout).unwrap(), want, "{name}");
    }
}
