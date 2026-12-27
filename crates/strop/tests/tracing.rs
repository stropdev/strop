//! Process-isolated regressions for capture privacy, shutdown and script extraction.
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Output};

/// `--log=PATH` for a path of this test.
fn log_flag(path: &Path) -> OsString {
    let mut flag = OsString::from("--log=");
    flag.push(path);
    flag
}

fn run(directory: &Path, args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_strop"))
        .current_dir(directory)
        .env("HOME", directory.join("home"))
        .env("XDG_CONFIG_HOME", directory.join("config"))
        .env("XDG_STATE_HOME", directory.join("state"))
        .env_remove("STROP_LOG")
        .args(args)
        .output()
        .unwrap()
}
fn successful(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}
fn events(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn the_log_path_creates_the_exact_native_filename() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let name = OsStr::from_bytes(b"trace-\xff.jsonl");
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let logs = root.join("logs");
    std::fs::create_dir(&logs).unwrap();
    std::fs::write(root.join("steps"), "state\n").unwrap();
    let flag = OsStr::from_bytes(b"--log=logs/trace-\xff.jsonl");
    successful(run(root, &["headless".as_ref(), "steps".as_ref(), flag]));
    let names: Vec<_> = std::fs::read_dir(logs)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [name]);
}

#[test]
fn full_trace_roundtrips_literal_keys_and_closes_cleanly() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let file = root.join("input.txt");
    let script = root.join("input.keys");
    let trace = root.join("session.jsonl");
    std::fs::write(&file, "needle\n").unwrap();
    std::fs::write(&script, "keys A<space>é<lt>界x<gt><esc>\nframe\nstate\n").unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            file.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    let captured = events(&trace);
    assert_eq!(captured.first().unwrap()["event"], "session_start");
    assert_eq!(captured.last().unwrap()["event"], "trace_end");
    assert_eq!(captured.last().unwrap()["fields"]["complete"], true);
    let first_edit = captured
        .iter()
        .position(|event| event["event"] == "mutation")
        .unwrap();
    let commit = captured
        .iter()
        .position(|event| event["event"] == "history")
        .unwrap();
    assert!(
        first_edit < commit,
        "uncommitted typing is visible before Esc"
    );
    let text = successful(run(
        root,
        &["replay".as_ref(), "--script".as_ref(), trace.as_os_str()],
    ));
    let replay = root.join("replay.keys");
    std::fs::write(&replay, text).unwrap();
    let replayed = successful(run(root, &["headless".as_ref(), replay.as_os_str()]));
    assert_eq!(replayed_state(&replayed), replayed_state(&output));
    assert!(output.contains("needle é<界x>"));

    let quit_script = root.join("quit.keys");
    let quit_trace = root.join("quit.jsonl");
    std::fs::write(&quit_script, "keys :q!<cr>\n").unwrap();
    successful(run(
        root,
        &[
            "headless".as_ref(),
            quit_script.as_os_str(),
            file.as_os_str(),
            log_flag(&quit_trace).as_os_str(),
        ],
    ));
    let quit = events(&quit_trace);
    assert!(quit
        .iter()
        .any(|event| event["event"] == "state" && event["fields"]["should_quit"] == true));
    assert_eq!(quit.last().unwrap()["event"], "trace_end");
    assert_eq!(quit.last().unwrap()["fields"]["complete"], true);
}

#[test]
fn metadata_does_not_disclose_paste_and_existing_log_is_not_truncated() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let script = root.join("paste.keys");
    let trace = root.join("private.jsonl");
    let secret = "unique clipboard credential 7c3a80";
    std::fs::write(
        &script,
        format!("paste {}\nstate\n", serde_json::to_string(secret).unwrap()),
    )
    .unwrap();
    successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&trace).as_os_str(),
        ],
    ));
    let saved = std::fs::read_to_string(&trace).unwrap();
    assert!(
        !saved.contains(secret),
        "metadata capture must not leak clipboard text through state or frames"
    );
    let paste = events(&trace)
        .into_iter()
        .find(|event| event["event"] == "paste")
        .unwrap();
    assert_eq!(paste["fields"]["bytes"], secret.len());
    assert!(paste["fields"]["text"].is_null());
    let failed = run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&trace).as_os_str(),
        ],
    );
    assert!(!failed.status.success());
    assert_eq!(std::fs::read_to_string(&trace).unwrap(), saved);
}

#[test]
fn deferred_grammar_keeps_typeahead_repeat_and_macro_order_in_full_replay() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let file = root.join("large.txt");
    let script = root.join("ordered.keys");
    let trace = root.join("ordered.jsonl");
    std::fs::write(&file, "alpha beta gamma\n".repeat(1000)).unwrap();
    std::fs::write(
        &script,
        "keys ggciwNEW<esc>w.\nkeys qawq3@a\nkeys /gamma<cr>3nNn\nsettle 5000\nstate\nframe\n",
    )
    .unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            file.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    let state: Value = serde_json::from_str(
        output
            .lines()
            .find_map(|line| line.strip_prefix("─── state "))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(state["cursor"], 93);
    assert_eq!(state["mode"], "NORMAL");
    assert!(output.contains("NEW NEW gamma"));
    // Full replay compares every logical observation and actual cell grid;
    // it does not merely feed the extracted keys through another driver.
    successful(run(root, &["replay".as_ref(), trace.as_os_str()]));
}

#[test]
fn a_project_hit_walk_replays_without_the_project_files() {
    let directory = tempfile::tempdir().unwrap();
    // A partially typed Search query must never search its own growing log.
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let script = directory.path().join("walk.keys");
    let trace = directory.path().join("walk.jsonl");
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    std::fs::write(&a, "a.b\naxb\nagain a.b\n").unwrap();
    std::fs::write(&b, "another a.b\n").unwrap();
    std::fs::write(&script, "keys <space>/glob:*.txt<space>a.b\nsettle\nkeys <cr>\nsettle\nkeys n\nsettle\nframe\nkeys ]q]q\nsettle\nframe\nstate\n").unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            a.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    assert!(output.contains("3:7"), "{output}");
    assert!(output.contains("hit 3 of 3"), "{output}");
    std::fs::remove_file(a).unwrap();
    std::fs::remove_file(b).unwrap();
    let replay = successful(run(root, &["replay".as_ref(), trace.as_os_str()]));
    let state: Value = serde_json::from_str(&replay).unwrap();
    assert_eq!(state["cursor"], 8);
}

#[test]
fn replacement_and_guarded_undo_replay_without_touching_the_files() {
    let directory = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let script = directory.path().join("replace.keys");
    let trace = directory.path().join("replace.jsonl");
    let a = root.join("a.txt");
    let b = root.join("b.txt");
    std::fs::write(&a, "old here\n").unwrap();
    std::fs::write(&b, "also old\n").unwrap();
    std::fs::write(&script, "keys <space>Rglob:*.txt<space>old\nsettle\nkeys <tab>new<cr>\nsettle\nkeys <cr>\nsettle\nframe\nkeys <space>a\nsettle\nkeys <cr>\nsettle\nstate\n").unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            a.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    assert!(
        output.contains("Replaced 2 in 2 files, all written."),
        "{output}"
    );
    assert!(
        output.contains("undo replacement: wrote 2 file(s)"),
        "{output}"
    );
    std::fs::remove_file(&a).unwrap();
    std::fs::remove_file(&b).unwrap();
    let replay = successful(run(root, &["replay".as_ref(), trace.as_os_str()]));
    let state: Value = serde_json::from_str(&replay).unwrap();
    assert_eq!(state["message"], "undo replacement: wrote 2 file(s)");
    assert!(!a.exists() && !b.exists());
}

#[test]
fn remote_destinations_replay_without_a_home_call() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let ssh = root.join("home/.ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    std::fs::write(ssh.join("config"), "Host startup-fixture\n").unwrap();
    let script = root.join("destinations.keys");
    let trace = root.join("destinations.jsonl");
    std::fs::write(&script, "buffer \"\"\nkeys :remote<cr>\nsettle\nframe\n").unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    assert!(output.contains("startup-fixture"), "{output}");
    let rows = events(&trace);
    assert!(rows
        .iter()
        .any(|row| row["fields"]["operation"] == "remote.destinations"));
    assert!(!rows
        .iter()
        .any(|row| row["fields"]["operation"] == "env.home"));
    std::fs::remove_file(ssh.join("config")).unwrap();
    successful(run(root, &["replay".as_ref(), trace.as_os_str()]));
}

#[test]
fn settle_waits_for_the_last_macro_key_and_replays_its_launches() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let script = root.join("resume.keys");
    let trace = root.join("resume.jsonl");
    // More continuations than a single turn can handle. There is no worker
    // left to keep settle open on this small buffer.
    std::fs::write(
        &script,
        format!(
            "buffer \"{}\"\nkeys qalq40@a\nsettle 5000\nstate\n",
            "x".repeat(50)
        ),
    )
    .unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    assert_eq!(replayed_state(&output)["cursor"], 41);
    let launches: Vec<_> = events(&trace)
        .into_iter()
        .filter(|row| row["fields"]["operation"] == "grammar.resume")
        .map(|row| row["fields"]["arguments"]["request"].as_u64().unwrap())
        .collect();
    assert_eq!(launches.len(), 40);
    assert!(launches.windows(2).all(|ids| ids[0] < ids[1]));
    let replay = successful(run(root, &["replay".as_ref(), trace.as_os_str()]));
    let state: Value = serde_json::from_str(&replay).unwrap();
    assert_eq!(state["cursor"], 41);
}

#[test]
fn completion_payloads_obey_privacy_and_full_replay_needs_no_provider() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let secret = "privatecompletion7c3a80";
    let script = root.join("completion.keys");
    std::fs::write(
        &script,
        format!(
            "buffer \"{secret}\\n\\n\"\nkeys Gipri<c-n>\nsettle 5000\nframe\n\
         keys <c-y>\nsettle 5000\nframe\nkeys <esc>u\nstate\nframe\n"
        ),
    )
    .unwrap();
    let metadata = root.join("metadata.jsonl");
    successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&metadata).as_os_str(),
        ],
    ));
    assert!(
        !std::fs::read_to_string(&metadata).unwrap().contains(secret),
        "candidate text must not leak through metadata observations or retirement"
    );
    let trace = root.join("full.jsonl");
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    assert!(output
        .lines()
        .any(|line| line.contains("2  privatecompletion7c3a80")));
    let replayed = successful(
        Command::new(env!("CARGO_BIN_EXE_strop"))
            .current_dir(root)
            .env("PATH", root.join("no-native-executables"))
            .env("HOME", root.join("replay-home"))
            .env("XDG_CONFIG_HOME", root.join("replay-config"))
            .env("XDG_STATE_HOME", root.join("replay-state"))
            .env_remove("STROP_LOG")
            .arg("replay")
            .arg(&trace)
            .output()
            .unwrap(),
    );
    let state: Value = serde_json::from_str(&replayed).unwrap();
    assert_eq!(state["mode"], "NORMAL");
    assert_eq!(state["cursor"], secret.len() + 1);
    assert_eq!(state["completion"]["worker"], "idle");
    assert_eq!(state["completion"]["publication"]["charged_bytes"], 0);
}

#[path = "fixtures/member_server.rs"]
mod member_server;

#[test]
fn suggested_documentation_and_choice_replay_without_the_server() {
    let state = member_replay("self\n", "settle\nkeys A.\nsettle\nframe\nkeys pu\nsettle\nframe\nkeys <tab>\nsettle\nkeys <tab>\nsettle\nframe\nkeys <c-y>\nsettle\nkeys <esc>\nsettle\nframe\nstate\n", &[
        "ctrl-y accept push", "Appends an element", "Appends if there is spare capacity", "self.push_within_capacity",
    ]);
    assert_eq!(state["cursor"], "self.push_within_capacity".len() - 1);
    assert_eq!(state["completion"]["worker"], "idle");
}

#[test]
fn hover_and_original_page_replay_without_the_server() {
    member_replay(
        "self.entries.push(entry);\n",
        "settle\nkeys fp<space>k\nsettle\nframe\nkeys <cr>\nsettle\nframe\nstate\n",
        &[
            "open as a page",
            "mismatched types",
            "```rust",
            "# Panics",
            "vec.push(4);",
        ],
    );
}

#[test]
fn a_reference_walk_replays_without_the_server_or_source() {
    let source = "first.push(one);\nsecond.push(two);\n";
    let state = member_replay(
        source,
        "settle\nkeys fpgrr\nsettle\nframe\nkeys <cr>\nsettle\nframe\nkeys ]q\nsettle\nframe\nstate\n",
        &["hit 1 of 2", "hit 2 of 2", "2:8"],
    );
    assert_eq!(state["cursor"], source.rfind("push").unwrap());
}

fn member_replay(initial: &str, keys: &str, expected: &[&str]) -> Value {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    member_server::install(&root.join("config"));
    let source = root.join("ledger.rs");
    std::fs::write(&source, initial).unwrap();
    let script = root.join("members.keys");
    std::fs::write(&script, keys).unwrap();
    let trace = root.join("members.jsonl");
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            source.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    for &text in expected {
        assert!(output.contains(text), "missing {text:?} in {output}");
    }
    std::fs::remove_file(source).unwrap();
    let replayed = successful(
        Command::new(env!("CARGO_BIN_EXE_strop"))
            .current_dir(root)
            .env("PATH", root.join("no-executables"))
            .env("HOME", root.join("replay-home"))
            .env("XDG_CONFIG_HOME", root.join("replay-config"))
            .env("XDG_STATE_HOME", root.join("replay-state"))
            .env_remove("STROP_LOG")
            .arg("replay")
            .arg(trace)
            .output()
            .unwrap(),
    );
    serde_json::from_str(&replayed).unwrap()
}

#[test]
fn asynchronous_completion_macros_keep_vim_order_in_native_free_replay() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let script = root.join("macro.keys");
    let trace = root.join("macro.jsonl");
    std::fs::write(
        &script,
        "buffer \"result\\n\\n\\n\"\nkeys 2Gqaire<c-n>\nsettle 5000\n\
         keys <c-y>\nsettle 5000\nkeys <esc>qj0@a\nsettle 5000\nframe\nstate\n",
    )
    .unwrap();
    let output = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    assert!(output.lines().any(|line| line.contains("3  result")));
    let replayed = successful(
        Command::new(env!("CARGO_BIN_EXE_strop"))
            .current_dir(root)
            .env("PATH", root.join("no-native-executables"))
            .env("HOME", root.join("replay-home"))
            .env("XDG_CONFIG_HOME", root.join("replay-config"))
            .env("XDG_STATE_HOME", root.join("replay-state"))
            .env_remove("STROP_LOG")
            .arg("replay")
            .arg(&trace)
            .output()
            .unwrap(),
    );
    let state: Value = serde_json::from_str(&replayed).unwrap();
    assert_eq!(state["cursor"], 19);
    assert_eq!(state["mode"], "NORMAL");
    assert_eq!(state["completion"]["worker"], "idle");
}

/// B11: the documented flow — record a headless run with `--log=PATH`
/// (metadata only, no document text), extract its input with
/// `replay --script`, run that script against the original file — lands
/// on the recorded final state. It used to refuse with "input precedes
/// the initial document snapshot".
#[test]
fn metadata_trace_extracts_a_script_that_reproduces_the_run() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let file = root.join("notes.txt");
    let script = root.join("steps.keys");
    let trace = root.join("headless.jsonl");
    std::fs::write(&file, "alpha beta\ngamma\n").unwrap();
    std::fs::write(&script, "keys dwjx\nstate\n").unwrap();
    let recorded = successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            file.as_os_str(),
            log_flag(&trace).as_os_str(),
        ],
    ));
    let saved = std::fs::read_to_string(&trace).unwrap();
    assert!(
        !saved.contains("alpha beta"),
        "metadata capture holds no text"
    );
    let extracted = successful(run(
        root,
        &["replay".as_ref(), "--script".as_ref(), trace.as_os_str()],
    ));
    assert!(extracted.contains("Metadata-only trace"), "{extracted}");
    assert!(extracted.contains("# Original file: "), "{extracted}");
    assert!(!extracted.contains("\nbuffer "), "{extracted}");
    let replay = root.join("replay.keys");
    std::fs::write(&replay, &extracted).unwrap();
    let replayed = successful(run(
        root,
        &["headless".as_ref(), replay.as_os_str(), file.as_os_str()],
    ));
    assert_eq!(replayed_state(&replayed), replayed_state(&recorded));
}

/// The editor state a replay must reproduce. `completion.publication`
/// is left out: it is the completion mailbox's memory accounting
/// (bytes charged, high-water mark, deliveries destroyed), which depends
/// on when the worker thread ran against the editor thread — two live
/// runs of the same keys already differ there. Everything a user can
/// observe stays in the comparison.
fn replayed_state(text: &str) -> Value {
    let mut state: Value = serde_json::from_str(
        text.lines()
            .find_map(|line| line.strip_prefix("─── state "))
            .unwrap(),
    )
    .unwrap();
    let publication = state["completion"]
        .as_object_mut()
        .and_then(|completion| completion.remove("publication"));
    assert!(
        publication.is_some(),
        "the state names its completion accounting"
    );
    state
}

/// Records `characters` typed into a one-line file with `--log-content`
/// and returns the log's path and size.
fn typed_session(root: &Path, characters: usize) -> (std::path::PathBuf, u64) {
    let file = root.join(format!("typed-{characters}.txt"));
    let script = root.join(format!("typed-{characters}.keys"));
    let trace = root.join(format!("typed-{characters}.jsonl"));
    std::fs::write(&file, "\n").unwrap();
    std::fs::write(&script, format!("keys i{}\n", "a".repeat(characters))).unwrap();
    successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            file.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    let size = std::fs::metadata(&trace).unwrap().len();
    (trace, size)
}

/// #455: a `--log-content` recording grows with the number of actions,
/// not with the square of it. Each action's observation witnesses the
/// undo history by its size and position, never by value.
#[test]
fn full_recording_grows_linearly_replays_and_still_catches_a_changed_key() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let (_, small) = typed_session(root, 250);
    let (trace, large) = typed_session(root, 1000);
    // 1000 actions: bounded bytes per action (it was 126 kB each, with the
    // whole history in every observation) ...
    assert!(large < 1000 * 32 * 1024, "{large} bytes for 1000 actions");
    // ... and four times the input is about four times the log (it was
    // ten times).
    assert!(large < small * 5, "{small} bytes for 250, {large} for 1000");
    successful(run(root, &["replay".as_ref(), trace.as_os_str()]));

    let recorded = std::fs::read_to_string(&trace).unwrap();
    let key = r#""Input":{"Key":{"code":{"Char":"a"}"#;
    assert!(recorded.contains(key));
    let tampered = root.join("tampered.jsonl");
    std::fs::write(
        &tampered,
        recorded.replacen(key, &key.replace("\"a\"", "\"b\""), 1),
    )
    .unwrap();
    let refused = run(root, &["replay".as_ref(), tampered.as_os_str()]);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("diverged"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
}

/// `strop replay --script LOG | head` closes the pipe before the script is
/// written. The reader being done is not an error: no "Broken pipe" message,
/// exit status zero. The read end is closed before the process starts, so
/// the write fails every time, with no race against the child.
#[test]
fn replay_script_exits_quietly_when_the_reader_has_gone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("note.txt");
    let script = root.join("keys.txt");
    let trace = root.join("trace.jsonl");
    std::fs::write(&file, "needle\n").unwrap();
    std::fs::write(&script, "keys Ax<esc>\nframe\n").unwrap();
    successful(run(
        root,
        &[
            "headless".as_ref(),
            script.as_os_str(),
            file.as_os_str(),
            log_flag(&trace).as_os_str(),
            "--log-content".as_ref(),
        ],
    ));
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_strop"))
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env_remove("STROP_LOG")
        .args(["replay".as_ref(), "--script".as_ref(), trace.as_os_str()])
        .stdout(writer)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}

/// Every logging option `docs/cli.md` documents is in `--help`.
#[test]
fn help_lists_the_log_option() {
    let dir = tempfile::tempdir().unwrap();
    let help = successful(run(dir.path(), &["--help".as_ref()]));
    for option in ["--log[=PATH]", "--log-content"] {
        assert!(help.contains(option), "{option} missing from --help");
    }
}
