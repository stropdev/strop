//! The one dispatch of a session step's host outputs (SESS-14).
use std::io;

pub use strop_engine::editor::frontend::{CursorShape, CursorStyle, HostOutputs};

/// A driver's end of the session. A copy and a full repaint are one-shots;
/// cursor style and mouse capture describe the current state on every step.
pub trait Frontend {
    fn set_clipboard(&mut self, text: String) -> io::Result<()>;
    fn repaint_all(&mut self);
    fn cursor_style(&mut self, style: CursorStyle) -> io::Result<()>;
    fn mouse_capture(&mut self, on: bool) -> io::Result<()>;
    fn suspend(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn detach(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Apply one step before taking the next, including the step that quits.
/// Returns true when the editor asked to quit. Stop at the first I/O error.
pub fn apply(outputs: HostOutputs, frontend: &mut impl Frontend) -> io::Result<bool> {
    let HostOutputs {
        set_clipboard,
        repaint,
        cursor_style,
        mouse_capture,
        suspend,
        detach,
        quit,
    } = outputs;
    // Preserve the terminal's write order. Cursor changes are staged for paint.
    frontend.mouse_capture(mouse_capture)?;
    if let Some(text) = set_clipboard {
        frontend.set_clipboard(text)?;
    }
    if repaint {
        frontend.repaint_all();
    }
    frontend.cursor_style(cursor_style)?;
    if suspend {
        frontend.suspend()?;
    }
    if detach {
        frontend.detach()?;
    }
    Ok(quit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use strop_core::Buffer;

    #[derive(Debug, PartialEq, Eq)]
    enum Call {
        Mouse(bool),
        Copy(String),
        Repaint,
        Cursor(CursorStyle),
    }

    #[derive(Default)]
    struct Probe {
        calls: Vec<Call>,
        fail_on: Option<Call>,
    }

    impl Probe {
        fn record(&mut self, call: Call) -> io::Result<()> {
            let fail = self.fail_on.as_ref() == Some(&call);
            self.calls.push(call);
            if fail {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(())
        }
    }

    impl Frontend for Probe {
        fn mouse_capture(&mut self, on: bool) -> io::Result<()> {
            self.record(Call::Mouse(on))
        }
        fn set_clipboard(&mut self, text: String) -> io::Result<()> {
            self.record(Call::Copy(text))
        }
        fn repaint_all(&mut self) {
            self.calls.push(Call::Repaint);
        }
        fn cursor_style(&mut self, style: CursorStyle) -> io::Result<()> {
            self.record(Call::Cursor(style))
        }
    }

    const BAR: CursorStyle = CursorStyle {
        shape: CursorShape::Bar,
        blinking: true,
    };

    fn quitting_step() -> HostOutputs {
        let mut outputs = Editor::new(Buffer::from_text("abc")).host_outputs();
        outputs.mouse_capture = false;
        outputs.set_clipboard = Some("abc".into());
        outputs.repaint = true;
        outputs.cursor_style = BAR;
        outputs.quit = true;
        outputs
    }

    #[test]
    fn state_every_step_and_one_shots_in_order_even_on_quit() {
        let mut probe = Probe::default();
        let mut first = Editor::new(Buffer::from_text("abc")).host_outputs();
        first.mouse_capture = true;
        let cursor = first.cursor_style;
        assert!(!apply(first, &mut probe).unwrap());
        assert!(apply(quitting_step(), &mut probe).unwrap());
        assert_eq!(
            probe.calls,
            [
                Call::Mouse(true),
                Call::Cursor(cursor),
                Call::Mouse(false),
                Call::Copy("abc".into()),
                Call::Repaint,
                Call::Cursor(BAR),
            ]
        );
    }

    #[test]
    fn the_first_write_failure_stops_dispatch_and_wins_over_quit() {
        for (call, count) in [
            (Call::Mouse(false), 1),
            (Call::Copy("abc".into()), 2),
            (Call::Cursor(BAR), 4),
        ] {
            let mut probe = Probe {
                fail_on: Some(call),
                ..Probe::default()
            };
            let error = apply(quitting_step(), &mut probe).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
            assert_eq!(probe.calls.len(), count);
        }
    }
}
