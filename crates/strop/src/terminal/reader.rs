//! The input threads: tty bytes through the [`Decoder`], SIGWINCH into
//! a size report, SIGTERM/SIGHUP into the orderly quit. All block on the
//! OS only — never the UI thread — and park against backpressure instead
//! of dropping input (0056 AR06).
//!
//! Input comes from `/dev/tty`, not stdin, so `cmd | strop -` keeps a
//! keyboard while stdin carries the document: a third thread streams
//! stdin into the editor as it arrives (`tail -f log | strop -`).
use super::decode::{Decoded, Decoder};
use std::io::{self, Read};
use strop_server::{
    input::{is_interrupt, Input, Interrupt, Request, RequestSender, StdinSink},
    recording, HostCaps, LocalFs,
};
use tauten::cap::MonotonicClock;

/// Large enough that one read holds any burst a terminal writes at once;
/// a read that fills it says more bytes are already waiting.
const READ_BYTES: usize = 4096;

/// Open the controlling terminal (`/dev/tty`), falling back to stdin when it is a TTY.
pub(super) fn open_tty(files: LocalFs) -> io::Result<Box<dyn Read + Send>> {
    match files.open("/dev/tty") {
        Ok(tty) => Ok(Box::new(tty)),
        Err(_) if std::io::IsTerminal::is_terminal(&io::stdin()) => Ok(Box::new(io::stdin())),
        Err(error) => Err(error),
    }
}

pub(super) fn spawn(
    sender: RequestSender,
    interrupt: Interrupt,
    caps: &HostCaps,
) -> io::Result<()> {
    let clock = caps.clock;
    let tty = open_tty(caps.files)?;
    use signal_hook::consts::{SIGHUP, SIGTERM, SIGWINCH};
    let mut signals = signal_hook::iterator::Signals::new([SIGWINCH, SIGTERM, SIGHUP])?;
    let signalled = sender.clone();
    let signals_thread = std::thread::spawn(move || {
        let mut terminating = false;
        for signal in signals.forever() {
            let event = if signal == SIGWINCH {
                let Ok((columns, rows)) = crossterm::terminal::size() else {
                    continue;
                };
                recording::resize(columns, rows);
                Request::Resize { columns, rows }
            } else if terminating {
                // a second request while the orderly quit is still
                // running ends the process the default way
                super::best_effort(signal_hook::low_level::emulate_default_handler(signal));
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
    supervise_terminal_thread(signals_thread);
    let keys_thread = std::thread::spawn(move || read_keys(tty, sender, interrupt, clock));
    supervise_terminal_thread(keys_thread);
    Ok(())
}

/// `strop -`: forward stdin as text chunks, then its end. Chunks split
/// only at character boundaries; invalid bytes become U+FFFD.
pub(super) fn spawn_stdin(sender: StdinSink) {
    let stdin_thread = std::thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut bytes = [0u8; READ_BYTES];
        let mut pending = Vec::new();
        loop {
            let read = match stdin.read(&mut bytes) {
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    recording::read_error("stdin_read", &error);
                    0
                }
            };
            pending.extend_from_slice(&bytes[..read]);
            let text = take_text(&mut pending, read == 0);
            if !text.is_empty() && sender.send(Some(text)).is_err() {
                return;
            }
            if read == 0 {
                super::best_effort(sender.send(None));
                return;
            }
        }
    });
    supervise_terminal_thread(stdin_thread);
}

pub(super) fn supervise_terminal_thread(handle: std::thread::JoinHandle<()>) {
    use std::sync::{Mutex, OnceLock};
    static THREADS: OnceLock<Mutex<Vec<std::thread::JoinHandle<()>>>> = OnceLock::new();
    let tracked = THREADS.get_or_init(|| Mutex::new(Vec::new()));
    {
        let mut guard = tracked.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(handle);
    }
    loop {
        let next = {
            let mut guard = tracked.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .position(std::thread::JoinHandle::is_finished)
                .map(|pos| guard.swap_remove(pos))
        };
        let Some(thread) = next else { break };
        let _ = thread.join();
    }
}

/// The decodable prefix of `pending`, holding back a character cut by
/// the read boundary unless the stream ended.
fn take_text(pending: &mut Vec<u8>, end: bool) -> String {
    let mut cut = pending.len();
    if !end {
        // a lead byte within the last three whose sequence is unfinished
        for back in 1..=pending.len().min(3) {
            let byte = pending[pending.len() - back];
            if byte & 0xc0 == 0x80 {
                continue;
            }
            let width = match byte {
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf7 => 4,
                _ => 1,
            };
            if width > back {
                cut = pending.len() - back;
            }
            break;
        }
    }
    let text = String::from_utf8_lossy(&pending[..cut]).into_owned();
    pending.drain(..cut);
    text
}

fn read_keys(
    mut tty: Box<dyn Read + Send>,
    sender: RequestSender,
    interrupt: Interrupt,
    clock: MonotonicClock,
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
                recording::read_error("terminal_read", &error);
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
                    clicks.count(&mut mouse, clock.now());
                    Request::Input(Input::Mouse(mouse))
                }
            };
            // A command running on the input thread sees Ctrl-C now;
            // the key itself follows in order.
            if matches!(&event, Request::Input(input) if is_interrupt(input)) {
                interrupt.raise();
            }
            // FIFO input ownership is resolved by the engine, never here.
            if sender.send_blocking(event).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stdin_chunks_split_only_between_characters() {
        let mut pending = "ab界".as_bytes()[..4].to_vec();
        assert_eq!(super::take_text(&mut pending, false), "ab");
        pending.extend_from_slice(&"界".as_bytes()[2..]);
        assert_eq!(super::take_text(&mut pending, false), "界");
        assert!(pending.is_empty());
        let mut cut = vec![b'x', 0xe7];
        assert_eq!(
            super::take_text(&mut cut, true),
            "x\u{fffd}",
            "the end flushes"
        );
    }
}
