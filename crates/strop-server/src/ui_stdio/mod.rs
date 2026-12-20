//! A single attached painted-grid client. All editor changes, including a
//! failed host-effect notice, cross the same tape boundary as the TUI.
mod clipboard;
mod handoff;
mod input;
mod seam;
mod session_server;
mod transport;
use crate::{
    editor::{
        events::{Notice, Request},
        frontend, Editor,
    },
    frame_capture, Session, Step, Turn,
};
use ratatui::{backend::TestBackend, Terminal};
pub use session_server::{
    attach, list, probe, serve_session, stop, AlreadyRunning, Bound, Listed, Probe, SessionDir,
    StopOutcome,
};
use std::{io, thread, time::Instant};
use strop_bridge::{
    frames::{Frames, Grid},
    CursorShape, CursorStyle, Focus, Server,
};
pub use transport::{negotiate, Transport};
use transport::{Reader, Writer};

/// Serve one attached painted-grid client over `transport` until the editor
/// quits or the pipe fails; then shut the session down either way.
pub fn serve(mut editor: Editor, transport: Transport) -> io::Result<()> {
    let clipboard = clipboard::Clipboard::new();
    editor.set_clipboard_source(Box::new(clipboard.clone()));
    let (mut session, requests) = Session::live(editor);
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    let agreed = transport.agreed().clone();
    let mut writer = Writer::start(transport.log())?;
    let reader = Reader::start(transport, requests, clipboard.clone())?;
    let mut frames = Frames::default();
    let mut host = session.host_outputs();
    // a repaint the engine asked for between two turns
    let mut owed_repaint = false;
    let result = (|| -> io::Result<()> {
        while !host.quit {
            if !writer.flush()? {
                thread::park(); // Writer unparks when the output queue has room.
                continue;
            }
            if let Some(seq) = reader.take_ack() {
                frames.acknowledge(seq)?;
            }
            if let Some(id) = clipboard.take_request()? {
                writer.queue(&Server::ClipboardRead { id })?;
            }
            let mut full = std::mem::take(&mut owed_repaint);
            let end = run_turns(&mut session, Some(&mut writer), &mut host, &mut full)?;
            if host.quit || end == Step::InputClosed {
                break;
            }
            if let Some((cols, rows)) = session.take_resize() {
                terminal.backend_mut().resize(cols, rows);
                full = true;
            }
            if let Some(due) = session.frame_due(Instant::now()) {
                frames.offer(paint(&mut session, &mut terminal, &host, &agreed)?, full);
                session.painted(due, Instant::now());
            }
            if let Some(frame) = frames.next_frame()? {
                publish_frame(&mut writer, frame)?;
            }
            writer.flush()?;
            if end == Step::Idle {
                let idle = session.idle(Instant::now())?;
                if let Some(woken) = idle.woken {
                    debug_assert!(woken.set_clipboard.is_none(), "a wake copies nothing");
                    owed_repaint |= woken.repaint;
                    host = woken;
                }
                match idle.wait {
                    Some(wait) => thread::park_timeout(wait),
                    None => thread::park(),
                }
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

/// The one `Bye` that ends a session, from how it went: `Quit` or `Failed` with the error.
fn final_bye(result: &io::Result<()>) -> strop_bridge::Bye {
    match result {
        Ok(()) => strop_bridge::Bye::new(strop_bridge::ByeKind::Quit, "editor quit"),
        Err(error) => strop_bridge::Bye::new(strop_bridge::ByeKind::Failed, error.to_string()),
    }
}
/// `turn` until one does not apply an event. A copy goes to the client when there is one;
/// `full` collects the engine's requests for a repaint, `host` is the last step's outputs.
fn run_turns(
    session: &mut Session,
    mut writer: Option<&mut Writer>,
    host: &mut frontend::HostOutputs,
    full: &mut bool,
) -> io::Result<Step> {
    loop {
        let Turn { step, host: last } = session.turn(Instant::now())?;
        *full |= last.repaint;
        if let (Some(text), Some(writer)) = (last.set_clipboard.clone(), writer.as_deref_mut()) {
            publish_copy(session, writer, text)?;
        }
        *host = last;
        if step != Step::Applied {
            return Ok(step);
        }
    }
}

/// A frame too large for one message keeps fewer scalar values of each cell symbol instead of
/// ending the session (#436). The last cap provably fits (`Frame::cap_symbols`).
fn publish_frame(writer: &mut Writer, frame: strop_bridge::Frame) -> io::Result<()> {
    let mut message = Server::Frame(frame);
    for cap in [strop_bridge::FIRST_CAP, strop_bridge::LAST_CAP] {
        match writer.queue(&message) {
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                if let Server::Frame(frame) = &mut message {
                    frame.cap_symbols(cap);
                }
            }
            result => return result,
        }
    }
    writer.queue(&message)
}

fn publish_copy(session: &mut Session, writer: &mut Writer, text: String) -> io::Result<()> {
    match writer.queue(&Server::SetClipboard { text }) {
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => session
            .apply_event(Request::Notice(Notice::ClipboardCopyTooLarge))
            .map(drop),
        result => result,
    }
}

fn paint(
    session: &mut Session,
    terminal: &mut Terminal<TestBackend>,
    host: &frontend::HostOutputs,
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
    let style = host.cursor_style;
    let cursor_style = CursorStyle {
        shape: match style.shape {
            frontend::CursorShape::Bar => CursorShape::Bar,
            frontend::CursorShape::Block => CursorShape::Block,
            frontend::CursorShape::Underline => CursorShape::Underline,
        },
        blinking: style.blinking,
    };
    let text_input = frame_facts.text_input;
    let mut rows = frame_capture::frame_observation(grid, grid.area);
    frame_capture::extend_covered_cells(&mut rows);
    let facts = facts(editor, host).only(agreed);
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
fn facts(editor: &Editor, host: &frontend::HostOutputs) -> strop_bridge::Facts {
    let (name, dirty) = strop_engine::editor::paint_view::window_title(editor);
    let palette = editor.theme().palette();
    let code =
        |c: strop_core::theme::Rgb| u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b);
    strop_bridge::Facts {
        title: Some(strop_bridge::Title::new(&name, dirty)),
        theme: Some(strop_bridge::Theme {
            base: code(palette.bg.base),
            text: code(palette.fg.text),
            accent: code(palette.accent),
            // The text colour is the one that always meets contrast on the base.
            cursor: code(palette.fg.text),
        }),
        mouse_capture: Some(host.mouse_capture),
    }
}
