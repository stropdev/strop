use super::{
    clipboard::Clipboard,
    handoff::{self, TrySend},
    input::Mirror,
    seam::{self, Arc, AtomicU64, Ordering, Thread},
};
use crate::editor::events::{Request, RequestSender};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    sync::mpsc,
    time::Duration,
};
use strop_bridge::{
    codec, wirelog::WireLog, Agreed, Bye, ByeKind, Capability, Client, Hello, Server,
};
use tauten::cap::MonotonicClock;

pub(super) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
/// A negotiated connection's input half, with what both sides agreed on.
pub struct Transport(Box<dyn Read + Send>, WireLog, Agreed);
impl Transport {
    /// What both sides agreed on at the handshake.
    pub fn agreed(&self) -> &Agreed {
        &self.2
    }
    pub(super) fn log(&self) -> WireLog {
        self.1.clone()
    }
    /// The input half, the wire log and what was agreed, for a reader of its own.
    pub(super) fn into_parts(self) -> (Box<dyn Read + Send>, WireLog, Agreed) {
        (self.0, self.1, self.2)
    }
}
pub fn negotiate(log: WireLog) -> io::Result<Transport> {
    negotiate_over(
        BufReader::new(io::stdin()),
        io::stdout().lock(),
        &[
            Capability::Title,
            Capability::Theme,
            Capability::MouseCapture,
            Capability::Open,
            Capability::ClipboardChunks,
            Capability::Osc52Clipboard,
            Capability::ClipboardRead,
        ],
        log,
    )
}

/// The server's side of the handshake over any pair of streams: `capabilities` are what this
/// server names. A refusal is answered with its one `Bye`, and is also the error.
pub(crate) fn negotiate_over(
    mut input: impl BufRead + Send + 'static,
    mut output: impl Write,
    capabilities: &[Capability],
    log: WireLog,
) -> io::Result<Transport> {
    let output = &mut output;
    // Each side sends its Hello first, without waiting.
    let local = Hello::local(capabilities);
    codec::send_logged(output, &Server::Hello(local.clone()), &log)?;
    let outcome = match codec::receive_logged(&mut input, &log)? {
        Some(Client::Hello(peer)) => strop_bridge::negotiate(&local, &peer),
        Some(Client::Bye(bye)) => return Err(invalid(bye.detail)),
        _ => Err(Bye::new(ByeKind::Failed, "expected client Hello")),
    };
    // A side that refuses sends one Bye and stops; it does not wait for the peer's.
    match outcome {
        Ok(agreed) => Ok(Transport(Box::new(input), log, agreed)),
        Err(bye) => {
            codec::send_logged(output, &Server::Bye(bye.clone()), &log)?;
            Err(invalid(bye.detail))
        }
    }
}

/// The newest frame acknowledgement the reader has seen, for the editor loop.
/// The reader publishes with `fetch_max` and wakes the owner; the owner takes
/// with `swap(0)`. Sequence numbers start at 1, so 0 means "none".
#[derive(Clone)]
pub(super) struct AckSlot {
    seq: Arc<AtomicU64>,
    owner: Thread,
}
impl AckSlot {
    pub(crate) fn new() -> Self {
        Self {
            seq: Arc::new(AtomicU64::new(0)),
            owner: seam::current(),
        }
    }
    pub(crate) fn publish(&self, seq: u64) {
        self.seq.fetch_max(seq, Ordering::Release);
        self.owner.unpark();
    }
    pub(crate) fn take(&self) -> Option<u64> {
        let seq = self.seq.swap(0, Ordering::Acquire);
        (seq != 0).then_some(seq)
    }
}

struct OwnedThread {
    _handle: seam::JoinHandle<()>,
}
impl Drop for OwnedThread {
    fn drop(&mut self) {}
}

pub(super) struct Reader {
    ack: AckSlot,
    error: mpsc::Receiver<io::Error>,
    _thread: OwnedThread,
}
impl Reader {
    pub(crate) fn start(
        transport: Transport,
        input: RequestSender,
        clip: Clipboard,
    ) -> io::Result<Self> {
        let log = transport.log();
        let open = transport.agreed().capabilities.contains(&Capability::Open);
        Self::spawn(transport.0, log, input, clip, open)
    }
    fn spawn(
        stream: impl Read + Send + 'static,
        log: WireLog,
        input: RequestSender,
        clip: Clipboard,
        open: bool,
    ) -> io::Result<Self> {
        let (errors, error) = mpsc::channel();
        let ack = AckSlot::new();
        let published = ack.clone();
        let thread = seam::Builder::new()
            .name("strop-bridge-input".into())
            .spawn(move || {
                let result = read_loop(stream, &log, &input, &clip, open, |seq| {
                    published.publish(seq)
                });
                if let Err(e) = result.and(clip.close()) {
                    drop(errors.send(e));
                }
                // Ordered behind accepted input, including on EOF. The reader may
                // backpressure here, never the editor; after quit no join on stdin.
                input.send_blocking(Request::Quit).unwrap_or_default();
            })?;
        Ok(Self {
            ack,
            error,
            _thread: OwnedThread { _handle: thread },
        })
    }
    pub(crate) fn take_ack(&self) -> Option<u64> {
        self.ack.take()
    }
    pub(crate) fn error(&self) -> Option<io::Error> {
        self.error.try_recv().ok()
    }
}
/// What one client message asks of the reader.
pub(super) enum Inbound {
    /// A request for the editor.
    Request(Request),
    /// Taken here: an acknowledgement, a clipboard reply.
    Handled,
    /// `Close`: `Request::Close`, a request to quit as `:qa` would; the editor may refuse it.
    Close,
    /// The client's last message.
    Bye,
    /// `Detach`: close the window and keep the session.
    Detach,
}

/// Validate one client message and say what it asks. A resize outside the bound, a zero
/// acknowledgement and a second `Hello` end the connection.
///
/// `open` is whether `open` was agreed: an `Open` without it ends the connection (`BRIDGE-4`).
pub(super) fn inbound(
    msg: Client,
    clip: &Clipboard,
    ack: &impl Fn(u64),
    open: bool,
) -> io::Result<Inbound> {
    Ok(match msg {
        Client::Input(input) => Inbound::Request(Request::Input(input.mirror())),
        Client::Resize { cols, rows } => {
            if cols == 0 || rows == 0 || u32::from(cols) * u32::from(rows) > 131072 {
                return Err(invalid("invalid bridge grid size"));
            }
            Inbound::Request(Request::Resize {
                columns: cols,
                rows,
            })
        }
        Client::Focus(focus) => Inbound::Request(Request::Focus(focus)),
        Client::FrameAck { seq } => {
            if seq == 0 {
                return Err(invalid("invalid zero frame acknowledgement"));
            }
            ack(seq);
            Inbound::Handled
        }
        Client::ClipboardReply { id, result } => {
            clip.reply(id, result)?;
            Inbound::Handled
        }
        Client::ClipboardReplyBegin { id, total } => {
            clip.reply_begin(id, total)?;
            Inbound::Handled
        }
        Client::ClipboardReplyChunk { id, text } => {
            clip.reply_chunk(id, &text)?;
            Inbound::Handled
        }
        Client::SetClipboardCancel { transfer } => {
            clip.refuse_copy(transfer)?;
            Inbound::Handled
        }
        Client::Close => Inbound::Close,
        Client::Bye(_) => Inbound::Bye,
        Client::Detach => Inbound::Detach,
        Client::Open { path } if open => Inbound::Request(Request::Open { path }),
        Client::Open { .. } => return Err(invalid("Open was not agreed")),
        Client::Hello(_) => return Err(invalid("unexpected second Hello during session")),
    })
}

fn read_loop(
    mut stream: impl Read,
    log: &WireLog,
    input: &RequestSender,
    clip: &Clipboard,
    open: bool,
    ack: impl Fn(u64),
) -> io::Result<()> {
    while let Some(msg) = codec::receive_logged(&mut stream, log)? {
        match inbound(msg, clip, &ack, open)? {
            Inbound::Request(request) => {
                if input.send_blocking(request).is_err() {
                    break;
                }
            }
            Inbound::Handled => {}
            // `:qa` as a request, the session server's path: the editor may refuse it while a
            // buffer is modified, and then the client goes on.
            Inbound::Close => {
                if input.send_blocking(Request::Close).is_err() {
                    break;
                }
            }
            // The client's last message: as for the end of its output.
            Inbound::Bye => break,
            // `--ui-stdio` never names `detach`, so a client may not send it (BRIDGE-4).
            Inbound::Detach => return Err(invalid("Detach was not agreed")),
        }
    }
    Ok(())
}

/// A pipe write can stall indefinitely. Only the writer blocks on stdout.
/// One bounded batch in the channel, plus the current turn; no frame queue.
type Batch = Vec<Vec<u8>>;
pub(super) struct Writer {
    log: WireLog,
    tx: handoff::Sender<Batch>,
    pending: Batch,
    done: mpsc::Receiver<io::Result<()>>,
    _thread: OwnedThread,
    clock: MonotonicClock,
}
impl Writer {
    pub(crate) fn start(log: WireLog, clock: MonotonicClock) -> io::Result<Self> {
        Self::spawn(log, clock, || io::stdout().lock())
    }
    /// A writer over a stream the caller opened, for a session server's connection.
    pub(crate) fn over(
        log: WireLog,
        clock: MonotonicClock,
        stream: impl Write + Send + 'static,
    ) -> io::Result<Self> {
        Self::spawn(log, clock, move || stream)
    }
    /// The writer thread writes to the sink `open` makes on that thread.
    fn spawn<W: Write>(
        log: WireLog,
        clock: MonotonicClock,
        open: impl FnOnce() -> W + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = handoff::slot::<Batch>();
        let (result, done) = mpsc::channel();
        let owner = seam::current();
        let thread = seam::Builder::new()
            .name("strop-bridge-output".into())
            .spawn(move || {
                let run = || -> io::Result<()> {
                    let mut out = open();
                    while let Some(batch) = rx.recv() {
                        owner.unpark();
                        for packet in batch {
                            out.write_all(&packet)?;
                        }
                        out.flush()?;
                    }
                    Ok(())
                };
                drop(result.send(run()));
                owner.unpark();
            })?;
        Ok(Self {
            log,
            tx,
            pending: Vec::new(),
            done,
            _thread: OwnedThread { _handle: thread },
            clock,
        })
    }
    pub(crate) fn queue(&mut self, message: &Server) -> io::Result<usize> {
        let packet = codec::encode_logged(message, &self.log)?;
        let len = packet.len();
        self.pending.push(packet);
        Ok(len)
    }
    pub(crate) fn flush(&mut self) -> io::Result<bool> {
        if let Ok(result) = self.done.try_recv() {
            result?;
            return Err(io::Error::other("bridge writer stopped"));
        }
        if self.pending.is_empty() {
            return Ok(true);
        }
        match self.tx.try_send(std::mem::take(&mut self.pending)) {
            Ok(()) => Ok(true),
            Err(TrySend::Full(batch)) => {
                self.pending = batch;
                Ok(false)
            }
            Err(TrySend::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "bridge output disconnected",
            )),
        }
    }
    pub(crate) fn finish(self, bye: Bye) -> io::Result<()> {
        self.finish_waiting(bye, seam::park_timeout)
    }
    /// [`Writer::finish`] from a thread that is not the writer's owner, which the writer
    /// thread does not wake: it polls instead of parking.
    pub(crate) fn finish_polling(self, bye: Bye) -> io::Result<()> {
        self.finish_waiting(bye, |left| {
            std::thread::sleep(left.min(Duration::from_millis(5)));
        })
    }
    fn finish_waiting(mut self, bye: Bye, wait: impl Fn(Duration)) -> io::Result<()> {
        self.queue(&Server::Bye(bye))?;
        let deadline = self.clock.now() + Duration::from_secs(2);
        while !self.flush()? {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "bridge output did not drain",
                ));
            }
            wait(left);
        }
        let left = deadline.saturating_duration_since(self.clock.now());
        drop(self.tx);
        self.done.recv_timeout(left).map_err(io::Error::other)?
    }
}

/// Loom campaigns (#516) over the real ack slot, reader loop and writer
/// hand-off: no lost wake-up (a lost one is a loom deadlock), no lost or
/// reordered acknowledgement, every queued batch written once, in order.
#[cfg(all(test, strop_loom))]
mod loom_tests {
    use super::*;
    use crate::editor::events::{channel, Event, TryRecvError};
    use std::io::Cursor;
    use strop_bridge::Client;

    fn model(body: impl Fn() + Sync + Send + 'static) {
        let mut builder = loom::model::Builder::new();
        builder.preemption_bound = Some(3);
        builder.check(body);
    }

    #[test]
    fn loom_ack_slot_takes_are_increasing_and_the_last_is_never_lost() {
        model(|| {
            let slot = AckSlot::new();
            let publisher = slot.clone();
            let reader = loom::thread::spawn(move || {
                for seq in 1..=3 {
                    publisher.publish(seq);
                }
            });
            let mut last = 0;
            while last < 3 {
                match slot.take() {
                    Some(seq) => {
                        assert!(
                            seq > last,
                            "acknowledgements never go back: {seq} after {last}"
                        );
                        last = seq;
                    }
                    // The reader's unpark is retained: no lost wake-up.
                    None => loom::thread::park(),
                }
            }
            reader.join().unwrap();
            assert_eq!(
                slot.take(),
                None,
                "a taken acknowledgement is not taken twice"
            );
        });
    }

    #[test]
    fn loom_ack_slot_publish_wakes_the_parked_owner() {
        model(|| {
            let slot = AckSlot::new();
            let publisher = slot.clone();
            let reader = loom::thread::spawn(move || publisher.publish(7));
            let seq = loop {
                if let Some(seq) = slot.take() {
                    break seq;
                }
                loom::thread::park();
            };
            assert_eq!(seq, 7);
            reader.join().unwrap();
        });
    }

    #[test]
    fn loom_reader_publishes_acks_before_the_quit_intent() {
        model(|| {
            let mut wire = Vec::new();
            for message in [
                Client::FrameAck { seq: 1 },
                Client::Resize { cols: 80, rows: 24 },
                Client::FrameAck { seq: 2 },
                Client::Bye(strop_bridge::Bye::new(strop_bridge::ByeKind::Quit, "")),
            ] {
                wire.extend(codec::encode(&message).unwrap());
            }
            let (input_tx, input) = channel();
            let reader = Reader::spawn(
                Cursor::new(wire),
                WireLog::off(),
                input_tx.into_requests(),
                Clipboard::new(strop_host::cap::mint_host_caps().clock),
                false,
            )
            .unwrap();
            let (mut last, mut resized) = (0, false);
            loop {
                if let Some(seq) = reader.take_ack() {
                    assert!(seq > last, "acknowledgements never go back");
                    last = seq;
                }
                match input.try_recv() {
                    Ok(Event::Request(Request::Resize { .. })) => resized = true,
                    Ok(Event::Request(Request::Quit)) => break,
                    Ok(_) => panic!("unexpected event"),
                    Err(TryRecvError::Empty) => loom::thread::yield_now(),
                    Err(TryRecvError::Disconnected) => panic!("quit intent lost"),
                }
            }
            if let Some(seq) = reader.take_ack() {
                last = seq;
            }
            assert_eq!(
                last, 2,
                "the quit intent is ordered behind every acknowledgement"
            );
            assert!(resized, "accepted input precedes the quit intent");
            assert!(reader.error().is_none());
        });
    }

    struct Sink(Arc<seam::Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            seam::lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn loom_writer_wakes_the_owner_and_writes_every_batch_once_in_order() {
        model(|| {
            let sink = Arc::new(seam::Mutex::new(Vec::new()));
            let mut writer =
                Writer::spawn(WireLog::off(), strop_host::cap::mint_host_caps().clock, {
                    let sink = sink.clone();
                    move || Sink(sink)
                })
                .unwrap();
            for byte in 1u8..=3 {
                writer.pending.push(vec![byte]);
                while !writer.flush().unwrap() {
                    loom::thread::park(); // the writer unparks when the slot has room
                }
            }
            let Writer { tx, done, .. } = writer;
            drop(tx);
            let stopped = loop {
                if let Ok(result) = done.try_recv() {
                    break result;
                }
                loom::thread::park();
            };
            stopped.unwrap();
            assert_eq!(*seam::lock(&sink), [1, 2, 3]);
        });
    }
}

#[cfg(all(test, not(strop_loom)))]
mod read_loop_tests {
    use super::*;
    use crate::editor::events::channel;
    use std::{cell::RefCell, io::Cursor};

    /// What the loop made of `messages`: its result and the acknowledgements it passed on.
    fn run(messages: &[Client]) -> (io::Result<()>, Vec<u64>, usize) {
        let mut wire = Vec::new();
        for message in messages {
            wire.extend(codec::encode(message).unwrap());
        }
        let (tx, rx) = channel();
        let acks = RefCell::new(Vec::new());
        let result = read_loop(
            Cursor::new(wire),
            &WireLog::off(),
            &tx.into_requests(),
            &Clipboard::new(strop_host::cap::mint_host_caps().clock),
            false,
            |seq| acks.borrow_mut().push(seq),
        );
        let mut events = 0;
        while rx.try_recv().is_ok() {
            events += 1;
        }
        (result, acks.into_inner(), events)
    }

    fn resized(cols: u16, rows: u16) -> bool {
        run(&[Client::Resize { cols, rows }]).0.is_ok()
    }

    #[test]
    fn a_resize_is_bounded_by_zero_and_by_the_cell_count() {
        assert!(resized(80, 24));
        assert!(!resized(0, 24));
        assert!(!resized(80, 0));
        assert!(!resized(0, 0));
        // 131072 cells is the largest grid: exactly at it passes, one more does not
        assert!(resized(512, 256));
        assert!(!resized(513, 256));
        assert!(!resized(1024, 129));
        // a product past the limit whose sum is small
        assert!(!resized(512, 512));
        assert!(resized(1, 1));
        assert!(resized(65535, 2));
        assert!(!resized(65535, 3));
    }

    #[test]
    fn a_frame_acknowledgement_is_passed_on_unless_it_is_zero() {
        let (result, acks, events) = run(&[
            Client::FrameAck { seq: 1 },
            Client::FrameAck { seq: 9 },
            Client::Bye(strop_bridge::Bye::new(strop_bridge::ByeKind::Quit, "")),
        ]);
        assert!(result.is_ok());
        assert_eq!(acks, vec![1, 9]);
        assert_eq!(events, 0);
        let (result, acks, _) = run(&[Client::FrameAck { seq: 0 }, Client::FrameAck { seq: 5 }]);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(acks.is_empty());
    }

    #[test]
    fn close_is_a_request_and_bye_ends_the_loop_and_a_handshake_is_refused_mid_session() {
        let (result, _, events) = run(&[
            Client::Resize { cols: 80, rows: 24 },
            Client::Close,
            Client::Bye(strop_bridge::Bye::new(strop_bridge::ByeKind::Quit, "")),
            Client::Resize {
                cols: 100,
                rows: 40,
            },
        ]);
        assert!(result.is_ok());
        assert_eq!(
            events, 2,
            "the resize and the close, not the resize after the Bye"
        );
        let (result, _, _) = run(&[Client::Hello(Hello::local(&[]))]);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
