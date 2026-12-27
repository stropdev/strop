//! Golden frames for terminal panes in TERMINAL and NORMAL modes (#1062).
use super::{assert_golden, each, editor, frame, settle_analysis, workspace, Editor, ThemeId};
use strop_git::{GitContext, RepoTarget};
use strop_terminal::model::{Color, Phase, Style};

/// A terminal session in a split below the file, as `Space t` opens it:
/// a fixed launch directory and a small styled transcript, no PTY.
fn terminal_below(editor: &mut Editor) {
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

/// TERMINAL mode (0090 §4, #1062): the child's grid in the lower pane, the
/// `TERMINAL` chip and the escape chord back to the editor keys.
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

/// #1062: TERMINAL key row at 100, 80 and 48 columns — full wording at 100
/// and 80, context dropped before keys at 48, and child titles ignored.
#[test]
fn terminal_key_row_at_design_widths() {
    let plain = Style::default();
    for (columns, rows) in [(100, 30), (80, 24), (48, 16)] {
        let root = workspace();
        let mut editor = editor(&root, ThemeId::Copper);
        editor.fixture_set_git(Some(GitContext {
            repo: RepoTarget::Local {
                workdir: root.path().to_path_buf(),
            },
            head_sha: None,
            head_branch: Some("main".into()),
        }));
        editor.split_document(false, editor.current());
        let doc = editor.terminal_fixture_at(
            strop_workspace::ResourceLocation::local("/work/tally".into()),
            &[
                ("$ cargo --version", plain),
                ("/bin/sh: 1: cargo: not found", plain),
                ("$ ", plain),
            ],
            Phase::Running,
        );
        editor.terminal_fixture_title(doc, "ignored child title");
        editor.feed_text("i");
        let grid = frame(&mut editor, &mut settle_analysis(), (columns, rows));
        let bottom: String = crate::row_symbols(&grid, rows - 1).collect();
        assert!(bottom.contains("TERMINAL"), "{columns}x{rows}: {bottom}");
        assert!(bottom.contains("main"), "{columns}x{rows}: {bottom}");
        assert!(
            !bottom.contains("ignored child title"),
            "{columns}x{rows}: {bottom}"
        );
        if columns == 48 {
            assert!(
                bottom.contains(" ctrl-\\ ctrl-n editor"),
                "{columns}x{rows}: {bottom}"
            );
            assert!(
                !bottom.contains("sh in tally"),
                "{columns}x{rows}: {bottom}"
            );
        } else {
            assert!(bottom.contains("sh in tally"), "{columns}x{rows}: {bottom}");
            assert!(
                bottom.contains(" ctrl-\\ ctrl-n back to the editor keys"),
                "{columns}x{rows}: {bottom}"
            );
        }
        assert_golden(&format!("terminal-keyrow-copper-{columns}x{rows}"), &grid);
    }
}
