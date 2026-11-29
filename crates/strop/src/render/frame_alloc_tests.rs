//! Allocations per frame (RFC 2026-11-28 D3, #323): the test build of the
//! binary counts allocator calls per thread, and each view is painted
//! twice and its third frame read — a steady frame with nothing changed.
//! Counts, not time, so the test is deterministic. The shipped binary
//! keeps mimalloc (`main.rs`); only this test build counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_engine::editor::test_support::git::{pump, pump_ready, settle_dives, settle_work};

use super::golden_block_tests::history;
use crate::editor::Editor;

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
    for _ in 0..2 {
        terminal
            .draw(|frame| crate::render::paint(editor, frame))
            .unwrap();
    }
    let frame = allocations(|| {
        terminal
            .draw(|frame| crate::render::paint(editor, frame))
            .unwrap();
    });
    let mut panes = 0;
    terminal
        .draw(|frame| {
            let area = frame.area();
            editor.prepare_view(strop_engine::editor::prepare::ViewGeometry {
                columns: area.width,
                rows: area.height,
            });
            let t = crate::render::Tokens::new(editor.theme());
            panes = allocations(|| {
                super::buffer::render_panes(editor, &t, frame, area);
            });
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
    /// A file buffer: its panes allocate `panes` times (nothing but the
    /// title rules, which format each document's label), the whole frame
    /// at most [`FRAME`].
    File { panes: u64 },
    /// A decorated surface: its rows carry their own styled text, at most
    /// [`PER_ROW`] allocations a visible row, and the frame [`FRAME`] more.
    Decorated,
}

/// The whole frame of a file buffer: preparation, the modeline, ratatui.
const FRAME: u64 = 64;
/// A decorated row's styled text.
const PER_ROW: u64 = 16;
/// Two panes' title rules (`chrome.rs`) format their labels.
const TITLE_RULES: u64 = 24;

#[test]
fn a_steady_frame_stays_inside_its_allocation_ceiling() {
    type Scene = fn(&mut Editor);
    let views: [(&str, Scene, Ceiling); 9] = [
        ("file", |_| {}, Ceiling::File { panes: 0 }),
        ("prose", prose, Ceiling::File { panes: 0 }),
        ("blame gutter", blame, Ceiling::File { panes: 0 }),
        ("split", split, Ceiling::File { panes: TITLE_RULES }),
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
            Ceiling::File { panes } => (panes, FRAME),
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
