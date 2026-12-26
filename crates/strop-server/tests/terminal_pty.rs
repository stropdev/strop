//! The engine's terminal against a real PTY (#532). The engine reaches a terminal only
//! through the `strop_terminal::port::Host` port and names no I/O crate, so the tests that
//! need a real shell, a real emulator and real child processes live here, where the
//! server's host is wired in.
#![cfg(feature = "terminal")]

use strop_core::frontend_input::{Input, Key, KeyCode, KeyEvent, Modifiers};
use strop_core::id::DocumentId;
use strop_core::theme::ThemeId;
use strop_core::Buffer;
use strop_engine::editor::{DocumentSource, Editor, Mode};
use strop_terminal::model::{Color, Palette, Phase, Rgb};

/// An editor whose terminals run on real PTYs.
fn real_editor(directory: &std::path::Path) -> Editor {
    let mut editor = Editor::new_in(Buffer::from_text("origin"), directory.to_owned());
    strop_server::terminal::install(&mut editor);
    editor
}

fn drain_until(editor: &mut Editor, condition: impl Fn(&Editor) -> bool, what: &str) {
    editor.wait_terminal_until(condition, what);
}

fn live_text(editor: &Editor, document: DocumentId) -> String {
    editor
        .terminal_frame(document)
        .map(|frame| frame.projection.to_string())
        .unwrap_or_default()
}

fn ctrl(code: KeyCode) -> Input {
    Input::Key(KeyEvent {
        code,
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        ..KeyEvent::press(code)
    })
}

fn settle_until(editor: &mut Editor, condition: impl Fn(&Editor) -> bool) {
    editor.wait_terminal_until(condition, "a terminal update");
}

/// The one escape chord: `Ctrl-\ Ctrl-N`.
fn to_normal(editor: &mut Editor) {
    editor.feed_terminal(ctrl(KeyCode::Char('\\')));
    editor.feed_terminal(ctrl(KeyCode::Char('n')));
    assert!(!editor.terminal_input_active());
}

fn line(editor: &Editor) -> usize {
    editor.buf().line_of(editor.head())
}

/// 0058 WK12: the modal terminal's lifecycle rides the namespace's
/// worker end to end — spawn with geometry, fed input, bounded output,
/// an ordered resize the child's own `stty` attests, and a truthful
/// exit — with emulation and presentation still engine-owned.
#[test]
fn terminal_journey_runs_through_the_namespace_worker() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.feed_text(":terminal\r");
    let document = editor.current();
    assert!(matches!(
        editor.doc(document).source,
        DocumentSource::Terminal(_)
    ));
    drain_until(
        &mut editor,
        |editor| matches!(editor.terminal_phase(document), Some(Phase::Running)),
        "the worker-admitted shell",
    );
    editor.feed_terminal(Input::Text("printf 'HI:%s\\n' x\n".into()));
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("HI:x"),
        "the fed command's output",
    );
    // The ordered resize boundary: after it, the child itself reports
    // the new winsize, and the projection keeps parsing truthfully.
    editor.prepare_terminal_geometry(document, 100, 30);
    drain_until(
        &mut editor,
        |editor| {
            editor
                .terminal_frame(document)
                .is_some_and(|frame| frame.geometry.columns == 100 && frame.geometry.rows == 30)
        },
        "the applied resize",
    );
    editor.feed_terminal(Input::Text("stty size\n".into()));
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("30 100"),
        "the child's attestation of the new geometry",
    );
    editor.feed_terminal(Input::Text("exit 3\n".into()));
    drain_until(
        &mut editor,
        |editor| {
            matches!(
                editor.terminal_phase(document),
                Some(Phase::Exited {
                    code: Some(3),
                    signal: None
                })
            )
        },
        "the truthful exit status",
    );
}

/// 0058 WK12 regression: a tiny-write flood (`yes` writes 2 bytes per
/// syscall) coalesces at the worker's pump instead of drowning the
/// bounded stream in per-write chunks — the tail always lands.
#[test]
fn terminal_flood_coalesces_without_losing_the_tail() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.feed_text(":terminal yes | head -c 16384; printf 'FLOOD-DONE\\n'; exit 0\r");
    let document = editor.current();
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("FLOOD-DONE"),
        "the flood completing",
    );
    drain_until(
        &mut editor,
        |editor| {
            matches!(
                editor.terminal_phase(document),
                Some(Phase::Exited { code: Some(0), .. })
            )
        },
        "exit",
    );
}

/// A one-shot command retains its final frame in the terminal document
/// with its exit status; `i` has no child to enter.
#[test]
fn terminal_command_exit_retains_the_final_frame() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.feed_text(":terminal printf 'DONE\\n'; exit 5\r");
    let document = editor.current();
    drain_until(
        &mut editor,
        |editor| {
            matches!(
                editor.terminal_phase(document),
                Some(Phase::Exited {
                    code: Some(5),
                    signal: None
                })
            )
        },
        "the command's exit",
    );
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("DONE"),
        "the final published frame",
    );
    assert!(!editor.terminal_input_active());
    assert!(editor.buf().text().to_string().contains("DONE"));
    editor.feed(Key::Char('i'));
    assert!(!editor.terminal_input_active());
    assert!(editor.message().contains("exited"), "{}", editor.message());
}

#[test]
fn a_started_session_leaves_nothing_in_the_ticket_table() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.launch_terminal("printf READY", false);
    let session = editor.terminal_document(editor.current()).unwrap().session;
    assert!(
        editor.terminal_attached(session) == Some(false),
        "the session arrives with its start ticket, not before"
    );
    drain_until(
        &mut editor,
        |editor| editor.terminal_attached(session) == Some(true),
        "its service",
    );
    assert!(editor.scheduler_idle());
    editor.stop_terminal_session(session);
    drain_until(
        &mut editor,
        |editor| editor.terminal_ended(session),
        "an ended session",
    );
    assert!(editor.scheduler_idle());
}

#[test]
fn keys_typed_while_the_session_starts_reach_the_child_in_order() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.launch_terminal("stty -echo; read a; read b; printf \"GOT:$a-$b\"", false);
    let document = editor.current();
    let session = editor.terminal_document(document).unwrap().session;
    assert!(
        editor.terminal_attached(session) == Some(false),
        "the session has not attached yet"
    );
    editor.feed_text("one\rtwo\r");
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("GOT:one-two"),
        "both lines, in order",
    );
}

#[test]
fn finishing_stops_a_session_and_settles() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.launch_terminal("env PS1='STROP-PTY> ' /bin/sh -i", false);
    let document = editor.current();
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("STROP-PTY>"),
        "the prompt",
    );
    editor.finish_background_work();
    editor
        .settle_terminals(std::time::Duration::from_secs(10))
        .unwrap();
}

#[test]
fn idle_sessions_retheme_during_startup_and_frozen_inspection() {
    // Both capture policies use the same service/publication path. No global
    // theme selection is changed by this test or its parallel neighbors.
    for capture in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let mut editor = real_editor(directory.path());
        editor.set_terminal_capture(capture);
        let command = r"stty -echo; printf '\033[31mI\033[38;2;1;2;3mT\033[mD\033]4;1;rgb:12/34/56\007\033]10;rgb:23/45/67\007\033]11;rgb:34/56/78\007'; read line; printf '\033]104\007\033]110\007\033]111\007'; read line";
        editor.launch_terminal(command, false);
        let first = editor.current();
        editor.launch_terminal(command, false);
        let second = editor.current();
        // Queue while the services can still be starting; both must receive it.
        editor.set_terminal_themes(ThemeId::CopperLight).unwrap();
        let copper_light = Palette::for_theme(ThemeId::CopperLight);
        settle_until(&mut editor, |editor| {
            [first, second].iter().all(|document| {
                editor.terminal_frame(*document).is_some_and(|frame| {
                    frame.projection.to_string().starts_with("ITD")
                        && frame.palette.colors[3] == copper_light.colors[3]
                        && frame.palette.background
                            == Rgb {
                                red: 0x34,
                                green: 0x56,
                                blue: 0x78,
                            }
                })
            })
        });

        editor.switch_to(first);
        editor.seam_release_terminal_input();
        editor.set_head(1);
        let before: Vec<_> = [first, second]
            .iter()
            .map(|document| editor.terminal_frame(*document).unwrap().clone())
            .collect();
        editor.set_terminal_themes(ThemeId::Alder).unwrap();
        let alder = Palette::for_theme(ThemeId::Alder);
        settle_until(&mut editor, |editor| {
            [first, second].iter().all(|document| {
                editor
                    .terminal_frame(*document)
                    .is_some_and(|frame| frame.palette.colors[3] == alder.colors[3])
            })
        });
        for (document, old) in [first, second].iter().zip(before) {
            let frame = editor.terminal_frame(*document).unwrap();
            assert!(frame.revision > old.revision);
            assert_eq!(frame.projection, old.projection);
            assert_eq!(frame.cursor, old.cursor);
            assert_eq!(frame.palette.foreground, old.palette.foreground);
            assert_eq!(frame.palette.background, old.palette.background);
            assert_eq!(frame.palette.colors[1], old.palette.colors[1]);
        }
        // The live buffer took the republished frame; the cursor kept its
        // content position (same text, same stream origin).
        assert_eq!(editor.head(), 1);
        let frame = editor.terminal_frame(first).unwrap();
        let (style, palette) = (frame.cell_at_byte(1).unwrap().style, &frame.palette);
        assert_eq!(
            style.foreground,
            Color::Rgb(Rgb {
                red: 1,
                green: 2,
                blue: 3
            })
        );
        assert_eq!(palette.colors[3], alder.colors[3]);
        assert_eq!(
            palette.colors[1],
            Rgb {
                red: 0x12,
                green: 0x34,
                blue: 0x56
            }
        );
        assert_eq!(
            palette.foreground,
            Rgb {
                red: 0x23,
                green: 0x45,
                blue: 0x67
            }
        );
        assert_eq!(
            palette.background,
            Rgb {
                red: 0x34,
                green: 0x56,
                blue: 0x78
            }
        );
        assert_eq!(editor.terminal_capture_enabled(), capture);
        assert_eq!(editor.private_terminal_view(), !capture);

        editor.set_terminal_themes(ThemeId::Copper).unwrap();
        let dark = Palette::for_theme(ThemeId::Copper);
        settle_until(&mut editor, |editor| {
            [first, second].iter().all(|document| {
                editor
                    .terminal_frame(*document)
                    .is_some_and(|frame| frame.palette.colors[3] == dark.colors[3])
            })
        });

        // Only the explicit child command produces subsequent output: a
        // reset drops the OSC overrides, so the NORMAL view's cell styles
        // resolve through the theme defaults again.
        editor.feed_terminal(Input::Text("reset\n".into()));
        settle_until(&mut editor, |editor| {
            editor
                .terminal_frame(first)
                .is_some_and(|frame| *frame.palette == dark)
        });
        assert_eq!(*editor.terminal_frame(first).unwrap().palette, dark);
    }
}

/// A fixed POSIX shell: a readline shell (bash ≥ 5.1, fish) enables
/// bracketed paste and prints prompts of its own.
fn running_sh(editor: &mut Editor) -> DocumentId {
    editor.feed_text(":terminal exec /bin/sh\r");
    let document = editor.current();
    drain_until(
        editor,
        |editor| matches!(editor.terminal_phase(document), Some(Phase::Running)),
        "shell startup",
    );
    document
}

/// A command that holds the child until the test says go: the child's
/// output is ordered by the test, not by how long the machine takes.
fn wait_for(gate: &std::path::Path) -> String {
    format!("until [ -e '{}' ]; do sleep 0.02; done", gate.display())
}

fn open_gate(gate: &std::path::Path) {
    std::fs::write(gate, "").unwrap();
}

/// 0090 §4 on a real PTY: NORMAL is live — delayed output lands in the
/// buffer without any refresh — and following is the cursor being on
/// the last line: `G` follows a scrolling stream, `k` stops.
#[test]
fn real_pty_normal_view_is_live_and_follows_from_the_last_line() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.seam_set_view_rows(12);
    let document = running_sh(&mut editor);
    let delayed = directory.path().join("delayed");
    editor.feed_terminal(Input::Text(format!(
        "({}; printf 'DELAYED-%s\\n' DONE) &\n",
        wait_for(&delayed)
    )));
    to_normal(&mut editor);
    editor.feed_text("gg");
    assert_eq!(line(&editor), 0);
    open_gate(&delayed);
    drain_until(
        &mut editor,
        |editor| editor.buf().text().to_string().contains("DELAYED-DONE"),
        "delayed output landing in the live buffer",
    );
    assert_eq!(line(&editor), 0, "a cursor off the last line stays put");
    // G: the view follows a stream that scrolls into history. The chord
    // lands mid-stream, as a user's would, so NORMAL starts on the last
    // (bottom) row the child is writing to.
    editor.feed_text("G");
    let last = editor.buf().last_content_line();
    assert_eq!(line(&editor), last);
    editor.feed(Key::Char('i'));
    let stream = directory.path().join("stream");
    editor.feed_terminal(Input::Text(format!(
        "seq 1 40; {}; seq 41 60; printf 'SEQ-%s\\n' DONE\n",
        wait_for(&stream)
    )));
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("\n40"),
        "the stream reaching the bottom row",
    );
    to_normal(&mut editor);
    assert_eq!(line(&editor), editor.buf().last_content_line());
    open_gate(&stream);
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("SEQ-DONE"),
        "the sequence completing",
    );
    assert!(
        editor.buf().last_content_line() > last,
        "the stream grew the buffer"
    );
    assert_eq!(line(&editor), editor.buf().last_content_line());
    // k: stop following; output from a background job grows the buffer
    // below a cursor that keeps its stream position.
    editor.feed(Key::Char('i'));
    let second = directory.path().join("second");
    editor.feed_terminal(Input::Text(format!(
        "({}; seq 61 90; printf 'SEQ2-%s\\n' DONE) &\n",
        wait_for(&second)
    )));
    to_normal(&mut editor);
    editor.feed_text("k");
    let kept = line(&editor);
    let grown = editor.buf().last_content_line();
    open_gate(&second);
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("SEQ2-DONE"),
        "the second sequence completing",
    );
    assert!(editor.buf().last_content_line() > grown);
    assert_eq!(line(&editor), kept);
    assert!(kept < editor.buf().last_content_line());
}

/// 0090 §4: pastes go to the child as every terminal sends them — raw
/// bytes while the child has not negotiated bracketed paste, bracketed
/// once it has. No held paste, no consent ticket.
#[test]
fn real_pty_pastes_are_raw_or_bracketed_by_the_child_mode() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    let document = running_sh(&mut editor);
    editor.feed_terminal(Input::Paste("printf 'PASTED-%s\\n' RAW\n".into()));
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("PASTED-RAW"),
        "a raw multiline paste executing",
    );
    editor.feed_terminal(Input::Text(
        "stty -echo; printf '\\033[?2004h'; printf 'BRACKET-%s\\n' READY; cat -v\n".into(),
    ));
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("BRACKET-READY"),
        "bracketed paste negotiated",
    );
    // The canonical tty hands `cat` whole lines: the newline after the
    // paste releases the bracketed line in one piece.
    editor.feed_terminal(Input::Paste("alpha".into()));
    editor.feed_terminal(Input::Text("\n".into()));
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("^[[200~alpha^[[201~"),
        "the bracketed paste reaching the child",
    );
    assert_eq!(editor.terminal_count(), 1);
}

/// 0090 §4 (0089 B7/T7): a hidden running session makes `:qa` one
/// notice; `:qa!` stops it and quits.
#[test]
fn real_pty_hidden_session_blocks_qa_with_one_notice_until_qa_bang() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    let origin = editor.current();
    let terminal = running_sh(&mut editor);
    assert!(editor.seam_close_buffer(false));
    assert_eq!(editor.current(), origin);
    assert!(editor.terminal_phase(terminal).unwrap().live());

    editor.feed_text(":qa\r");
    assert!(editor.picker().is_none());
    assert!(!editor.should_quit());
    assert_eq!(editor.message(), "1 terminal running — :qa! stops them");
    assert!(editor.terminal_phase(terminal).unwrap().live());

    editor.feed_text(":qa!\r");
    assert!(editor.should_quit());
    drain_until(
        &mut editor,
        |editor| matches!(editor.terminal_phase(terminal), Some(Phase::Exited { .. })),
        "the stopped shell",
    );
}

#[test]
fn real_pty_sessions_number_from_one_per_editor_in_term_names() {
    // 0088 U12: unrelated worker requests (opens, git, discovery) must not
    // leak into the user-facing number — the first terminal is #1.
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    for _ in 0..26 {
        editor.allocate_ticket_id();
    }
    for number in 1..=2 {
        let terminal = running_sh(&mut editor);
        let name = editor.buf().name.clone().unwrap();
        assert!(name.starts_with("term://"), "{name}");
        assert!(
            name.ends_with(&format!("//{number}:exec /bin/sh")),
            "{name}"
        );
        assert_eq!(editor.seam_document_label(terminal, directory.path()), name);
        assert!(editor.seam_close_buffer(false));
    }
}

#[test]
fn real_pty_nested_application_keys_stay_child_owned() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    editor.feed_text(":terminal stty raw -echo; printf 'READY\\n'; cat -v\r");
    let document = editor.current();
    drain_until(
        &mut editor,
        |editor| live_text(editor, document).contains("READY"),
        "raw child startup",
    );
    editor.feed_terminal(Input::Text("\u{1b}\u{3}\u{17}\u{1b}[5~\u{2}\u{6}\n".into()));
    drain_until(
        &mut editor,
        |editor| {
            let output = live_text(editor, document);
            ["^[", "^C", "^W", "^[[5~", "^B", "^F"]
                .iter()
                .all(|expected| output.contains(expected))
        },
        "nested application key output",
    );
    to_normal(&mut editor);
    let output = editor.buf().text().to_string();
    for expected in ["^[", "^C", "^W", "^[[5~", "^B", "^F"] {
        assert!(output.contains(expected), "missing {expected:?}: {output}");
    }
    assert_eq!(editor.terminal_count(), 1);
}

/// 0090 §4: `Space t` opens a new session in a horizontal split below,
/// in TERMINAL mode; re-entry through the alternate buffer lands in
/// NORMAL with the view restored.
#[test]
fn real_pty_space_t_splits_below_in_terminal_mode_and_re_entry_is_normal() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = real_editor(directory.path());
    let origin = editor.current();
    editor.feed_text(" t");
    let (panes, active, outline, first) = editor.seam_panes();
    assert_eq!(panes, 2);
    assert_eq!(active, 1);
    assert_eq!(outline, r#"["col",[1,2]]"#);
    assert_eq!(first, origin);
    let terminal = editor.current();
    assert!(editor.terminal_document(terminal).is_some());
    assert!(editor.terminal_input_active());
    assert!(strop_engine::editor::state_json(&editor).contains("\"mode\":\"TERMINAL\""));
    drain_until(
        &mut editor,
        |editor| matches!(editor.terminal_phase(terminal), Some(Phase::Running)),
        "the split shell",
    );
    editor.feed_terminal(Input::Text("printf 'SPLIT-%s\\n' OK\n".into()));
    drain_until(
        &mut editor,
        |editor| live_text(editor, terminal).contains("SPLIT-OK"),
        "output in the split",
    );
    to_normal(&mut editor);
    editor.feed_text("gg");
    editor.feed(Key::CtrlCaret);
    assert_eq!(editor.current(), origin);
    editor.feed(Key::CtrlCaret);
    assert_eq!(editor.current(), terminal);
    assert!(!editor.terminal_input_active());
    assert_eq!(editor.mode(), Mode::Normal);
    assert_eq!(line(&editor), 0);
    editor.feed(Key::Char('A'));
    assert!(editor.terminal_input_active());
}
