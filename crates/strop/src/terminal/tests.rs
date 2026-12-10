use super::*;
use crate::editor::events::{channel, Request};
use strop_core::{
    frontend_input::{notation, Input},
    Buffer,
};

#[test]
fn a_single_turn_flushes_release_yank_and_capture_in_order() {
    let mut editor = Editor::new(Buffer::from_text("abc\n"));
    let (_app, rx) = channel();
    let (input, keys) = channel();
    for key in notation::parse(":set mouse=<cr>\"+yy:set mouse=a<cr>") {
        input.send(Request::Input(Input::Key(key))).unwrap();
    }
    let mut driver = Driver::new(rx, Some(keys));
    let mut captured = TerminalEffects {
        captured: true,
        ..Default::default()
    };
    let now = Instant::now();
    let mut out = present::output(Vec::new());
    let end = run_turn(&mut driver, &mut editor, &mut out, &mut captured, || now).unwrap();
    assert_eq!(end.step, Step::Finished);
    assert_eq!(
        out.get_ref(),
        format!("{}\x1b]52;c;YWJjCg==\x07{}", mouse::RELEASE, mouse::CAPTURE).as_bytes()
    );
}
