use super::*;
use strop_core::{
    frontend_input::{notation, Input},
    Buffer,
};
use strop_engine::editor::{events::Request, Editor};

#[test]
fn a_single_turn_flushes_release_yank_and_capture_in_order() {
    let editor = Editor::new(Buffer::from_text("abc\n"));
    let (mut session, input) = Session::live(editor, &strop_server::mint_host_caps());
    for key in notation::parse(":set mouse=<cr>\"+yy:set mouse=a<cr>") {
        input.send(Request::Input(Input::Key(key))).unwrap();
    }
    let mut captured = TerminalEffects {
        captured: true,
        ..Default::default()
    };
    let now = std::time::Instant::now();
    let mut out = present::output(Vec::new());
    let end = run_turn(&mut session, &mut out, &mut captured, || now).unwrap();
    assert_eq!(end, Step::Finished);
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
    let editor = strop_engine::editor::test_support::remote::io_editor("abc\n");
    editor.tape().finish().unwrap();
    let (mut session, _input) = Session::live(editor, &strop_server::mint_host_caps());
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
    effects
        .apply(terminal.backend_mut(), session.host_outputs())
        .unwrap();
    let error = drive(
        &mut session,
        &mut terminal,
        &mut effects,
        None,
        strop_server::mint_host_caps().clock,
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "recording finished");
}

/// The frame step's failure is the error of the paint the loop calls, and
/// the frame it opened is closed on the terminal.
#[test]
fn a_tape_failure_in_the_frame_step_is_the_error_of_the_paint() {
    let editor = strop_engine::editor::test_support::remote::io_editor("abc\n");
    editor.tape().finish().unwrap();
    let (mut session, _input) = Session::live(editor, &strop_server::mint_host_caps());
    let sink = Sink::default();
    let mut terminal = ratatui::Terminal::with_options(
        ratatui::backend::CrosstermBackend::new(sink.clone()),
        ratatui::TerminalOptions {
            viewport: ratatui::Viewport::Fixed(ratatui::layout::Rect::new(0, 0, 20, 4)),
        },
    )
    .unwrap();
    let mut effects = TerminalEffects::default();
    effects
        .apply(terminal.backend_mut(), session.host_outputs())
        .unwrap();
    let error = effects.paint(&mut session, &mut terminal).unwrap_err();
    assert_eq!(error.to_string(), "recording finished");
    assert!(
        sink.0.borrow().ends_with(b"\x1b[?2026l"),
        "the frame was closed"
    );
}

#[test]
fn the_title_is_written_once_and_again_only_when_it_changes() {
    use strop_bridge::Title;
    let mut out = Vec::new();
    let mut sent = None;
    set_title(&mut out, &Title::new("note.txt", false), &mut sent).unwrap();
    set_title(&mut out, &Title::new("note.txt", false), &mut sent).unwrap();
    assert_eq!(out, "\x1b]2;note.txt — strop\x07".as_bytes());
    set_title(&mut out, &Title::new("note.txt", true), &mut sent).unwrap();
    assert!(out.ends_with("\x1b]2;note.txt ● — strop\x07".as_bytes()));
    assert_eq!(out.iter().filter(|b| **b == 0x07).count(), 2);
}

/// A name with a control character cannot end the sequence early or start another.
#[test]
fn a_hostile_file_name_cannot_inject_escape_sequences() {
    let mut out = Vec::new();
    set_title(
        &mut out,
        &strop_bridge::Title::new("a\x07\x1b[2Jb", false),
        &mut None,
    )
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.matches('\x1b').count(), 1);
    assert_eq!(text.matches('\x07').count(), 1);
}
