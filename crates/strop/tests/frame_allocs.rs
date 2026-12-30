//! Allocations per frame (RFC 2026-11-28 D3, #323): the test build of the
//! binary counts allocator calls per thread, and each view is painted
//! twice and its third frame read — a steady frame with nothing changed.
//! Counts, not time, so the test is deterministic. The shipped binary
//! keeps mimalloc (`main.rs`); only this test build counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use std::path::Path;

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_engine::editor::test_support::git::{
    provide, pump, pump_ready, settle_dives, settle_work,
};
use strop_engine::editor::Editor;
use strop_view::Painter;

const LONG_PATH: &str =
    "crates/strop-engine/src/editor/collections/tests/a_very_long_module_name_for_projection.rs";

const LONG_SUBJECT: &str = "rename the doc, change the logo, add a token, and say in one long subject line why every surface is a block now";

/// `git` with a fixed author, committer and clock: the shas never move.
fn git(root: &Path, args: &[&str], day: u32) {
    let date = format!("2026-11-{day:02}T12:00:00Z");
    let done = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Ada Example")
        .env("GIT_AUTHOR_EMAIL", "ada@example.invalid")
        .env("GIT_COMMITTER_NAME", "Ada Example")
        .env("GIT_COMMITTER_EMAIL", "ada@example.invalid")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

fn source(lines: usize, change: impl Fn(usize) -> Option<String>) -> String {
    (1..=lines)
        .map(|n| change(n).unwrap_or_else(|| format!("    let value_{n} = compute({n});\n")))
        .collect()
}

/// base → a branch of two commits merged back over a main commit → one
/// commit that changes `src/lib.rs` in two places, changes a binary file
/// and adds a file with a 90-cell path, under a 111-cell subject.
fn history() -> (tempfile::TempDir, Editor) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"], 1);
    git(root, &["config", "commit.gpgsign", "false"], 1);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), source(60, |_| None)).unwrap();
    std::fs::write(root.join("notes.md"), "# notes\n").unwrap();
    std::fs::write(root.join("logo.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
    git(root, &["add", "."], 1);
    git(
        root,
        &["commit", "-qm", "base: the first commit of the project"],
        1,
    );
    git(root, &["checkout", "-qb", "feature/surfaces"], 2);
    std::fs::write(root.join("notes.md"), "# notes\n\none token\n").unwrap();
    git(root, &["commit", "-qam", "layout: one token"], 2);
    std::fs::write(
        root.join("notes.md"),
        "# notes\n\none token\nthree places\n",
    )
    .unwrap();
    git(
        root,
        &[
            "commit",
            "-qam",
            "surfaces: parse tokens in three places with care",
        ],
        3,
    );
    git(root, &["checkout", "-q", "main"], 4);
    std::fs::write(root.join("README.md"), "# strop\n").unwrap();
    git(root, &["add", "README.md"], 4);
    git(root, &["commit", "-qm", "notes: main moved on"], 4);
    git(
        root,
        &[
            "merge",
            "-q",
            "--no-ff",
            "feature/surfaces",
            "-m",
            "Merge branch 'feature/surfaces'",
        ],
        5,
    );
    let changed = source(61, |n| match n {
        2 => Some("    let second = compute(2);\n".into()),
        59 => Some("    let token_59 = parse_token(input, 59);\n".into()),
        61 => Some("    let token_61 = parse_token(input, 61);\n".into()),
        _ => None,
    });
    std::fs::write(root.join("src/lib.rs"), changed).unwrap();
    std::fs::write(root.join("logo.bin"), [0u8, 9, 9, 9, 0, 255, 7]).unwrap();
    let long = root.join(LONG_PATH);
    std::fs::create_dir_all(long.parent().unwrap()).unwrap();
    std::fs::write(&long, "// projection updates\n").unwrap();
    git(root, &["add", "."], 6);
    git(root, &["commit", "-qm", LONG_SUBJECT], 6);
    use strop_engine::editor::test_support::git as provided;
    let caps = strop_host::cap::mint_host_caps();
    provide(std::sync::Arc::new(strop_host::git::LocalGit::new(
        caps.clone(),
    )));
    provided::provide_runtime(strop_host::worker::runtime());
    provided::provide_local_fs(strop_host::fs::local_fs_port(&caps));
    provided::provide_lsp_host(strop_host::lsp::host_port(&caps));
    provided::provide_picker_io(strop_host::picker::port(&caps));
    let editor = strop_engine::editor::test_support::git::editor_in(root, "src/lib.rs");
    (dir, editor)
}

thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

/// `System`, counting every allocation and reallocation on the calling
/// thread.
struct Counting;

fn bump() {
    // `try_with`: a thread being torn down has no counter, and a const,
    // destructor-free thread local never allocates on first use.
    let _ = CALLS.try_with(|calls| calls.set(calls.get() + 1));
}

// SAFETY: every method forwards to `System` with the caller's own
// arguments, so `System`'s contract is the contract; the counter is a
// const thread-local `Cell` and never allocates or unwinds.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: forwarded unchanged (see the impl).
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: forwarded unchanged (see the impl).
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged (see the impl).
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: forwarded unchanged (see the impl).
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Allocator calls `run` makes on this thread.
fn allocations(run: impl FnOnce()) -> u64 {
    let before = CALLS.with(Cell::get);
    run();
    CALLS.with(Cell::get) - before
}

const COLUMNS: u16 = 160;
const ROWS: u16 = 50;

/// What one steady frame of a view allocates: painting the panes alone,
/// and the whole frame (preparation, paint, ratatui's diff).
struct Counts {
    panes: u64,
    frame: u64,
}

fn steady(editor: &mut Editor) -> Counts {
    let mut terminal = Terminal::new(TestBackend::new(COLUMNS, ROWS)).unwrap();
    let mut painter = Painter::new();
    for _ in 0..2 {
        terminal
            .draw(|frame| {
                strop_server::draw(editor, &mut painter, frame);
            })
            .unwrap();
    }
    let frame = allocations(|| {
        terminal
            .draw(|frame| {
                strop_server::draw(editor, &mut painter, frame);
            })
            .unwrap();
    });
    let mut panes = 0;
    terminal
        .draw(|frame| {
            let area = frame.area();
            editor.prepare_view(strop_engine::view::ViewGeometry {
                columns: area.width,
                rows: area.height,
            });
            let view = strop_engine::editor::paint_view::view(editor);
            panes = allocations(|| painter.paint_panes(&view, frame));
        })
        .unwrap();
    Counts { panes, frame }
}

/// The views of the frame scenario, on the golden history repository:
/// `src/lib.rs` is highlighted Rust taller than the screen.
fn view(scene: impl FnOnce(&mut Editor)) -> Counts {
    let (_root, mut editor) = history();
    editor.wait_analysis();
    scene(&mut editor);
    editor.wait_analysis();
    steady(&mut editor)
}

fn prose(editor: &mut Editor) {
    let text: String = (0..400)
        .map(|n| format!("Paragraph {n} says what the editor does, in plain words that run on past the middle of a wide terminal row.\n"))
        .collect();
    let path = editor.cwd().join("notes.txt");
    std::fs::write(&path, text).unwrap();
    editor.feed_text(":e notes.txt\r");
    editor.wait_io().unwrap();
}

fn blame(editor: &mut Editor) {
    editor.feed_text(" gB");
    pump_ready(editor, |e| e.blame_gutter_for(e.first_doc()).is_some());
}

fn split(editor: &mut Editor) {
    editor.feed_text("5j");
    editor.split(true, None);
}

fn help(editor: &mut Editor) {
    editor.feed_text(" ?");
}

fn status(editor: &mut Editor) {
    std::fs::write(editor.cwd().join("notes.md"), "# notes\n\nchanged\n").unwrap();
    editor.feed_text(" gg");
    settle_work(editor);
    editor.feed_text("=");
    settle_work(editor);
}

fn log(editor: &mut Editor) {
    editor.feed_text(" gl");
    pump(editor);
}

fn commit_files(editor: &mut Editor) {
    log(editor);
    editor.feed(strop_core::frontend_input::Key::Enter);
    settle_dives(editor);
}

fn folder(editor: &mut Editor) {
    for n in 0..60 {
        std::fs::write(
            editor.cwd().join(format!("src/module_{n:02}.rs")),
            "// a module\n",
        )
        .unwrap();
    }
    editor.feed_text(":e src<cr>");
    editor.wait_io().unwrap();
}

/// A steady frame's ceiling (RFC 2026-11-28 D3, #312).
enum Ceiling {
    /// A file buffer: its panes allocate nothing (a split's title rules
    /// included), the whole frame at most [`FRAME`].
    File,
    /// A decorated surface: its rows carry their own styled text, at most
    /// [`PER_ROW`] allocations a visible row, and the frame [`FRAME`] more.
    Decorated,
}

/// The whole frame of a file buffer: preparation, the modeline, ratatui.
const FRAME: u64 = 64;
/// A decorated row's styled text.
const PER_ROW: u64 = 16;

#[test]
fn a_steady_frame_stays_inside_its_allocation_ceiling() {
    type Scene = fn(&mut Editor);
    let views: [(&str, Scene, Ceiling); 9] = [
        ("file", |_| {}, Ceiling::File),
        ("prose", prose, Ceiling::File),
        ("blame gutter", blame, Ceiling::File),
        ("split", split, Ceiling::File),
        ("help", help, Ceiling::Decorated),
        ("status", status, Ceiling::Decorated),
        ("log", log, Ceiling::Decorated),
        ("commit files", commit_files, Ceiling::Decorated),
        ("folder", folder, Ceiling::Decorated),
    ];
    let mut report = String::new();
    let mut over = Vec::new();
    for (name, scene, ceiling) in views {
        let counts = view(scene);
        report.push_str(&format!(
            "{name}: panes {} frame {}\n",
            counts.panes, counts.frame
        ));
        let (panes, frame) = match ceiling {
            Ceiling::File => (0, FRAME),
            Ceiling::Decorated => {
                let rows = PER_ROW * u64::from(ROWS);
                (rows, rows + FRAME)
            }
        };
        if counts.panes > panes || counts.frame > frame {
            over.push(name);
        }
    }
    assert!(over.is_empty(), "over the ceiling: {over:?}\n{report}");
}
