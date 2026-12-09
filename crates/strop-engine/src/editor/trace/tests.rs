//! Hermetic replay regressions (R11/R12): real shell/picker preparation
//! and the production Event handlers, recorded on a fixture tape and
//! replayed end to end. No native command ever runs; a missing recorded
//! observation fails the test instead of consulting the host.
use std::io;
use std::rc::Rc;

use strop_core::worker::{Completion, FailureKind, Outcome};
use strop_trace::replay::Tape;

use crate::editor::events::{self, Event, Request};
use crate::editor::picker::PickerEvent;
use crate::editor::shell::ProcessOutput;
use crate::editor::Editor;

use super::drive::{self, Action};
use super::seed::Seed;

fn fixture() -> Editor {
    fixture_with("source\n")
}

fn fixture_with(text: &str) -> Editor {
    let mut editor = Editor::new_in(strop_core::Buffer::from_text(text), "/recorded".into());
    editor.config.completion.enabled = false; // Completion has its own recorded service journey.
    editor.tape = Rc::new(Tape::fixture(|operation, _| match operation {
        "analysis.start" => Ok(serde_json::json!({"Ok": null})),
        _ => Err(io::Error::other("unexpected native observation")),
    }));
    editor.frame_draw = Some(test_frame_draw);
    editor.tape.seed(&Seed::capture(&editor).unwrap()).unwrap();
    editor
}

fn action(editor: &mut Editor, event: impl Into<Event>) {
    let event = event.into();
    let mut tick = editor.tape.now();
    tick.monotonic_ms += 1;
    editor.recorded_action(Action::Event(event), tick).unwrap();
}
/// 0064 §2: focus returns and large jumps restart the cursor fade;
/// small motions keep it steady; the window always closes on the
/// unfaded cursor; the knob disables the feature wholesale; replay
/// reproduces the faded journey exactly.
#[test]
fn cursor_fade_retriggers_only_on_focus_returns_and_large_jumps() {
    let mut editor = fixture_with(&"x\n".repeat(40));
    keys(&mut editor, "j"); // the first action adopts the track mark (Start does live)
    assert_eq!(
        editor.presentation.cursor_fade, None,
        "adopting the mark is no fade"
    );
    keys(&mut editor, "G"); // line 1 → 39, beyond half a screen
    let started = editor
        .presentation
        .cursor_fade
        .expect("a large jump fades the cursor back in");
    assert_eq!(editor.cursor_fade_progress(), Some(0));
    keys(&mut editor, "kk"); // small steps keep the cursor steady
    assert_eq!(editor.presentation.cursor_fade, Some(started));
    action(&mut editor, Request::Focus(true));
    let refocused = editor.presentation.cursor_fade.unwrap();
    assert!(refocused.monotonic_ms > started.monotonic_ms);
    // The window closes: 200 ms later the cursor is unfaded again.
    let mut tick = editor.tape.now();
    tick.monotonic_ms += 200;
    editor.tape.set_tick(tick).unwrap();
    assert_eq!(editor.cursor_fade_progress(), None);
    // The knob disables the feature wholesale.
    editor.presentation.cursor_fade = None;
    editor.config.cursor_fade = false;
    keys(&mut editor, "gg");
    assert_eq!(editor.presentation.cursor_fade, None);
    // Replay reproduces the recorded journey exactly.
    let expected = editor.buf().text().to_string();
    let replayed = replay_fixture(&editor);
    assert_eq!(replayed.buf().text().to_string(), expected);
}

fn keys(editor: &mut Editor, text: &str) {
    for key in strop_core::frontend_input::notation::parse(text) {
        action(
            editor,
            Request::Input(strop_core::frontend_input::Input::Key(key)),
        );
    }
}

fn complete(editor: &mut Editor, command: &str, text: &str) -> Event {
    let ticket = editor
        .shell_requests
        .values()
        .find(|intent| intent.command == command)
        .unwrap()
        .ticket
        .clone();
    events::Completion::Shell(Completion {
        ticket,
        outcome: Outcome::Success(ProcessOutput {
            stdout: text.into(),
            stderr: String::new(),
        }),
    })
    .into()
}

/// The engine's test renderer (0046): deterministic plain-text cells via a
/// TestBackend, with the same observe/check edge the binary's draw has.
/// Cell-grid production itself stays in the binary.
fn test_frame_draw(editor: &mut Editor, columns: u16, rows: u16, _: bool) -> io::Result<()> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(columns, rows))?;
    terminal.draw(|frame| {
        let area = frame.area();
        for (row, line) in editor.buf().text().lines().enumerate() {
            if row >= usize::from(area.height) {
                break;
            }
            let line = line.to_string();
            frame.buffer_mut().set_stringn(
                area.x,
                area.y + row as u16,
                &line,
                usize::from(area.width),
                ratatui::style::Style::default(),
            );
        }
    })?;
    if editor.tape.observes() {
        let buffer = terminal.backend().buffer();
        let cells: Vec<String> = (0..rows)
            .map(|y| (0..columns).map(|x| buffer[(x, y)].symbol()).collect())
            .collect();
        editor
            .tape
            .check(&serde_json::json!({"columns": columns, "rows": rows, "cells": cells}))?;
    }
    Ok(())
}

fn replay_fixture(editor: &Editor) -> Editor {
    editor.tape.finish().unwrap();
    drive::replay(editor.tape.fixture_nodes(), test_frame_draw).unwrap()
}

/// Reordered shell completions: the newest focus wins in both modes, the
/// stale display still lands as its own buffer.
#[test]
fn recorded_reordered_shell_outputs_keep_both_but_only_newest_focus() {
    let mut editor = fixture();
    keys(&mut editor, ":!first<cr>");
    keys(&mut editor, ":!second<cr>");
    let first = complete(&mut editor, "first", "A\n");
    let second = complete(&mut editor, "second", "B\n");
    action(&mut editor, second);
    let focused = editor.current();
    action(&mut editor, first);
    assert_eq!(editor.current(), focused);
    let displayed = editor.buf().text().to_string();
    assert!(displayed.lines().any(|line| line == "B"));
    let replayed = replay_fixture(&editor);
    assert_eq!(replayed.current(), focused);
    assert_eq!(replayed.buf().text().to_string(), displayed);
    assert!(replayed.docs.iter().any(|(_, document)| document
        .buf
        .text()
        .lines()
        .any(|line| line == "A\n")));
    assert!(replayed.shell_requests.is_empty());
}

/// A duplicated wire delivery is applied once, and undo after replay
/// restores the original text.
#[test]
fn duplicate_pipe_completion_is_applied_once_and_replay_undo_restores_original() {
    let mut editor = fixture();
    keys(&mut editor, "V |cat<cr>");
    let event = complete(&mut editor, "cat", "replaced\n");
    let wire = serde_json::to_value(&event).unwrap();
    action(&mut editor, event);
    action(&mut editor, serde_json::from_value::<Event>(wire).unwrap());
    assert_eq!(editor.buf().text().to_string(), "replaced\n");
    keys(&mut editor, "u");
    assert_eq!(editor.buf().text().to_string(), "source\n");
    let replayed = replay_fixture(&editor);
    assert_eq!(replayed.buf().text().to_string(), "source\n");
}

/// A stale picker stream's terminal event cannot end the recorded newer
/// query; the newer stream's items land in both modes.
#[test]
fn stale_picker_terminal_cannot_end_recorded_new_query() {
    use strop_picker::{Item, Payload, PickerMsg};
    let mut editor = fixture();
    keys(&mut editor, " /a");
    let first = editor.picker.as_ref().unwrap().active.clone().unwrap();
    keys(&mut editor, "b");
    let second = editor.picker.as_ref().unwrap().active.clone().unwrap();
    action(
        &mut editor,
        events::Completion::Picker(PickerEvent {
            ticket: first,
            msg: PickerMsg::Finished(Outcome::Success(())),
        }),
    );
    assert!(editor.picker.as_ref().unwrap().picker.streaming);
    action(
        &mut editor,
        events::Completion::Picker(PickerEvent {
            ticket: second.clone(),
            msg: PickerMsg::Items(
                vec![Item {
                    badge: None,
                    text: "matching row".into(),
                    payload: Payload::File("hit".into()),
                    facts: Default::default(),
                }]
                .into(),
            ),
        }),
    );
    action(
        &mut editor,
        events::Completion::Picker(PickerEvent {
            ticket: second,
            msg: PickerMsg::Finished(Outcome::Success(())),
        }),
    );
    let replayed = replay_fixture(&editor);
    let picker = &replayed.picker.as_ref().unwrap().picker;
    assert!(!picker.streaming);
    assert_eq!(picker.items[0].text, "matching row");
}

/// A picker field edited through the real vim grammar records and
/// replays exactly: the tape captures keys pre-dispatch, and the
/// field machine is deterministic, so the same `dw` re-resolves.
#[test]
fn recorded_picker_field_dw_replays() {
    let mut editor = fixture();
    keys(&mut editor, " /one two");
    keys(&mut editor, "<esc>");
    keys(&mut editor, "0dw");
    let live = editor
        .picker
        .as_ref()
        .unwrap()
        .picker
        .input
        .text()
        .to_string();
    assert_eq!(live, "two");
    let replayed = replay_fixture(&editor);
    assert_eq!(
        replayed.picker.as_ref().unwrap().picker.input.text(),
        live,
        "the recorded field dw round-trips through replay"
    );
}

/// Tampering with a recorded request's owner identity fails replay at the
/// gate — before any native launch could have happened.
#[test]
fn changing_recorded_request_identity_fails_before_native_launch() {
    let mut editor = fixture();
    keys(&mut editor, ":!first<cr>");
    editor.tape.finish().unwrap();
    let mut nodes = editor.tape.fixture_nodes();
    let request = nodes
        .iter_mut()
        .find(|node| {
            matches!(node, strop_trace::replay::Node::Request { operation, .. } if operation == "shell.display")
        })
        .expect("shell producer emits request");
    if let strop_trace::replay::Node::Request { arguments, .. } = request {
        *arguments = serde_json::json!({"wrong_owner": true});
    }
    assert!(drive::replay(nodes, test_frame_draw).is_err());
}

/// Frames replay through the same draw and check the recorded cells.
#[test]
fn recorded_frames_replay_the_same_cell_observation() {
    let mut editor = fixture();
    let mut tick = editor.tape.now();
    tick.monotonic_ms += 1;
    editor
        .recorded_action(
            Action::Frame {
                columns: 40,
                rows: 6,
            },
            tick,
        )
        .unwrap();
    keys(&mut editor, "Ax<esc>");
    let mut tick = editor.tape.now();
    tick.monotonic_ms += 1;
    editor
        .recorded_action(
            Action::Frame {
                columns: 40,
                rows: 6,
            },
            tick,
        )
        .unwrap();
    let replayed = replay_fixture(&editor);
    assert_eq!(replayed.buf().text().to_string(), "sourcex\n");
}

/// Capture is startup-only: an open picker means services started and a
/// full-replay seed would be a lie.
#[test]
fn seed_refuses_mid_session_capture() {
    let mut editor = fixture();
    keys(&mut editor, ":!first<cr>");
    assert!(
        Seed::capture(&editor).is_ok(),
        "a shell request is not an open picker"
    );
    editor.open_picker(strop_picker::Listing::Files);
    assert!(Seed::capture(&editor).is_err());
}

/// Actions recorded after the deliberate end are refused, so a finished
/// tape can never grow a post-mortem tail.
#[test]
fn recording_after_finish_is_refused() {
    let mut editor = fixture();
    editor.tape.finish().unwrap();
    let mut tick = editor.tape.now();
    tick.monotonic_ms += 1;
    assert!(editor.recorded_action(Action::Finish, tick).is_err());
}

/// A rejected native watch is a queued result, not the Notify wake itself.
/// Replaying the same refusal must retain its visible on-demand fallback
/// without launching a worker or inventing a second notification.
#[test]
fn replay_preserves_rejected_filesystem_notification_status() {
    use crate::editor::notify::{Record, SubscribedScope};

    let mut editor = fixture();
    editor
        .notify
        .queue
        .push_record(Record::Settled(Outcome::<SubscribedScope>::failed(
            FailureKind::Unavailable,
            "worker refused: capability not admitted here: Notify",
        )));
    action(&mut editor, events::Completion::Notify);
    assert!(editor.message.contains("freshness is on demand"));
    let replayed = replay_fixture(&editor);
    assert_eq!(replayed.message, editor.message);
}

#[test]
fn queued_notification_after_last_pane_close_replays_to_quit() {
    use crate::editor::events::channel;
    use crate::editor::notify::{Record, SubscribedScope};
    use strop_fs::notify::{NotifyHint, NotifyKind, Subscription};

    let mut editor = fixture();
    let subscription = Subscription {
        id: 1,
        generation: 1,
    };
    editor
        .notify
        .queue
        .push_record(Record::Settled(Outcome::Success(SubscribedScope {
            subscription,
            root: editor.cwd.clone(),
            owned_trace: None,
        })));
    editor.notify.queue.push_hints(
        subscription,
        vec![NotifyHint {
            path: b"file".to_vec(),
            kind: NotifyKind::Modified,
        }],
    );
    let (tx, rx) = channel();
    tx.send(events::Completion::Notify).unwrap();

    keys(&mut editor, ":q!<cr>");
    assert!(editor.panes.is_empty());
    action(&mut editor, rx.try_recv().unwrap());
    editor
        .recorded_action(Action::Finish, editor.tape.now())
        .unwrap();

    let replayed = replay_fixture(&editor);
    assert!(replayed.should_quit());
    assert!(replayed.panes.is_empty());
    assert!(!replayed.async_pending());
}
