//! Integration tests for the unified multi-file `ExcerptSet` buffer
//! (`#1180`, `#1194`, `#74`, `#85`, `docs/specs/excerpt-set.md`,
//! invariants `EXCERPT-1`, `EXCERPT-2`).

use std::path::Path;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use strop_core::frontend_input::Key;
use strop_core::workspace::ResourceLocation;
use strop_core::Buffer;
use strop_engine::editor::events::{AdmissionRefusal, Completion, Event, Lane};
use strop_engine::editor::excerpt::{
    open_replace_excerpt_set, open_search_excerpt_set, ExcerptOrigin,
};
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

fn make_editor(root: &Path) -> (Editor, mpsc::Receiver<Completion>) {
    let mut editor = Editor::new_in(Buffer::from_text(""), root.to_path_buf());
    editor.set_worker_runtime(strop_host::worker::runtime());
    editor.set_local_fs(strop_host::fs::local_fs_port(
        &strop_host::cap::mint_host_caps(),
    ));
    let (tx, rx) = mpsc::channel();
    editor.connect_events(Arc::new(TestLane(tx)));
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

fn open_file(editor: &mut Editor, rx: &mpsc::Receiver<Completion>, rel: &str) {
    editor.feed_text(&format!(":e {rel}<cr>"));
    pump_until(editor, rx, |e| {
        e.buf()
            .path
            .as_deref()
            .is_some_and(|p| p == Path::new(rel) || p.ends_with(rel))
    });
}

/// EXCERPT-1 + #1194: seam headers refuse accidental deletion (`dd`) while
/// excerpt body lines accept full Vim edits, `x` on a seam header toggles
/// `[x]` <-> `[ ]`, and `gf` opens/jumps to the target file at its source line.
#[test]
fn protected_seams_refuse_edits_while_body_edits_skip_and_gf_work() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.rs");
    let b = dir.path().join("b.rs");
    std::fs::write(&a, "let alpha = 1;\nlet beta = 2;\n").unwrap();
    std::fs::write(&b, "fn one() {}\nfn two() {}\n").unwrap();

    let (mut editor, rx) = make_editor(dir.path());
    open_file(&mut editor, &rx, "a.rs");

    let loc_a = ResourceLocation::local(a.clone());
    let loc_b = ResourceLocation::local(b.clone());
    open_search_excerpt_set(
        &mut editor,
        ExcerptOrigin::SearchCollection,
        "search let",
        vec![(loc_a, 0), (loc_b, 1)],
        0,
    )
    .unwrap();

    let initial = editor.buf().text().to_string();
    assert!(initial.starts_with("[x] a.rs  · 1 hunk\n"));
    assert!(initial.contains("[x] b.rs  · 1 hunk\n"));

    // Seam header line 0 refuses `dd`.
    editor.feed_text("ggdd");
    assert_eq!(
        editor.buf().line_text(0),
        "[x] a.rs  · 1 hunk",
        "protected seam header must refuse dd"
    );

    // `x` on seam header toggles `[x]` -> `[ ]` skipped and back.
    editor.feed_text("ggx");
    assert_eq!(editor.buf().line_text(0), "[ ] a.rs  · skipped");
    editor.feed_text("x");
    assert_eq!(editor.buf().line_text(0), "[x] a.rs  · 1 hunk");

    // Body line 1 (`let alpha = 1;`) accepts full Vim edits.
    editor.feed_text("j0wcegamma<esc>");
    assert_eq!(editor.buf().line_text(1), "let gamma = 1;");

    // `gf` on b.rs body jumps to b.rs line 2 (`fn two() {}`).
    editor.feed_text("5Ggf");
    pump_until(&mut editor, &rx, |e| {
        e.buf()
            .path
            .as_deref()
            .is_some_and(|p| p == b.as_path() || p.ends_with("b.rs"))
    });
    assert_eq!(editor.buf().line_of(editor.head()), 1);
}

/// EXCERPT-1 + #967: `ReplacePreview` pre-applies exact replacement lines;
/// skipping a file leaves it untouched; any revision or disk conflict aborts
/// the ENTIRE cohort with zero partial edits or disk writes.
#[test]
fn atomic_commit_aborts_entire_cohort_on_any_open_or_disk_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let open_path = dir.path().join("open.rs");
    let closed_path = dir.path().join("closed.rs");
    std::fs::write(&open_path, "let old_name = 1;\n").unwrap();
    std::fs::write(&closed_path, "let old_name = 2;\n").unwrap();

    let (mut editor, rx) = make_editor(dir.path());
    open_file(&mut editor, &rx, "open.rs");
    let open_doc = editor.current();

    open_replace_excerpt_set(
        &mut editor,
        "replace old_name -> new_name",
        vec![
            (
                ResourceLocation::local(open_path.clone()),
                vec![(4, 12, "new_name".into())],
            ),
            (
                ResourceLocation::local(closed_path.clone()),
                vec![(4, 12, "new_name".into())],
            ),
        ],
        0,
    )
    .unwrap();

    // Preview already shows exact replacement lines (#967).
    assert!(editor
        .buf()
        .text()
        .to_string()
        .contains("let new_name = 1;"));
    assert!(editor
        .buf()
        .text()
        .to_string()
        .contains("let new_name = 2;"));

    // Mutate unopened disk file externally before `:w` — conflict!
    std::fs::write(&closed_path, "let concurrent_edit = 2;\n").unwrap();
    editor.feed_text(":w<cr>");
    assert!(
        editor.message().contains("aborted"),
        "expected abort message, got: {}",
        editor.message()
    );
    // ZERO partial writes: open buffer still has `old_name`, closed file still has `concurrent_edit`.
    assert_eq!(
        editor.doc(open_doc).buf().text().to_string(),
        "let old_name = 1;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&open_path).unwrap(),
        "let old_name = 1;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_path).unwrap(),
        "let concurrent_edit = 2;\n"
    );

    // Restore disk baseline, then skip `closed.rs` via `x` on its seam (line 3) and `:w`.
    std::fs::write(&closed_path, "let old_name = 2;\n").unwrap();
    editor.feed_text("4Gx");
    assert_eq!(editor.buf().line_text(3), "[ ] closed.rs  · skipped");
    editor.feed_text(":w<cr>");

    assert_eq!(
        editor.doc(open_doc).buf().text().to_string(),
        "let new_name = 1;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&open_path).unwrap(),
        "let new_name = 1;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_path).unwrap(),
        "let old_name = 2;\n",
        "skipped file must stay untouched"
    );
}

/// EXCERPT-2 + #85: single-step cross-file cohort undo (`u`) and redo (`Ctrl-R`)
/// across BOTH an open buffer AND an originally-closed disk file, without
/// stranding any ghost buffer for the originally-closed file.
#[test]
fn cross_file_cohort_undo_and_redo_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let open_path = dir.path().join("open.rs");
    let closed_path = dir.path().join("closed.rs");
    std::fs::write(&open_path, "let foo = 10;\n").unwrap();
    std::fs::write(&closed_path, "let foo = 20;\n").unwrap();

    let (mut editor, rx) = make_editor(dir.path());
    open_file(&mut editor, &rx, "open.rs");
    let open_doc = editor.current();
    let pre_history_index = editor.doc(open_doc).buf().history().witness().current;

    open_replace_excerpt_set(
        &mut editor,
        "replace foo -> bar",
        vec![
            (
                ResourceLocation::local(open_path.clone()),
                vec![(4, 7, "bar".into())],
            ),
            (
                ResourceLocation::local(closed_path.clone()),
                vec![(4, 7, "bar".into())],
            ),
        ],
        0,
    )
    .unwrap();
    let doc_count_with_excerpt = editor.ctl_status().buffers;
    assert_eq!(doc_count_with_excerpt, 2);

    // Commit both files atomically.
    editor.feed_text(":w<cr>");
    assert_eq!(
        editor.doc(open_doc).buf().text().to_string(),
        "let bar = 10;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&open_path).unwrap(),
        "let bar = 10;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_path).unwrap(),
        "let bar = 20;\n"
    );
    assert_eq!(editor.ctl_status().buffers, doc_count_with_excerpt);

    // Single `u` restores BOTH open buffer (exact bytes + history node) AND closed disk file.
    editor.feed(Key::Char('u'));
    assert_eq!(
        editor.doc(open_doc).buf().text().to_string(),
        "let foo = 10;\n"
    );
    assert_eq!(
        editor.doc(open_doc).buf().history().witness().current,
        pre_history_index
    );
    assert_eq!(
        std::fs::read_to_string(&open_path).unwrap(),
        "let foo = 10;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_path).unwrap(),
        "let foo = 20;\n"
    );
    assert_eq!(editor.ctl_status().buffers, doc_count_with_excerpt);

    // Single `Ctrl-R` redoes BOTH files cleanly.
    editor.feed(Key::CtrlR);
    assert_eq!(
        editor.doc(open_doc).buf().text().to_string(),
        "let bar = 10;\n"
    );
    assert_eq!(
        std::fs::read_to_string(&closed_path).unwrap(),
        "let bar = 20;\n"
    );
    assert_eq!(editor.ctl_status().buffers, doc_count_with_excerpt);
}
