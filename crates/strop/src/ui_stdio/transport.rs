use super::{clipboard::Clipboard, input::Mirror};
use crate::editor::events::{Request, RequestSender};
use std::{
    io::{self, BufReader, Read, Write},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use strop_bridge::{codec, wirelog::WireLog, Client, Server, PROTOCOL};

pub(super) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
pub(crate) struct Transport(BufReader<io::Stdin>, WireLog);
impl Transport {
    pub(super) fn log(&self) -> WireLog {
        self.1.clone()
    }
}
pub(crate) fn negotiate(log: WireLog) -> io::Result<Transport> {
    let mut input = BufReader::new(io::stdin());
    let mut output = io::stdout().lock();
    codec::send_logged(
        &mut output,
        &Server::Hello {
            protocol: PROTOCOL,
            strop_version: env!("CARGO_PKG_VERSION").into(),
        },
        &log,
    )?;
    let reason = match codec::receive_logged(&mut input, &log)? {
        Some(Client::Hello { protocol }) => strop_bridge::mismatch(protocol),
        Some(Client::Bye { reason }) => return Err(invalid(reason)),
        _ => Some("expected client Hello".into()),
    };
    if let Some(reason) = reason {
        codec::send_logged(
            &mut output,
            &Server::Bye {
                reason: reason.clone(),
            },
            &log,
        )?;
        return Err(invalid(reason));
    }
    Ok(Transport(input, log))
}

pub(super) struct Reader {
    ack: Arc<AtomicU64>,
    error: mpsc::Receiver<io::Error>,
}
impl Reader {
    pub fn start(transport: Transport, input: RequestSender, clip: Clipboard) -> io::Result<Self> {
        let log = transport.log();
        let owner = thread::current();
        let (errors, error) = mpsc::channel();
        let ack = Arc::new(AtomicU64::new(0));
        let published = ack.clone();
        thread::Builder::new()
            .name("strop-bridge-input".into())
            .spawn(move || {
                let result = read_loop(transport.0, &log, &input, &clip, |seq| {
                    published.fetch_max(seq, Ordering::Release);
                    owner.unpark();
                });
                if let Err(e) = result.and(clip.close()) {
                    let _ = errors.send(e);
                }
                // Ordered behind accepted input, including on EOF. The reader may
                // backpressure here, never the editor; after quit no join on stdin.
                let _ = input.send_blocking(Request::Quit);
            })?;
        Ok(Self { ack, error })
    }
    pub fn take_ack(&self) -> Option<u64> {
        let seq = self.ack.swap(0, Ordering::Acquire);
        (seq != 0).then_some(seq)
    }
    pub fn error(&self) -> Option<io::Error> {
        self.error.try_recv().ok()
    }
}
fn read_loop(
    mut stream: impl Read,
    log: &WireLog,
    input: &RequestSender,
    clip: &Clipboard,
    ack: impl Fn(u64),
) -> io::Result<()> {
    while let Some(msg) = codec::receive_logged(&mut stream, log)? {
        let event = match msg {
            Client::Input(input) => Request::Input(input.mirror()),
            Client::Resize { cols, rows } => {
                if cols == 0 || rows == 0 || u32::from(cols) * u32::from(rows) > 131072 {
                    return Err(invalid("invalid bridge grid size"));
                }
                Request::Resize {
                    columns: cols,
                    rows,
                }
            }
            Client::Focus(focus) => Request::Focus(focus),
            Client::FrameAck { seq } => {
                if seq == 0 {
                    return Err(invalid("invalid zero frame acknowledgement"));
                }
                ack(seq);
                continue;
            }
            Client::ClipboardReply { id, result } => {
                clip.reply(id, result)?;
                continue;
            }
            Client::Close => break,
            Client::Hello { .. } | Client::Bye { .. } => {
                return Err(invalid("unexpected handshake message during session"))
            }
        };
        if input.send_blocking(event).is_err() {
            break;
        }
    }
    Ok(())
}

/// A pipe write can stall indefinitely. Only the writer blocks on stdout.
/// One bounded batch in the channel, plus the current turn; no frame queue.
type Batch = Vec<Vec<u8>>;
pub(super) struct Writer {
    log: WireLog,
    tx: mpsc::SyncSender<Batch>,
    pending: Batch,
    done: mpsc::Receiver<io::Result<()>>,
}
impl Writer {
    pub fn start(log: WireLog) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Batch>(1);
        let (result, done) = mpsc::channel();
        let owner = thread::current();
        thread::Builder::new()
            .name("strop-bridge-output".into())
            .spawn(move || {
                let run = || -> io::Result<()> {
                    let mut out = io::stdout().lock();
                    for batch in rx {
                        owner.unpark();
                        for packet in batch {
                            out.write_all(&packet)?;
                        }
                        out.flush()?;
                    }
                    Ok(())
                };
                let _ = result.send(run());
                owner.unpark();
            })?;
        Ok(Self {
            log,
            tx,
            pending: Vec::new(),
            done,
        })
    }
    pub fn queue(&mut self, message: &Server) -> io::Result<()> {
        self.pending.push(codec::encode_logged(message, &self.log)?);
        Ok(())
    }
    pub fn flush(&mut self) -> io::Result<bool> {
        if let Ok(result) = self.done.try_recv() {
            result?;
            return Err(io::Error::other("bridge writer stopped"));
        }
        if self.pending.is_empty() {
            return Ok(true);
        }
        match self.tx.try_send(std::mem::take(&mut self.pending)) {
            Ok(()) => Ok(true),
            Err(mpsc::TrySendError::Full(batch)) => {
                self.pending = batch;
                Ok(false)
            }
            Err(mpsc::TrySendError::Disconnected(_)) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "bridge output disconnected",
            )),
        }
    }
    pub fn finish(mut self, reason: String) -> io::Result<()> {
        self.queue(&Server::Bye { reason })?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !self.flush()? {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "bridge output did not drain",
                ));
            }
            thread::park_timeout(left);
        }
        drop(self.tx);
        self.done
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(io::Error::other)?
    }
}
