use super::*;
use crate::editor::events::Request;
use strop_core::{
    frontend_input::{notation, Input},
    Buffer,
};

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
