use super::*;
use crate::editor::events::Request;
use strop_core::{
    frontend_input::{notation, Input},
    Buffer,
};
use strop_server::Delivery;

#[test]
fn copying_a_permalink_writes_one_osc52_request() {
    use crate::editor::test_support::git::{fixture, pump_hunks};
    let (_repo, mut editor) = fixture();
    let mut context = editor.git().unwrap().clone();
    context.remotes = vec![("origin".into(), "https://github.com/team/repo.git".into())];
    context.head_sha = Some("abc".into());
    editor.fixture_set_git(Some(context));
    pump_hunks(&mut editor);
    let mut session = Session::scripted(editor, Delivery::Recorded);
    let mut effects = TerminalEffects {
        captured: true,
        ..Default::default()
    };
    let mut out = present::output(Vec::new());
    for key in notation::parse(" gy") {
        let host = session
            .apply_event(Request::Input(Input::Key(key)))
            .unwrap();
        event_output(&mut out, host, &mut effects).unwrap();
    }
    assert_eq!(
        out.get_ref(),
        b"\x1b]52;c;aHR0cHM6Ly9naXRodWIuY29tL3RlYW0vcmVwby9ibG9iL2FiYy9mLnJzI0wx\x07"
    );
}

#[test]
fn a_single_turn_flushes_release_yank_and_capture_in_order() {
    let editor = Editor::new(Buffer::from_text("abc\n"));
    let (mut session, input) = Session::live(editor);
    for key in notation::parse(":set mouse=<cr>\"+yy:set mouse=a<cr>") {
        input.send(Request::Input(Input::Key(key))).unwrap();
    }
    let mut captured = TerminalEffects {
        captured: true,
        ..Default::default()
    };
    let now = Instant::now();
    let mut out = present::output(Vec::new());
    let end = run_turn(&mut session, &mut out, &mut captured, || now).unwrap();
    assert_eq!(end.step, Step::Finished);
    assert_eq!(
        out.get_ref(),
        format!("{}\x1b]52;c;YWJjCg==\x07{}", mouse::RELEASE, mouse::CAPTURE).as_bytes()
    );
}
