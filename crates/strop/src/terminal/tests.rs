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

#[derive(Clone, Default)]
struct Sink(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);
impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A tape failure ends the loop with that error. `run` then returns it after
/// the lease has restored the screen, so `main` reports it on the restored
/// terminal and exits non-zero. Whether a turn or the frame step meets the
/// failure first depends on which worker event arrives first; the frame
/// step's own part is the next test.
#[test]
fn a_tape_failure_ends_the_loop_with_that_error() {
    let editor = crate::editor::test_support::remote::io_editor("abc\n");
    editor.tape().finish().unwrap();
    let (mut session, _input) = Session::live(editor);
    let host = session.host_outputs();
    // a fixed viewport: the test has no terminal to ask for a size
    let sink = Sink::default();
    let mut terminal = ratatui::Terminal::with_options(
        ratatui::backend::CrosstermBackend::new(sink.clone()),
        ratatui::TerminalOptions {
            viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 20, 4)),
        },
    )
    .unwrap();
    let mut effects = TerminalEffects::default();
    let error = drive(&mut session, &mut terminal, &mut effects, host).unwrap_err();
    assert_eq!(error.to_string(), "recording finished");
}

/// The frame step's failure is the error of the paint the loop calls, and
/// the frame it opened is closed on the terminal.
#[test]
fn a_tape_failure_in_the_frame_step_is_the_error_of_the_paint() {
    let editor = crate::editor::test_support::remote::io_editor("abc\n");
    editor.tape().finish().unwrap();
    let (mut session, _input) = Session::live(editor);
    let cursor = session.host_outputs().cursor_style;
    let sink = Sink::default();
    let mut terminal = ratatui::Terminal::with_options(
        ratatui::backend::CrosstermBackend::new(sink.clone()),
        ratatui::TerminalOptions {
            viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 20, 4)),
        },
    )
    .unwrap();
    let error = TerminalEffects::default()
        .paint(&mut session, &mut terminal, cursor)
        .unwrap_err();
    assert_eq!(error.to_string(), "recording finished");
    assert!(
        sink.0.borrow().ends_with(b"\x1b[?2026l"),
        "the frame was closed"
    );
}
