//! A single attached painted-grid client. All editor changes, including a
//! failed host-effect notice, cross the same tape boundary as the TUI.
mod clipboard;
mod handoff;
mod input;
mod seam;
mod transport;
use crate::{
    editor::{
        self,
        events::{Notice, Request},
        frontend::{self, Delivery, Driver, HostOutputs, Step, Stepped},
        Editor, InputOwner, Mode,
    },
    frame_capture,
};
use ratatui::{backend::TestBackend, Terminal};
use std::{io, thread, time::Instant};
use strop_bridge::{
    frames::{Frames, Grid},
    CursorShape, CursorStyle, Focus, Server,
};
pub(crate) use transport::negotiate;
use transport::{Reader, Transport, Writer};

pub(crate) fn run(mut editor: Editor, transport: Transport) -> io::Result<()> {
    let clipboard = clipboard::Clipboard::new();
    editor.set_clipboard_source(Box::new(clipboard.clone()));
    let (app_tx, app) = editor::events::channel();
    let (input_tx, input) = editor::events::channel();
    editor.connect_events(app_tx);
    let mut driver = Driver::new(app, Some(input));
    let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
    let mut writer = Writer::start(transport.log())?;
    let reader = Reader::start(transport, input_tx.into_requests(), clipboard.clone())?;
    let mut frames = Frames::default();
    let mut painter = strop_view::Painter::new();
    let mut host = editor.host_outputs();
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
            let mut turn = driver.turn(Instant::now(), Delivery::Recorded);
            let mut full = std::mem::take(&mut owed_repaint);
            let end = loop {
                let Stepped { step, host: last } = turn.step(&mut editor, Instant::now())?;
                full |= last.repaint;
                if let Some(text) = last.set_clipboard.clone() {
                    publish_copy(&mut editor, &mut writer, text)?;
                }
                host = last;
                if step != Step::Applied {
                    break step;
                }
            };
            if host.quit {
                break;
            }
            if let Some((cols, rows)) = driver.take_resize() {
                terminal.backend_mut().resize(cols, rows);
                full = true;
            }
            if let Some(due) = driver.frame_due(&editor, Instant::now()) {
                if full {
                    terminal.clear()?;
                }
                frames.offer(
                    paint(&mut editor, &mut painter, &mut terminal, &host)?,
                    full,
                );
                driver.painted(due, Instant::now());
            }
            if let Some(frame) = frames.next_frame()? {
                publish_frame(&mut writer, frame)?;
            }
            writer.flush()?;
            if end == Step::Idle {
                if let Some(woken) = driver.completion_wake(&mut editor, Delivery::Recorded)? {
                    debug_assert!(woken.set_clipboard.is_none(), "a wake copies nothing");
                    owed_repaint |= woken.repaint;
                    host = woken;
                }
                match driver.next_wake(&editor, Instant::now()) {
                    Some(wait) => thread::park_timeout(wait),
                    None => thread::park(),
                }
            }
        }
        reader.error().map_or(Ok(()), Err)
    })();
    // Even on codec or pipe failure, settle accepted writes before returning.
    let close = clipboard.close();
    let settle = driver.shutdown(&mut editor);
    let result = result.and(close).and(settle);
    let reason = result
        .as_ref()
        .err()
        .map_or_else(|| "editor quit".into(), ToString::to_string);
    result.and(writer.finish(reason))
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

fn publish_copy(editor: &mut Editor, writer: &mut Writer, text: String) -> io::Result<()> {
    match writer.queue(&Server::SetClipboard { text }) {
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Delivery::Recorded
            .apply(editor, Request::Notice(Notice::ClipboardCopyTooLarge))
            .map(drop),
        result => result,
    }
}

fn paint(
    editor: &mut Editor,
    painter: &mut strop_view::Painter,
    terminal: &mut Terminal<TestBackend>,
    host: &HostOutputs,
) -> io::Result<Grid> {
    let drawn = terminal.draw(|frame| frame_capture::draw(editor, painter, frame, true))?;
    editor.tape().healthy()?;
    let view = editor.prepared_view();
    let pane = view
        .pane(view.active_pane)
        .ok_or_else(|| io::Error::other("no prepared active pane"))?;
    let focus = Focus {
        pane: u32::try_from(view.active_pane).map_err(io::Error::other)?,
        document: (u64::from(pane.doc.generation()) << 32) | pane.doc.index() as u64,
        revision: pane.revision.get(),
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
    let text_input = match editor.input_owner() {
        InputOwner::Cmdline | InputOwner::Terminal => true,
        InputOwner::Picker => !editor.input_normal(),
        InputOwner::Document => editor.mode() == Mode::Insert,
        _ => false,
    };
    Ok(Grid {
        size: (drawn.area.width, drawn.area.height),
        rows: frame_capture::frame_observation(drawn.buffer, drawn.area),
        cursor: frame_capture::cursor_position(),
        focus,
        cursor_style,
        text_input,
    })
}
