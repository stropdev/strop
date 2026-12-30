//! End-to-end external formatter contract tests (`#1106`, `#1109`,
//! `docs/specs/external-formatter.md`, invariants `FMT-1`, `FMT-2`, `FMT-3`).

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use strop_core::process::{ProcessPort, ProcessSpec, RunOutput};
use strop_core::worker::{CancelToken, Failure, FailureKind, Outcome};
use strop_core::Buffer;
use strop_engine::editor::events::{AdmissionRefusal, Completion, Event, Lane};
use strop_engine::editor::Editor;

struct TestLane(mpsc::Sender<Completion>);

impl Lane for TestLane {
    fn post_blocking(&self, completion: Completion) -> bool {
        self.0.send(completion).is_ok()
    }

    fn post(&self, completion: Completion) -> bool {
        self.0.send(completion).is_ok()
    }

    fn take_refusals(&self) -> Vec<AdmissionRefusal> {
        Vec::new()
    }
}

struct SpyProcess {
    calls: Arc<AtomicUsize>,
    inner: Arc<dyn ProcessPort>,
}

impl ProcessPort for SpyProcess {
    fn run_bounded(
        &self,
        spec: ProcessSpec,
        limit: usize,
        token: &CancelToken,
    ) -> Outcome<RunOutput> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.run_bounded(spec, limit, token)
    }
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

fn make_editor(
    project: &Path,
    file_rel: &str,
    content: &str,
    state_dir: &Path,
    process: Arc<dyn ProcessPort>,
) -> (Editor, mpsc::Receiver<Completion>) {
    let full = project.join(file_rel);
    std::fs::write(&full, content).unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), project.to_path_buf());
    editor.set_worker_runtime(strop_host::worker::runtime());
    editor.set_local_fs(strop_host::fs::local_fs_port(
        &strop_host::cap::mint_host_caps(),
    ));
    editor.set_lsp_host(strop_host::lsp::host_port(
        &strop_host::cap::mint_host_caps(),
    ));
    editor.set_process_port(process);
    editor.set_state_dir(Some(state_dir.to_path_buf()));
    let (tx, rx) = mpsc::channel();
    editor.connect_events(Arc::new(TestLane(tx)));
    editor.feed_text(&format!(":e {file_rel}<cr>"));
    pump_until(&mut editor, &rx, |e| {
        e.buf().path.as_deref() == Some(Path::new(file_rel))
            || e.buf()
                .path
                .as_deref()
                .is_some_and(|p| p.ends_with(file_rel))
    });
    (editor, rx)
}

fn pump_until<F: Fn(&Editor) -> bool>(
    editor: &mut Editor,
    rx: &mpsc::Receiver<Completion>,
    done: F,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(editor) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for editor condition; message={:?}",
            editor.message()
        );
        if let Ok(comp) = rx.recv_timeout(Duration::from_millis(50)) {
            editor.handle_app_event(Event::Completion(comp));
        }
    }
}

fn write_project_formatter(project: &Path, command: &Path, args: &[&str]) {
    let strop_dir = project.join(".strop");
    std::fs::create_dir_all(&strop_dir).unwrap();
    let args_toml: Vec<String> = args.iter().map(|a| format!("{:?}", a)).collect();
    let toml = format!(
        "[language.python]\nformatter = {{ command = {:?}, args = [{}] }}\n",
        command.to_string_lossy(),
        args_toml.join(", ")
    );
    std::fs::write(strop_dir.join("languages.toml"), toml).unwrap();
}

#[test]
fn fmt_1_untrusted_project_formatter_never_spawns_and_auto_format_still_writes() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("proj");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&state).unwrap();

    let script = write_script(dir.path(), "fmt.sh", "tr 'a-z' 'A-Z'");
    write_project_formatter(&project, &script, &["{file}"]);

    let calls = Arc::new(AtomicUsize::new(0));
    let spy = Arc::new(SpyProcess {
        calls: calls.clone(),
        inner: strop_host::process::port(&strop_host::cap::mint_host_caps()),
    });
    let (mut editor, rx) = make_editor(&project, "app.py", "alpha\nbeta\n", &state, spy);

    // Explicit :format refuses without spawning any process and points to :trust.
    editor.feed_text(":format<cr>");
    pump_until(&mut editor, &rx, |e| e.message().contains(":trust"));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "untrusted project must spawn zero processes"
    );
    assert_eq!(editor.buf().text().to_string(), "alpha\nbeta\n");

    // Under auto_format = true, `:w` still writes the unformatted buffer with a warning.
    editor.feed_text("Ogamma<esc>:w<cr>");
    pump_until(&mut editor, &rx, |e| !e.buf().is_dirty());
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "auto_format on untrusted project must not spawn"
    );
    assert_eq!(
        std::fs::read_to_string(project.join("app.py")).unwrap(),
        "gamma\nalpha\nbeta\n"
    );
    assert!(
        editor.message().contains(":trust"),
        "save should report trust warning: {:?}",
        editor.message()
    );
}

#[test]
fn fmt_2_trusted_formatter_applies_minimal_diff_one_undo_step_and_noop_preserves_history() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("proj");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&state).unwrap();

    // Formatter uppercases line 2 only and verifies `{file}` was expanded to app.py.
    let script = write_script(
        dir.path(),
        "fmt.sh",
        "case \"$1\" in *app.py) ;; *) echo 'missing file arg' >&2; exit 2;; esac\nsed '2s/middle/MIDDLE/'",
    );
    write_project_formatter(&project, &script, &["{file}"]);
    let fs = strop_host::fs::local_fs_port(&strop_host::cap::mint_host_caps());
    strop_engine::session::trust(&*fs, Some(&state), &project).unwrap();

    let (mut editor, rx) = make_editor(
        &project,
        "app.py",
        "first\nmiddle\nlast\n",
        &state,
        strop_host::process::port(&strop_host::cap::mint_host_caps()),
    );

    // Place a mark on line 3 (outside the changed line) before formatting.
    editor.feed_text("3Gma1G");
    let rev_before = editor.buf().revision();
    editor.feed_text(":format<cr>");
    pump_until(&mut editor, &rx, |e| e.message() == "formatted");
    assert_eq!(editor.buf().text().to_string(), "first\nMIDDLE\nlast\n");
    assert_ne!(editor.buf().revision(), rev_before);

    // Single `u` undoes the entire format.
    editor.feed_text("u");
    assert_eq!(editor.buf().text().to_string(), "first\nmiddle\nlast\n");
    editor.feed_text("<c-r>");
    assert_eq!(editor.buf().text().to_string(), "first\nMIDDLE\nlast\n");

    // Formatting already-formatted text makes NO transaction and does not advance revision.
    let rev_formatted = editor.buf().revision();
    editor.feed_text(":format<cr>");
    pump_until(&mut editor, &rx, |e| {
        e.message() == "formatted (no changes)"
    });
    assert_eq!(editor.buf().revision(), rev_formatted);
}

#[test]
fn fmt_1_and_3_errors_timeout_and_stale_edits_never_corrupt_or_block_save() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("proj");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    let fs = strop_host::fs::local_fs_port(&strop_host::cap::mint_host_caps());
    strop_engine::session::trust(&*fs, Some(&state), &project).unwrap();

    // 1. Failing formatter (non-zero exit with stderr): `:w` still writes with stderr warning.
    let fail_script = write_script(
        dir.path(),
        "fail.sh",
        "echo 'syntax error on line 1' >&2; exit 1",
    );
    write_project_formatter(&project, &fail_script, &[]);
    let (mut editor, rx) = make_editor(
        &project,
        "app.py",
        "x = 1\n",
        &state,
        strop_host::process::port(&strop_host::cap::mint_host_caps()),
    );
    editor.feed_text("Ay = 2<esc>:w<cr>");
    pump_until(&mut editor, &rx, |e| !e.buf().is_dirty());
    assert_eq!(
        std::fs::read_to_string(project.join("app.py")).unwrap(),
        "x = 1y = 2\n"
    );
    assert!(
        editor.message().contains("syntax error on line 1"),
        "expected stderr line in warning, got {:?}",
        editor.message()
    );

    // 2. Non-UTF-8 stdout: applies nothing, reports warning, still saves under auto_format.
    let bad_utf8 = write_script(dir.path(), "bad_utf8.sh", "printf 'ok\\377bad'");
    write_project_formatter(&project, &bad_utf8, &[]);
    let (mut editor, rx) = make_editor(
        &project,
        "app.py",
        "x = 1\n",
        &state,
        strop_host::process::port(&strop_host::cap::mint_host_caps()),
    );
    editor.feed_text(":format<cr>");
    pump_until(&mut editor, &rx, |e| e.message().contains("UTF-8"));
    assert_eq!(editor.buf().text().to_string(), "x = 1\n");

    // 3. Timeout (`FMT-3`): slow formatter is killed at deadline and `:w` still saves!
    let slow = write_script(dir.path(), "slow.sh", "sleep 10");
    write_project_formatter(&project, &slow, &[]);
    let (mut editor, rx) = make_editor(
        &project,
        "app.py",
        "x = 1\n",
        &state,
        strop_host::process::port(&strop_host::cap::mint_host_caps()),
    );
    editor.set_format_deadline(Duration::from_millis(80));
    editor.feed_text("O# edited<esc>:w<cr>");
    pump_until(&mut editor, &rx, |e| !e.buf().is_dirty());
    assert_eq!(
        std::fs::read_to_string(project.join("app.py")).unwrap(),
        "# edited\nx = 1\n"
    );
    assert!(
        editor.message().contains("timed out"),
        "expected timeout warning, got {:?}",
        editor.message()
    );

    // 4. Stale edit in flight: edit while formatting drops stale formatter output.
    struct DelayProcess;
    impl ProcessPort for DelayProcess {
        fn run_bounded(
            &self,
            _spec: ProcessSpec,
            _limit: usize,
            _token: &CancelToken,
        ) -> Outcome<RunOutput> {
            std::thread::sleep(Duration::from_millis(80));
            Outcome::Success(RunOutput {
                stdout: b"STALE FORMATTED\n".to_vec(),
                stderr: Vec::new(),
            })
        }
    }
    let (mut editor, rx) =
        make_editor(&project, "app.py", "orig\n", &state, Arc::new(DelayProcess));
    editor.feed_text(":format<cr>");
    // Mutate buffer BEFORE the slow formatter replies.
    editor.feed_text("Oneuer<esc>");
    let comp = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("format result");
    editor.handle_app_event(Event::Completion(comp));
    assert_eq!(
        editor.buf().text().to_string(),
        "neuer\norig\n",
        "stale formatter output must never overwrite newer edits"
    );

    // 5. Missing binary: fails cleanly without crashing.
    struct MissingProcess;
    impl ProcessPort for MissingProcess {
        fn run_bounded(
            &self,
            _spec: ProcessSpec,
            _limit: usize,
            _token: &CancelToken,
        ) -> Outcome<RunOutput> {
            Outcome::Failed {
                failure: Failure::new(FailureKind::Spawn, "No such file or directory"),
                partial: None,
            }
        }
    }
    let (mut editor, rx) = make_editor(
        &project,
        "app.py",
        "orig\n",
        &state,
        Arc::new(MissingProcess),
    );
    editor.feed_text(":format<cr>");
    pump_until(&mut editor, &rx, |e| e.message().contains("No such file"));
    assert_eq!(editor.buf().text().to_string(), "orig\n");
}
