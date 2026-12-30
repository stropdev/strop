//! Interactive terminal client over `strop-bridge` Protocol 3 (`BridgeTuiDriver`, #1095, #1100).
//!
//! Reuses the exact same terminal lifecycle (`enter_terminal` / `TerminalLease`), input
//! decoder (`decode::Decoder` + `mouse::Clicks`), and atomic synchronized presenter
//! (`present::present`) as in-process `strop FILE`, driven by `strop_bridge::frames::Mirror`.
use super::{
    base64_encode, best_effort, capture_mouse, enter_terminal, present,
    reader::{open_tty, supervise_terminal_thread},
    restore_terminal, set_title, TerminalLease,
};
use crossterm::cursor::SetCursorStyle;
use ratatui::{
    backend::CrosstermBackend,
    style::{Color, Modifier, Style},
    Frame, Terminal,
};
use std::{
    io::{self, BufReader, Read, Write},
    sync::mpsc,
    thread,
};
use strop_bridge::{
    cell, codec, frames::Mirror, Bye, ByeKind, Capability, Client, ClipboardError, ColorDepth,
    CursorShape, CursorStyle, Hello, Server, StyleEntry,
};
use strop_server::{
    input::{to_wire, Input},
    HostCaps, ProcessEnv,
};
use tauten::cap::MonotonicClock;

const READ_BYTES: usize = 4096;

enum Outbound {
    Msg(Client),
    Stop,
}

fn color_depth(env: &ProcessEnv) -> ColorDepth {
    if env.no_color {
        return ColorDepth::Ansi16;
    }
    match env.term.as_deref() {
        Some("dumb" | "ansi" | "vt100") => ColorDepth::Ansi16,
        _ => ColorDepth::TrueColor,
    }
}

fn wire_cursor_escape(style: CursorStyle) -> SetCursorStyle {
    use SetCursorStyle::*;
    match (style.shape, style.blinking) {
        (CursorShape::Block, false) => SteadyBlock,
        (CursorShape::Block, true) => BlinkingBlock,
        (CursorShape::Bar, false) => SteadyBar,
        (CursorShape::Bar, true) => BlinkingBar,
        (CursorShape::Underline, false) => SteadyUnderScore,
        (CursorShape::Underline, true) => BlinkingUnderScore,
    }
}

fn decode_color(code: u32) -> Color {
    match cell::Color::decode(code) {
        Some(cell::Color::Default) | None => Color::Reset,
        Some(cell::Color::Named(n)) => match n {
            1 => Color::Black,
            2 => Color::Red,
            3 => Color::Green,
            4 => Color::Yellow,
            5 => Color::Blue,
            6 => Color::Magenta,
            7 => Color::Cyan,
            8 => Color::Gray,
            9 => Color::DarkGray,
            10 => Color::LightRed,
            11 => Color::LightGreen,
            12 => Color::LightYellow,
            13 => Color::LightBlue,
            14 => Color::LightMagenta,
            15 => Color::LightCyan,
            16 => Color::White,
            _ => Color::Reset,
        },
        Some(cell::Color::Indexed(idx)) => Color::Indexed(idx),
        Some(cell::Color::Rgb(r, g, b)) => Color::Rgb(r, g, b),
    }
}

fn decode_style(entry: StyleEntry) -> Style {
    let decoded = cell::Style::decode(entry.modifiers);
    let mut mods = Modifier::empty();
    if decoded.bold {
        mods |= Modifier::BOLD;
    }
    if decoded.dim {
        mods |= Modifier::DIM;
    }
    if decoded.italic {
        mods |= Modifier::ITALIC;
    }
    if decoded.underline == cell::Underline::Single {
        mods |= Modifier::UNDERLINED;
    }
    if decoded.slow_blink {
        mods |= Modifier::SLOW_BLINK;
    }
    if decoded.rapid_blink {
        mods |= Modifier::RAPID_BLINK;
    }
    if decoded.reverse {
        mods |= Modifier::REVERSED;
    }
    if decoded.hidden {
        mods |= Modifier::HIDDEN;
    }
    if decoded.crossed_out {
        mods |= Modifier::CROSSED_OUT;
    }
    let mut style = Style::default()
        .fg(decode_color(entry.fg))
        .bg(decode_color(entry.bg))
        .add_modifier(mods);
    if entry.underline != 0 {
        style = style.underline_color(decode_color(entry.underline));
    }
    style
}

fn paint_mirror(frame: &mut Frame, mirror: &Mirror) {
    let area = frame.area();
    let buf = frame.buffer_mut();
    for (y, spans) in mirror.rows().iter().enumerate() {
        if y >= usize::from(area.height) {
            break;
        }
        let y_u16 = y as u16;
        let mut x: u16 = 0;
        for span in spans {
            if x >= area.width {
                break;
            }
            let style = decode_style(span.style);
            let max_w = usize::from(area.width - x).min(usize::from(span.cell_width));
            for dx in 0..max_w {
                buf[(x + dx as u16, y_u16)].set_symbol(" ").set_style(style);
            }
            if !span.text.is_empty() {
                buf.set_stringn(x, y_u16, &span.text, max_w, style);
            }
            x = x.saturating_add(span.cell_width);
        }
    }
    if let Some((cx, cy)) = mirror.cursor() {
        if cx < area.width && cy < area.height {
            frame.set_cursor_position((cx, cy));
        }
    }
}

/// Outcome error from [`run_stream_checked`], distinguishing pre-handshake failures from
/// mid-session I/O errors so `strop --on-host` can diagnose missing remote `strop`, SSH
/// failures, and version mismatches before touching terminal state (`#1101`).
#[derive(Debug)]
pub(crate) enum BridgeError {
    /// The stream reached EOF before the server sent `Hello` (e.g. missing remote `strop`
    /// or failed SSH login).
    ClosedBeforeHello,
    /// Protocol/version mismatch reported by the handshake (`Bye(Mismatch)`).
    Mismatch(String),
    /// Any other handshake or runtime I/O error.
    Io(io::Error),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ClosedBeforeHello => f.write_str("bridge closed before Hello"),
            Self::Mismatch(detail) => f.write_str(detail),
            Self::Io(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for BridgeError {}

impl From<BridgeError> for io::Error {
    fn from(err: BridgeError) -> Self {
        match err {
            BridgeError::ClosedBeforeHello => {
                io::Error::new(io::ErrorKind::UnexpectedEof, "bridge closed before Hello")
            }
            BridgeError::Mismatch(detail) => io::Error::new(io::ErrorKind::InvalidData, detail),
            BridgeError::Io(err) => err,
        }
    }
}

/// Drive the physical terminal over a `strop-bridge` Protocol 3 stream pair (`read`, `write`).
///
/// Handshake completes before entering raw mode or the alternate screen, so protocol
/// mismatches print cleanly and exit non-zero without touching terminal state.
pub(crate) fn run_stream<R, W>(read: R, write: W, caps: &HostCaps) -> io::Result<()>
where
    R: Read,
    W: Write + Send + 'static,
{
    run_stream_checked(read, write, caps).map_err(Into::into)
}

pub(crate) fn run_stream_checked<R, W>(
    read: R,
    mut write: W,
    caps: &HostCaps,
) -> Result<(), BridgeError>
where
    R: Read,
    W: Write + Send + 'static,
{
    let mut input = BufReader::new(read);
    let local = Hello::local(&[
        Capability::Title,
        Capability::MouseCapture,
        Capability::Detach,
        Capability::Osc52Clipboard,
    ])
    .with_color_depth(color_depth(&caps.env));
    if let Err(err) = codec::send(&mut write, &Client::Hello(local.clone())) {
        return Err(if err.kind() == io::ErrorKind::BrokenPipe {
            BridgeError::ClosedBeforeHello
        } else {
            BridgeError::Io(err)
        });
    }
    let agreed = match codec::receive::<Server>(&mut input) {
        Ok(Some(Server::Hello(peer))) => match strop_bridge::negotiate(&local, &peer) {
            Ok(agreed) => agreed,
            Err(bye) => {
                best_effort(codec::send(&mut write, &Client::Bye(bye.clone())));
                return Err(BridgeError::Mismatch(bye.detail));
            }
        },
        Ok(Some(Server::Bye(bye))) if bye.kind == ByeKind::Mismatch => {
            return Err(BridgeError::Mismatch(bye.detail));
        }
        Ok(Some(Server::Bye(bye))) => {
            return Err(BridgeError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                bye.detail,
            )));
        }
        Ok(Some(_)) => {
            let bye = Bye::new(ByeKind::Failed, "expected server Hello");
            best_effort(codec::send(&mut write, &Client::Bye(bye.clone())));
            return Err(BridgeError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                bye.detail,
            )));
        }
        Ok(None) => return Err(BridgeError::ClosedBeforeHello),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => {
            return Err(BridgeError::ClosedBeforeHello);
        }
        Err(err) => return Err(BridgeError::Io(err)),
    };
    let detach_agreed = agreed.capabilities.contains(&Capability::Detach);

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous_hook(info);
    }));

    let mut output = present::output(io::stdout());
    enter_terminal(&mut output).map_err(BridgeError::Io)?;
    let lease = TerminalLease;
    let mut terminal = Terminal::new(CrosstermBackend::new(output)).map_err(BridgeError::Io)?;

    let (tx, rx) = mpsc::channel::<Outbound>();
    let writer_handle = thread::Builder::new()
        .name("strop-tui-bridge-out".into())
        .spawn(move || {
            while let Ok(Outbound::Msg(msg)) = rx.recv() {
                if codec::send(&mut write, &msg).is_err() {
                    break;
                }
            }
        })
        .map_err(BridgeError::Io)?;

    if let Ok((cols, rows)) = crossterm::terminal::size() {
        let _ = tx.send(Outbound::Msg(Client::Resize { cols, rows }));
    }
    let _ = tx.send(Outbound::Msg(Client::Focus(true)));
    let outcome = match spawn_input_threads(tx.clone(), detach_agreed, caps) {
        Ok(()) => read_bridge_loop(&mut input, &tx, &mut terminal),
        Err(err) => Err(err),
    };
    let _ = tx.send(Outbound::Stop);
    drop(tx);
    let _ = writer_handle.join();
    drop(lease);

    match outcome {
        Ok(Some(note)) => {
            eprintln!("strop: {note}");
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(err) => Err(BridgeError::Io(err)),
    }
}

fn read_bridge_loop<R: Read, W: Write>(
    input: &mut R,
    tx: &mpsc::Sender<Outbound>,
    terminal: &mut Terminal<CrosstermBackend<W>>,
) -> io::Result<Option<String>> {
    let mut mirror = Mirror::new();
    let mut sent_shape = None;
    let mut sent_title = None;
    let mut captured = false;

    loop {
        let Some(message) = codec::receive::<Server>(input)? else {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "bridge closed without Bye",
            ));
        };
        match message {
            Server::Frame(frame) => {
                let full = frame.full;
                let seq = match mirror.apply(frame) {
                    Ok(seq) => seq,
                    Err(err) => {
                        let _ = tx.send(Outbound::Msg(Client::Bye(Bye::new(
                            ByeKind::Failed,
                            err.to_string(),
                        ))));
                        return Err(err.into());
                    }
                };
                if let Some(title) = mirror.facts().title.as_ref() {
                    set_title(terminal.backend_mut(), title, &mut sent_title)?;
                }
                if let Some(mouse) = mirror.facts().mouse_capture {
                    capture_mouse(terminal.backend_mut(), mouse, &mut captured)?;
                }
                present::present(
                    terminal,
                    wire_cursor_escape(mirror.cursor_style()),
                    &mut sent_shape,
                    full,
                    |frame| {
                        paint_mirror(frame, &mirror);
                        Ok(())
                    },
                )?;
                let _ = tx.send(Outbound::Msg(Client::FrameAck { seq }));
            }
            Server::SetClipboard { text } => {
                write!(
                    terminal.backend_mut(),
                    "\x1b]52;c;{}\x07",
                    base64_encode(text.as_bytes())
                )?;
                terminal.backend_mut().flush()?;
            }
            Server::ClipboardRead { id } => {
                let _ = tx.send(Outbound::Msg(Client::ClipboardReply {
                    id,
                    result: Err(ClipboardError::Unavailable),
                }));
            }
            Server::Bye(bye) => match bye.kind {
                ByeKind::Quit => return Ok(None),
                ByeKind::Detached => {
                    let note =
                        (!bye.detail.is_empty() && bye.detail != "detached").then_some(bye.detail);
                    return Ok(note);
                }
                ByeKind::Mismatch | ByeKind::Failed => {
                    return Err(io::Error::other(bye.detail));
                }
            },
            Server::Hello(_) => {
                let _ = tx.send(Outbound::Msg(Client::Bye(Bye::new(
                    ByeKind::Failed,
                    "unexpected second Hello",
                ))));
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected second Hello",
                ));
            }
            Server::SetClipboardBegin { .. }
            | Server::SetClipboardChunk { .. }
            | Server::SetClipboardCancel { .. }
            | Server::ClipboardReadCancel { .. } => {
                let _ = tx.send(Outbound::Msg(Client::Bye(Bye::new(
                    ByeKind::Failed,
                    "unexpected unagreed clipboard chunk message",
                ))));
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected unagreed clipboard chunk message",
                ));
            }
        }
    }
}

fn spawn_input_threads(
    tx: mpsc::Sender<Outbound>,
    detach_agreed: bool,
    caps: &HostCaps,
) -> io::Result<()> {
    let clock = caps.clock;
    let tty = open_tty(caps.files)?;
    use signal_hook::consts::{SIGHUP, SIGTERM, SIGWINCH};
    let mut signals = signal_hook::iterator::Signals::new([SIGWINCH, SIGTERM, SIGHUP])?;
    let sig_tx = tx.clone();
    let signals_thread = thread::Builder::new()
        .name("strop-tui-bridge-sig".into())
        .spawn(move || {
            for signal in signals.forever() {
                if signal == SIGWINCH {
                    if let Ok((cols, rows)) = crossterm::terminal::size() {
                        if sig_tx
                            .send(Outbound::Msg(Client::Resize { cols, rows }))
                            .is_err()
                        {
                            return;
                        }
                    }
                } else {
                    let end = if detach_agreed {
                        Client::Detach
                    } else {
                        Client::Bye(Bye::new(ByeKind::Quit, "terminal signal"))
                    };
                    let _ = sig_tx.send(Outbound::Msg(end));
                    return;
                }
            }
        })?;
    supervise_terminal_thread(signals_thread);

    let keys_thread = thread::Builder::new()
        .name("strop-tui-bridge-in".into())
        .spawn(move || read_tty_to_bridge(tty, tx, detach_agreed, clock))?;
    supervise_terminal_thread(keys_thread);
    Ok(())
}

fn read_tty_to_bridge(
    mut tty: Box<dyn Read + Send>,
    tx: mpsc::Sender<Outbound>,
    detach_agreed: bool,
    clock: MonotonicClock,
) {
    let mut decoder = super::decode::Decoder::default();
    let mut clicks = super::mouse::Clicks::default();
    let mut bytes = [0u8; READ_BYTES];
    let mut decoded = Vec::new();
    loop {
        let read = match tty.read(&mut bytes) {
            Ok(0) => {
                if detach_agreed {
                    let _ = tx.send(Outbound::Msg(Client::Detach));
                }
                return;
            }
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        decoder.feed(&bytes[..read], read == bytes.len(), &mut decoded);
        for event in decoded.drain(..) {
            let msg = match event {
                super::decode::Decoded::Key(key) => Client::Input(to_wire(Input::Key(key))),
                super::decode::Decoded::Paste(text) => Client::Input(to_wire(Input::Paste(text))),
                super::decode::Decoded::Focus(focused) => Client::Focus(focused),
                super::decode::Decoded::Mouse(mut mouse) => {
                    clicks.count(&mut mouse, clock.now());
                    Client::Input(to_wire(Input::Mouse(mouse)))
                }
            };
            if tx.send(Outbound::Msg(msg)).is_err() {
                return;
            }
        }
    }
}
