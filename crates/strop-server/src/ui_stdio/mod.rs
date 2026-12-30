//! A single attached painted-grid client. All editor changes, including a
//! failed host-effect notice, cross the same tape boundary as the TUI.
mod clipboard;
mod copy;
mod handoff;
mod input;
pub use input::to_wire as input_to_wire;
mod seam;
mod session_server;
mod transport;
use crate::{
    editor::{
        events::{Notice, Request},
        Editor,
    },
    frame_capture, host, Session, Step, Turn,
};
use clipboard::Clipboard;
use copy::{Copier, Copy};
use ratatui::{backend::TestBackend, Terminal};
pub(crate) use session_server::serve_session;
pub use session_server::{
    attach, connect_session, list, probe, stop, AlreadyRunning, Bound, Listed, Probe, SessionDir,
    StopOutcome,
};
use std::{io, thread};
use strop_bridge::{
    frames::{Frames, Grid},
    Capability, CursorShape, CursorStyle, Focus, Server,
};
use strop_host::cap::HostCaps;
use tauten::cap::MonotonicClock;
pub use transport::{negotiate, Transport};
use transport::{Reader, Writer};

/// Serve one attached painted-grid client over `transport` until the editor
/// quits or the pipe fails; then shut the session down either way.
pub(crate) fn serve(mut editor: Editor, transport: Transport, caps: &HostCaps) -> io::Result<()> {
    let clipboard = Clipboard::new(caps.clock);
    editor.set_clipboard_source(Box::new(clipboard.clone()));
    let (mut session, requests) = Session::live(editor, caps);
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    let agreed = transport.agreed().clone();
    let chunks = agreed.capabilities.contains(&Capability::ClipboardChunks);
    let can_read_clipboard = !agreed.capabilities.contains(&Capability::Osc52Clipboard)
        || agreed.capabilities.contains(&Capability::ClipboardRead);
    clipboard.reopen(chunks, can_read_clipboard)?;
    let mut copier = Copier::new(chunks);
    let mut writer = Writer::start(transport.log(), caps.clock)?;
    let reader = Reader::start(transport, requests, clipboard.clone())?;
    let mut frames = Frames::default();
    let mut host = GridHost::new(caps.clock);
    let result = (|| -> io::Result<()> {
        host.update(session.host_outputs())?;
        while !host.quit {
            if !writer.flush()? {
                thread::park(); // Writer unparks when the output queue has room.
                continue;
            }
            if let Some(seq) = reader.take_ack() {
                frames.acknowledge(seq)?;
            }
            if clipboard.service(&mut writer, &mut copier)? {
                host.update(session.apply_event(Request::Notice(Notice::ClipboardUnavailable))?)?;
            }
            let link = Some((&mut writer, &mut copier));
            let end = host.run_turns(&mut session, link)?;
            if host.quit || end == Step::InputClosed {
                break;
            }
            if let Some((cols, rows)) = session.take_resize() {
                terminal.backend_mut().resize(cols, rows);
                host.repaint = true;
            }
            if let Some(due) = session.frame_due(caps.clock.now()) {
                let grid = paint(&mut session, &mut terminal, &host, &agreed)?;
                frames.offer(grid, std::mem::take(&mut host.repaint));
                session.painted(due, caps.clock.now());
            }
            frames.send_next(|frame| publish_frame(&mut writer, frame))?;
            copier.pump(&mut writer)?;
            writer.flush()?;
            // A copy still going out is one chunk per turn: no sleeping through it.
            if end == Step::Idle && !copier.busy() {
                sleep(&mut session, &mut host)?;
            }
        }
        reader.error().map_or(Ok(()), Err)
    })();
    // Even on codec or pipe failure, settle accepted writes before returning.
    let close = clipboard.close();
    let settle = session.shutdown();
    let result = result.and(close).and(settle);
    let bye = final_bye(&result);
    result.and(writer.finish(bye))
}

/// Wait for the next thing to do, unless what woke the editor made it quit.
fn sleep(session: &mut Session, host: &mut GridHost) -> io::Result<()> {
    let idle = session.idle(host.clock.now())?;
    if let Some(woken) = idle.woken {
        host.update(woken)?;
        if host.quit {
            return Ok(());
        }
    }
    match idle.wait {
        Some(wait) => thread::park_timeout(wait),
        None => thread::park(),
    }
    Ok(())
}

/// The one `Bye` that ends a session, from how it went: `Quit` or `Failed` with the error.
fn final_bye(result: &io::Result<()>) -> strop_bridge::Bye {
    match result {
        Ok(()) => strop_bridge::Bye::new(strop_bridge::ByeKind::Quit, "editor quit"),
        Err(error) => strop_bridge::Bye::new(strop_bridge::ByeKind::Failed, error.to_string()),
    }
}

/// The two bridge loops share a frontend. Cursor and mouse state go into
/// the next grid; a full repaint stays owed until that grid is offered.
struct GridHost {
    clock: MonotonicClock,
    cursor: Option<CursorStyle>,
    mouse: bool,
    repaint: bool,
    detach: bool,
    quit: bool,
    /// Moved to the current connection before the next step, never cloned.
    copy: Option<String>,
}

impl host::Frontend for GridHost {
    fn set_clipboard(&mut self, text: String) -> io::Result<()> {
        self.copy = Some(text);
        Ok(())
    }

    fn repaint_all(&mut self) {
        self.repaint = true;
    }

    fn cursor_style(&mut self, style: host::CursorStyle) -> io::Result<()> {
        self.cursor = Some(CursorStyle {
            shape: match style.shape {
                host::CursorShape::Bar => CursorShape::Bar,
                host::CursorShape::Block => CursorShape::Block,
                host::CursorShape::Underline => CursorShape::Underline,
            },
            blinking: style.blinking,
        });
        Ok(())
    }

    fn mouse_capture(&mut self, on: bool) -> io::Result<()> {
        self.mouse = on;
        Ok(())
    }

    fn detach(&mut self) -> io::Result<()> {
        self.detach = true;
        Ok(())
    }
}

impl GridHost {
    fn new(clock: MonotonicClock) -> Self {
        Self {
            clock,
            cursor: None,
            mouse: false,
            repaint: false,
            detach: false,
            quit: false,
            copy: None,
        }
    }

    fn step(&mut self, outputs: host::HostOutputs) -> io::Result<Option<String>> {
        self.quit = host::apply(outputs, self)?;
        Ok(self.copy.take())
    }

    /// Startup, completion wakes, notices and control requests do not copy.
    fn update(&mut self, outputs: host::HostOutputs) -> io::Result<()> {
        let copy = self.step(outputs)?;
        debug_assert!(copy.is_none(), "only input can copy");
        Ok(())
    }

    fn run_turns(
        &mut self,
        session: &mut Session,
        mut link: Option<(&mut Writer, &mut Copier)>,
    ) -> io::Result<Step> {
        loop {
            let Turn { step, host } = session.turn(self.clock.now())?;
            // Detached: consume the copy without saving it for a later client.
            if let (Some(text), Some((writer, copier))) = (self.step(host)?, link.as_mut()) {
                if copier.publish(writer, text)? == Copy::TooLarge {
                    self.update(
                        session.apply_event(Request::Notice(Notice::ClipboardCopyTooLarge))?,
                    )?;
                }
            }
            if step != Step::Applied {
                return Ok(step);
            }
        }
    }
}

/// A frame too large for one message keeps fewer scalar values of each cell symbol instead of
/// ending the session (#436). Returns the encoded packet length for `Frames` byte-budget accounting.
fn publish_frame(writer: &mut Writer, frame: strop_bridge::Frame) -> io::Result<(usize, ())> {
    let mut message = Server::Frame(frame);
    for cap in [strop_bridge::FIRST_CAP, strop_bridge::LAST_CAP] {
        match writer.queue(&message) {
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                if let Server::Frame(frame) = &mut message {
                    frame.cap_symbols(cap);
                }
            }
            result => return result.map(|bytes| (bytes, ())),
        }
    }
    writer.queue(&message).map(|bytes| (bytes, ()))
}

fn paint(
    session: &mut Session,
    terminal: &mut Terminal<TestBackend>,
    host: &GridHost,
    agreed: &strop_bridge::Agreed,
) -> io::Result<Grid> {
    // Only Frames knows which grid the client acknowledged. Paint onto a
    // fresh buffer, but don't diff against the last paint and flush to an
    // unread TestBackend as Terminal::draw would do for a terminal.
    terminal.autoresize()?;
    terminal.current_buffer_mut().reset();
    let cursor = session.draw(&mut terminal.get_frame(), true)?;
    let grid = terminal.current_buffer_mut();
    let editor = session.editor();
    editor.tape().healthy()?;
    let frame_facts = session.frame_facts();
    let active = frame_facts
        .active
        .ok_or_else(|| io::Error::other("no prepared active pane"))?;
    let focus = Focus {
        pane: active.pane,
        document: active.document,
        revision: active.revision,
    };
    let cursor_style = host
        .cursor
        .ok_or_else(|| io::Error::other("paint before initial host outputs"))?;
    let text_input = frame_facts.text_input;
    let rows = frame_capture::frame_spans(grid, grid.area);
    let facts = facts(session, host).only(agreed);
    Ok(Grid {
        size: (grid.area.width, grid.area.height),
        rows,
        cursor,
        focus,
        cursor_style,
        text_input,
        facts,
    })
}

/// Every fact the session knows; `Facts::only` keeps what was agreed.
fn facts(session: &Session, host: &GridHost) -> strop_bridge::Facts {
    let palette = session.editor().theme().palette();
    let code =
        |c: strop_core::theme::Rgb| u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b);
    let text = code(palette.fg.text);
    strop_bridge::Facts {
        title: Some(session.window_title()),
        theme: Some(strop_bridge::Theme {
            base: code(palette.bg.base),
            text,
            accent: code(palette.accent),
            // Core has no separate cursor ink. A block reverses text and base.
            cursor: text,
        }),
        mouse_capture: Some(host.mouse),
    }
}
