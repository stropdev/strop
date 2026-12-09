//! The input threads: tty bytes through the [`Decoder`], SIGWINCH into
//! a size report, SIGTERM/SIGHUP into the orderly quit. All block on the
//! OS only — never the UI thread — and park against backpressure instead
//! of dropping input (0056 AR06).
//!
//! Input comes from `/dev/tty`, not stdin, so `cmd | strop -` keeps a
//! keyboard while stdin carries the document: a third thread streams
//! stdin into the editor as it arrives (`tail -f log | strop -`).
use super::decode::{Decoded, Decoder};
use crate::editor::events::{Request, RequestSender};
use std::io::{self, Read};
use strop_core::frontend_input::Input;
use strop_trace::{record_with, EventKind};

/// Large enough that one read holds any burst a terminal writes at once;
/// a read that fills it says more bytes are already waiting.
const READ_BYTES: usize = 4096;

pub(super) fn spawn(
    sender: RequestSender,
    interrupt: crate::editor::interrupt::Interrupt,
) -> io::Result<()> {
    // Without a controlling terminal, a terminal stdin is the keyboard.
    let tty: Box<dyn Read + Send> = match std::fs::File::open("/dev/tty") {
        Ok(tty) => Box::new(tty),
        Err(_) if std::io::IsTerminal::is_terminal(&io::stdin()) => Box::new(io::stdin()),
        Err(error) => return Err(error),
    };
    use signal_hook::consts::{SIGHUP, SIGTERM, SIGWINCH};
    let mut signals = signal_hook::iterator::Signals::new([SIGWINCH, SIGTERM, SIGHUP])?;
    let signalled = sender.clone();
    std::thread::spawn(move || {
        let mut terminating = false;
        for signal in signals.forever() {
            let event = if signal == SIGWINCH {
                let Ok((columns, rows)) = crossterm::terminal::size() else {
                    continue;
                };
                record_with(
                    EventKind::Resize,
                    || serde_json::json!({"columns":columns,"rows":rows}),
                );
                Request::Resize { columns, rows }
            } else if terminating {
                // a second request while the orderly quit is still
                // running ends the process the default way
                let _ = signal_hook::low_level::emulate_default_handler(signal);
                return;
            } else {
                // SIGTERM/SIGHUP: the orderly quit — final checkpoint,
                // then the terminal is restored as on `:q`
                terminating = true;
                Request::Quit
            };
            if signalled.send_blocking(event).is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || read_keys(tty, sender, interrupt));
    Ok(())
}

fn read_keys(
    mut tty: Box<dyn Read + Send>,
    sender: RequestSender,
    interrupt: crate::editor::interrupt::Interrupt,
) {
    let mut decoder = Decoder::default();
    let mut clicks = super::mouse::Clicks::default();
    let mut bytes = [0u8; READ_BYTES];
    let mut decoded = Vec::new();
    loop {
        let read = match tty.read(&mut bytes) {
            Ok(0) => return,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                record_with(
                    EventKind::Error,
                    || serde_json::json!({"source":"terminal_read","message":error.to_string()}),
                );
                return;
            }
        };
        decoder.feed(&bytes[..read], read == bytes.len(), &mut decoded);
        for event in decoded.drain(..) {
            let event = match event {
                Decoded::Key(key) => Request::Input(Input::Key(key)),
                Decoded::Paste(text) => Request::Input(Input::Paste(text)),
                Decoded::Focus(focused) => Request::Focus(focused),
                Decoded::Mouse(mut mouse) => {
                    clicks.count(&mut mouse, std::time::Instant::now());
                    Request::Input(Input::Mouse(mouse))
                }
            };
            // A command running on the input thread sees Ctrl-C now;
            // the key itself follows in order.
            if matches!(&event, Request::Input(input) if crate::editor::interrupt::is_interrupt(input))
            {
                interrupt.raise();
            }
            // FIFO input ownership is resolved by the engine, never here.
            if sender.send_blocking(event).is_err() {
                return;
            }
        }
    }
}
