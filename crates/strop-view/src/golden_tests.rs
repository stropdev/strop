//! Golden frames for every surface in 0088 §5, in `copper` and `copper-light`
//! at 140×40 and 80×24. Scenes drive the engine through its public
//! surface and paint through the same `paint` the other render tests
//! use; the goldens live beside this file under `golden/`.
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_core::theme::ThemeId;
use strop_core::Buffer;

use super::golden::assert_golden;
use crate::editor::Editor;

pub(super) const SIZES: [(u16, u16); 2] = [(140, 40), (80, 24)];
pub(super) const THEMES: [ThemeId; 2] = [ThemeId::Copper, ThemeId::CopperLight];

const SOURCE: &[&str] = &[
    "//! The modeline: one quiet row at the bottom edge.",
    "//!",
    "//! Every width is a display cell, never a character.",
    "",
    "use std::path::Path;",
    "",
    "/// Gather the row.",
    "pub struct Modeline {",
    "    chip: String,",
    "    dirty: bool,",
    "    line: usize,",
    "}",
    "",
    "impl Modeline {",
    "    fn gather(path: &Path, line: usize) -> Self {",
    "        let chip = format!(\" {} \", \"NORMAL\");",
    "        // the filename must survive truncation",
    "        Self { chip, dirty: path.exists(), line }",
    "    }",
    "}",
];

pub(super) fn workspace() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("src/render")).unwrap();
    std::fs::create_dir_all(root.path().join("docs")).unwrap();
    let mut source = SOURCE.join("\n");
    source.push('\n');
    std::fs::write(root.path().join("src/render/statusline.rs"), source).unwrap();
    std::fs::write(
        root.path().join("src/render/mod.rs"),
        "//! Rendering root.\npub mod statusline;\n\npub fn render() {\n    statusline::render();\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("docs/remote.md"),
        "# Remote\n\nThe modeline identifies the endpoint.\n\nThe modeline names the fixed root.\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("README.md"),
        "# strop\n\nA modal text editor with Vim's keys.\n",
    )
    .unwrap();
    root
}

pub(super) fn editor(root: &tempfile::TempDir, theme: ThemeId) -> Editor {
    let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
    editor.set_theme(theme);
    editor
        .open_fixture(&root.path().join("src/render/statusline.rs"))
        .unwrap();
    editor.wait_analysis();
    editor
}

/// How a scene lets admitted work (syntax analysis, previews) settle
/// between the first paint and the recorded one.
pub(super) type Settle = Box<dyn FnMut(&mut Editor)>;

pub(super) fn settle_analysis() -> Settle {
    Box::new(|editor| editor.wait_analysis())
}

/// Pickers: the preview read and its analysis both settle before the
/// recorded paint, so no golden pins a `loading…` placeholder.
fn settle_picker() -> Settle {
    Box::new(|editor| {
        editor.wait_previews();
        editor.wait_analysis();
    })
}

pub(super) fn frame(
    editor: &mut Editor,
    settle: &mut Settle,
    (columns, rows): (u16, u16),
) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    settle(editor);
    terminal
        .draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn each(name: &str, scene: impl Fn(&mut Editor) -> Settle) {
    for theme in THEMES {
        for size in SIZES {
            let root = workspace();
            let mut editor = editor(&root, theme);
            let mut settle = scene(&mut editor);
            let grid = frame(&mut editor, &mut settle, size);
            assert_golden(
                &format!("{name}-{}-{}x{}", theme.name(), size.0, size.1),
                &grid,
            );
        }
    }
}

/// 0091 B10: the first screen a new user reads, pinned — every line on
/// it must be true of the binary.
#[test]
fn welcome_card() {
    for theme in THEMES {
        for size in SIZES {
            let root = workspace();
            let mut editor = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
            editor.set_theme(theme);
            let grid = frame(&mut editor, &mut settle_analysis(), size);
            assert_golden(
                &format!("welcome-{}-{}x{}", theme.name(), size.0, size.1),
                &grid,
            );
        }
    }
}

#[test]
fn copper_palettes_on_source_and_selection() {
    for theme in [ThemeId::Copper, ThemeId::CopperLight] {
        let root = workspace();
        let mut editor = editor(&root, theme);
        editor.feed_text("9jVj");
        let grid = frame(&mut editor, &mut settle_analysis(), (80, 24));
        assert_golden(&format!("visual-{}-80x24", theme.name()), &grid);
    }
}

#[test]
fn editor_and_statusline() {
    each("editor", |editor| {
        editor.feed_text("9j");
        settle_analysis()
    });
}

#[test]
fn echo_row() {
    each("echo", |editor| {
        editor.feed_text("9j");
        editor.set_message("unsaved changes — :e! to force");
        settle_analysis()
    });
}

/// B5: a refusal longer than the row wraps (at most three rows, then
/// clips) instead of losing its tail to `…` on the first row.
#[test]
fn echo_row_wraps() {
    each("echo-wrapped", |editor| {
        editor.feed_text("9j");
        editor.set_message(
            "terminal refused: this buffer belongs to ssh://build-host/srv/project and a remote \
             terminal needs an admitted worker on that host — run :remote worker to admit one, or \
             :terminal-local for a shell on this machine; the full text of every message stays in \
             :messages after the echo row moves on",
        );
        settle_analysis()
    });
}

/// 0090 §3: opening a file with an earlier session's draft asks first.
#[test]
fn recovery_offer() {
    each("recovery", |editor| {
        let path = editor.buf().path.clone().unwrap();
        editor.fixture_recovery_draft(&path, "//! a draft\n");
        editor.open_fixture(&path).unwrap();
        assert!(editor.recovery_offer().is_some());
        settle_analysis()
    });
}

/// 0095 §4: `:` from Visual opens with the selection's range typed.
#[test]
fn ex_line_from_visual() {
    each("ex-visual", |editor| {
        editor.feed_text("7jVjjj:");
        settle_analysis()
    });
}

#[test]
fn split() {
    each("split", |editor| {
        editor.feed_text("5j");
        editor.split(true, None);
        editor.feed_text("3j");
        settle_analysis()
    });
}

/// 0103 §5.4: stacked panes, the lower one active — the inactive title
/// on row 0 and the active one mid-screen, one row per boundary.
#[test]
fn split_stacked() {
    each("split-stacked", |editor| {
        editor.feed_text("5j");
        editor.split(false, None);
        editor.focus_pane(1);
        editor.feed_text("3j");
        settle_analysis()
    });
}

/// 0103 §5.3: three side by side, the middle active; two junctions.
#[test]
fn split_three() {
    each("split-three", |editor| {
        editor.split(true, None);
        editor.split(true, None);
        editor.focus_pane(1);
        editor.feed_text("2j");
        settle_analysis()
    });
}

/// 0104 §6 (a): the owner's case — `:sp` then `:vs` divides the lower pane
/// only; the divider starts at the lower titles with `┬`.
#[test]
fn split_nested() {
    each("split-nested", |editor| {
        editor.feed_text(":sp<cr>:vs<cr>");
        settle_analysis()
    });
}

/// 0104 §6 (b): an L — a stacked title leaves the divider in a `├`.
#[test]
fn split_ell() {
    each("split-ell", |editor| {
        editor.feed_text(":vs<cr>:sp<cr>");
        settle_analysis()
    });
}

/// 0104 §6 (c): four ways — two dividers meet in a `┼`.
#[test]
fn split_grid() {
    each("split-grid", |editor| {
        editor.feed_text(":sp<cr><c-w>k:vs<cr><c-w>j:vs<cr>");
        settle_analysis()
    });
}

/// 0104 §6 (d): three over two — the upper dividers end on the lower
/// title rule in `┴`.
#[test]
fn split_offset() {
    each("split-offset", |editor| {
        editor.feed_text(":sp<cr>:vs<cr><c-w>k:vs<cr>:vs<cr>");
        settle_analysis()
    });
}

/// 0107 §5.5: two files side by side, the second focused — the titles
/// are as ever, and the one modeline's breadcrumb is the focused file's.
#[test]
fn split_scope() {
    each("split-scope", |editor| {
        editor.feed_text("16G");
        editor.split(true, None);
        editor.focus_pane(1);
        editor.feed_text(":e src/render/mod.rs\r");
        editor.wait_io().unwrap();
        editor.feed_text("5G");
        Box::new(|editor| editor.wait_symbols())
    });
}

/// 0103 §5.5: a file beside a collection, the collection active — the
/// light frame, the heavy seams and the bands at once.
#[test]
fn split_collection() {
    each("split-collection", |editor| {
        editor.split(true, None);
        editor.focus_pane(1);
        editor.open_search(false);
        editor.paste_bracketed("modeline");
        editor.wait_picker();
        editor.feed(strop_core::frontend_input::Key::CtrlO);
        editor.wait_io().unwrap();
        settle_analysis()
    });
}

#[test]
fn files_picker() {
    each("files", |editor| {
        editor.open_picker(strop_picker::Listing::Files);
        editor.wait_picker();
        editor.paste_bracketed("mod");
        editor.wait_picker();
        settle_picker()
    });
}

#[test]
fn files_picker_orders_and_labels_open_files_at_every_design_width() {
    for (columns, rows) in [(140, 40), (100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let mut editor = editor(&root, ThemeId::Copper);
        editor.feed_text("A!<esc>");
        assert!(editor.buf().is_dirty());
        for name in ["src/render/mod.rs", "README.md"] {
            editor.open_fixture(&root.path().join(name)).unwrap();
        }
        editor.open_picker(strop_picker::Listing::Files);
        editor.wait_picker();
        let grid = frame(&mut editor, &mut settle_picker(), (columns, rows));
        let first: String = crate::row_symbols(&grid, 3).collect();
        assert!(
            first.contains("mod.rs") && first.contains("open · last"),
            "{first}"
        );
        let second: String = crate::row_symbols(&grid, 4).collect();
        assert!(
            second.contains("statusline.rs") && second.contains("open ●"),
            "{second}"
        );
        assert_golden(&format!("files-open-copper-{columns}x{rows}"), &grid);
    }
}

/// 0106: one folder column per list; a name too wide for it stands alone.
#[test]
fn files_picker_columns() {
    each("files-columns", |editor| {
        editor.open_picker(strop_picker::Listing::Files);
        editor.wait_picker();
        editor.picker_reset_fixture();
        let paths = [
            "Makefile",
            "src/main.rs",
            "src/render/mod.rs",
            "src/render/statusline.rs",
            "crates/strop-engine/src/editor/changes/review/render.rs",
            "docs/remote.md",
            "plans/0081-product-coherence-and-workspace-experience-handoff.md",
            "crates/strop-view/src/golden/collection-blocks-vellum-200x50.golden",
            "notes/a-file-name-that-is-longer-than-the-whole-row-of-the-list-and-is-cut.md",
        ];
        editor.picker_items_fixture(
            paths
                .iter()
                .map(|path| strop_picker::Item {
                    badge: None,
                    text: (*path).into(),
                    payload: strop_picker::Payload::File((*path).into()),
                    facts: Default::default(),
                })
                .collect(),
        );
        editor.feed(strop_core::frontend_input::Key::Down);
        editor.feed(strop_core::frontend_input::Key::Down);
        settle_picker()
    });
}

#[test]
fn grep_picker() {
    each("grep", |editor| {
        editor.open_search(false);
        editor.paste_bracketed("modeline");
        editor.wait_picker();
        settle_picker()
    });
}

/// 0093 §3.7: the status row appears under the field once a toggle
/// leaves the default, in words, and the list is what the toggles admit.
#[test]
fn grep_picker_toggled() {
    each("grep-toggled", |editor| {
        editor.open_search(false);
        editor.paste_bracketed("render");
        for letter in ['c', 'w'] {
            editor.feed(strop_core::frontend_input::Key::Alt(letter));
        }
        editor.wait_picker();
        settle_picker()
    });
}

/// 0093 §5 (0091 B8): a location list reads `path:line  source`, the
/// open buffer's text winning over the disk's.
#[test]
fn locations_picker() {
    each("locations", |editor| {
        let root = editor.cwd().to_path_buf();
        let places = [
            (root.join("src/render/statusline.rs"), 2),
            (root.join("src/render/mod.rs"), 3),
            (root.join("src/render/mod.rs"), 4),
        ];
        let sources = places
            .iter()
            .map(|(path, line)| {
                let text = std::fs::read_to_string(path).unwrap();
                text.lines().nth(*line).unwrap().to_owned()
            })
            .collect();
        editor.locations_fixture(&places, sources);
        settle_picker()
    });
}

/// 0109 decision 7: the symbols list names the filters it takes, read
/// from its schema, under an empty field; the footer says where the
/// rest are.
#[test]
fn symbols_picker_filters() {
    each("symbols-filters", |editor| {
        editor.feed_text(" s");
        editor.wait_symbols();
        editor.wait_picker();
        settle_picker()
    });
}

/// 0109 decision 3: an unknown kind is a located error under the word,
/// with its correction; the list stays as it was.
#[test]
fn symbols_picker_unknown_kind() {
    each("symbols-unknown-kind", |editor| {
        editor.feed_text(" s");
        editor.wait_symbols();
        editor.wait_picker();
        editor.paste_bracketed("kind:fnc gather");
        editor.wait_picker();
        settle_picker()
    });
}

#[test]
fn help() {
    each("help", |editor| {
        editor.feed_text(" ?");
        settle_analysis()
    });
}

/// 0112: overflow rows, chords, separators and the modeline's section.
#[test]
fn help_windows() {
    each("help-windows", |editor| {
        editor.feed_text(" ?");
        editor.feed_text(":help windows\r");
        settle_analysis()
    });
}

/// 0112: usage tails, placeholders, the command-line keys.
#[test]
fn help_commands() {
    each("help-commands", |editor| {
        editor.feed_text(" ?");
        editor.feed_text(":help commands\r");
        settle_analysis()
    });
}

#[test]
fn which_key() {
    each("which-key", |editor| {
        editor.feed_text(" ");
        settle_analysis()
    });
}

/// #289: the Visual `Space g` card lists exactly what Visual dispatches.
#[test]
fn which_key_visual_git() {
    each("which-key-visual-git", |editor| {
        editor.feed_text("Vj g");
        settle_analysis()
    });
}

#[test]
fn completion() {
    each("completion", |editor| {
        // completion needs the app event channel; analysis then settles
        // through it rather than the local fixture channel
        let (sender, receiver) = strop_engine::editor::events::channel();
        editor.connect_events(strop_engine::editor::events::TestLane::arc(sender));
        editor.feed_text("Goi    let ch<c-n>");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while editor
            .completion_menu()
            .is_none_or(|menu| menu.selected().is_none())
        {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!remaining.is_zero(), "completion never became selectable");
            editor.handle_app_event(receiver.recv_timeout(remaining).unwrap());
        }
        Box::new(move |editor| {
            while editor.analysis_pending() {
                let event = receiver
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .expect("analysis settles through the app channel");
                editor.handle_app_event(event);
            }
        })
    });
}

/// A terminal session in a split below the file, as `Space t` opens it:
/// a fixed launch directory and a small styled transcript, no PTY.
fn terminal_below(editor: &mut Editor) {
    use strop_terminal::model::{Color, Phase, Style};
    let plain = Style::default();
    let green = Style {
        foreground: Color::Indexed(2),
        ..plain
    };
    let bold = Style {
        bold: true,
        ..plain
    };
    editor.split_document(false, editor.current());
    editor.terminal_fixture_at(
        strop_workspace::ResourceLocation::local("/work".into()),
        &[
            ("$ cargo test", bold),
            ("   Compiling demo v0.1.0", plain),
            ("running 3 tests", plain),
            ("test render::chip ... ok", green),
            ("test render::echo ... ok", green),
            ("test result: ok. 3 passed", green),
            ("$ ", plain),
        ],
        Phase::Running,
    );
}

fn ctrl_key(editor: &mut Editor, ch: char) {
    use strop_core::frontend_input::{Input, KeyCode, KeyEvent, Modifiers};
    let code = KeyCode::Char(ch);
    editor.handle_app_event(strop_engine::editor::events::Request::Input(Input::Key(
        KeyEvent {
            code,
            modifiers: Modifiers {
                control: true,
                ..Default::default()
            },
            ..KeyEvent::press(code)
        },
    )));
}

/// TERMINAL mode (0090 §4): the child's grid in the lower pane, the
/// `TERMINAL` chip and the one escape chord as the hint.
#[test]
fn terminal_mode() {
    each("terminal", |editor| {
        terminal_below(editor);
        editor.feed_text("i");
        settle_analysis()
    });
}

/// NORMAL on the same buffer: a numbered, read-only live transcript with
/// the cursor at the top, plain `NORMAL` chip, no `[RO]`, no hint.
#[test]
fn terminal_normal_mode() {
    each("terminal-normal", |editor| {
        terminal_below(editor);
        editor.feed_text("i");
        ctrl_key(editor, '\\');
        ctrl_key(editor, 'n');
        editor.feed_text("gg");
        settle_analysis()
    });
}

/// 0097 §3.1: straight after `Ctrl-O` with the bar on the second hit. The
/// title says what was searched, each card counts its hits, and the cursor
/// is on that hit's matched text.
#[test]
fn collected_search() {
    each("collected", |editor| {
        editor.open_search(false);
        editor.paste_bracketed("modeline");
        editor.wait_picker();
        editor.feed(strop_core::frontend_input::Key::Down);
        editor.feed(strop_core::frontend_input::Key::CtrlO);
        editor.wait_io().unwrap();
        settle_analysis()
    });
}

/// 0094 §3.1: the collection after an edit through it. The edited excerpt
/// shows the new text, its card is marked modified, and the chip reads
/// NORMAL without `[RO]`: it is an editing surface.
#[test]
fn editable_collection() {
    each("collection", |editor| {
        editor.open_search(false);
        editor.paste_bracketed("modeline");
        editor.wait_picker();
        editor.feed(strop_core::frontend_input::Key::CtrlO);
        editor.wait_io().unwrap();
        editor.feed_text("/identifies<cr>x");
        settle_analysis()
    });
}

#[test]
fn replace_fields() {
    each("replace-empty", |editor| {
        editor.feed_text(" Rmodeline");
        editor.wait_picker();
        editor.feed_text("<tab>");
        settle_picker()
    });
    each("replace-excluded", |editor| {
        editor.feed_text(" Rmodeline");
        editor.wait_picker();
        editor.feed_text("<tab>status<c-x>");
        settle_picker()
    });
}

#[test]
fn replace_ambiguous() {
    let root = workspace();
    std::fs::write(root.path().join("retry.txt"), "retry request\n").unwrap();
    let mut editor = editor(&root, ThemeId::Copper);
    editor.feed_text(" Rretry AND request");
    editor.wait_picker();
    editor.feed_text("<tab>attempt");
    let grid = frame(&mut editor, &mut settle_picker(), (48, 12));
    assert_golden("replace-ambiguous-copper-48x12", &grid);
}

fn replace_review(editor: &mut Editor) {
    editor.open_search(true);
    editor.paste_bracketed("modeline");
    editor.wait_picker();
    editor.feed(strop_core::frontend_input::Key::Tab);
    editor.paste_bracketed("status row");
    editor.feed(strop_core::frontend_input::Key::Enter);
    editor.wait_io().unwrap();
}

/// 0094 §3.2: the review a project replace opens — the diff, and the one
/// key that applies it.
#[test]
fn review() {
    each("review", |editor| {
        replace_review(editor);
        settle_analysis()
    });
}

/// After Enter, return to the original file with a receipt and a way back.
#[test]
fn review_applied() {
    each("review-applied", |editor| {
        replace_review(editor);
        editor.feed(strop_core::frontend_input::Key::Enter);
        editor.wait_io().unwrap();
        settle_analysis()
    });
}

/// 0094 §3.4: `Space a` on a source line with a diagnostic lists the
/// language server's fixes and nothing about files.
#[test]
fn actions_on_a_source_buffer() {
    each("actions", |editor| {
        editor.feed_text("8j");
        editor.fixture_insert_diagnostics(
            editor.current(),
            crate::editor::DocumentDiagnostics {
                revision: editor.buf().revision(),
                items: vec![strop_lsp::ResolvedDiag {
                    line: strop_core::id::LineIndex::new(8),
                    col: strop_core::id::ByteColumn::new(4),
                    severity: strop_lsp::Severity::Warning,
                    end_line: strop_core::id::LineIndex::new(8),
                    end_col: strop_core::id::ByteColumn::new(8),
                    message: "field `chip` is never read".into(),
                }],
            },
        );
        editor.fixture_code_actions(&[
            "Remove unused field `chip`",
            "Prefix with an underscore: `_chip`",
            "Allow `dead_code` on this struct",
        ]);
        editor.wait_picker();
        settle_picker()
    });
}

/// 0091 B2: the `:s` card with a change far to the right of a long line.
/// Both rows are cut to the same window, on the change.
#[test]
fn substitute_card() {
    each("substitute", |editor| {
        editor.fixture_insert(
            0,
            "const LABELS: &[&str] = &[\"alpha\", \"beta\", \"gamma\", \"delta\", \"epsilon\", \
             \"zeta\", \"eta\", \"theta\", \"iota\", \"kappa\", \"lambda\", \"mu\", \"nu\", \
             \"xi\", \"omicron\", \"modeline\", \"rho\"];\n",
        );
        editor.feed_text(":%s/modeline/statusline/g");
        settle_analysis()
    });
}

/// 0102: a folder is a buffer of names. Scenes list `docs/` (a relative
/// folder, so no temporary path reaches the frame).
fn folder(editor: &mut Editor) {
    let docs = editor.cwd().join("docs");
    std::fs::create_dir_all(docs.join("guide")).unwrap();
    std::fs::write(docs.join("notes.txt"), "notes\n").unwrap();
    std::fs::write(docs.join(".draft.md"), "").unwrap();
    editor.feed_text(":e docs<cr>");
    editor.wait_io().unwrap();
}

#[test]
fn folder_listing() {
    each("folder", |editor| {
        folder(editor);
        settle_analysis()
    });
}

#[test]
fn folder_empty() {
    each("folder-empty", |editor| {
        folder(editor);
        editor.feed(strop_core::frontend_input::Key::Enter);
        editor.wait_io().unwrap();
        settle_analysis()
    });
}

#[test]
fn folder_filtered() {
    each("folder-filter", |editor| {
        folder(editor);
        editor.feed_text(":filter md<cr>");
        editor.wait_io().unwrap();
        settle_analysis()
    });
}

/// Each edited row says what `:w` will do with it.
fn folder_edits(editor: &mut Editor) {
    folder(editor);
    // rename remote.md, copy notes.txt, add a folder, delete .draft.md
    editor.feed_text("Gccremote-notes.md<esc>kyypccnotes-copy.txt<esc>Gonew/<esc>ggjdd");
}

#[test]
fn folder_pending() {
    each("folder-pending", |editor| {
        folder_edits(editor);
        settle_analysis()
    });
}

/// `:w`: the changes, relative to the folder, and the two keys.
#[test]
fn folder_confirm() {
    each("folder-confirm", |editor| {
        folder_edits(editor);
        editor.feed_text(":w<cr>");
        editor.wait_io().unwrap();
        settle_analysis()
    });
}

/// #1036: the current hit has moved past the first match, as in `search`.
#[test]
fn search_fill() {
    each("search-fill", |editor| {
        editor.feed_text("gg/line<cr>n");
        settle_analysis()
    });
}
