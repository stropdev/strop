//! Bridge link benchmark (#1098): typing echo, held-key frame rate, streaming,
//! key-behind-scroll latency, and Protocol 3 frame wire sizes over a delayed,
//! bandwidth-limited relay.
use super::Bench;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauten::cap::MonotonicClock;

use strop_bridge::{
    codec,
    frames::Mirror,
    input::{Input, KeyCode, KeyEvent, KeyKind, KeyState, Modifiers},
    Client, Frame, Hello, Server,
};

use super::{gen_source, Fixture};

const FRAME_WAIT: Duration = Duration::from_secs(20);

/// One simulated link: round-trip delay and optional downstream bandwidth ceiling.
#[derive(Clone, Copy)]
struct Link {
    label: &'static str,
    rtt_ms: u64,
    bits_per_sec: Option<u64>,
}

const LINKS: [Link; 6] = [
    Link {
        label: "0ms / unlimited",
        rtt_ms: 0,
        bits_per_sec: None,
    },
    Link {
        label: "50ms / unlimited",
        rtt_ms: 50,
        bits_per_sec: None,
    },
    Link {
        label: "100ms / unlimited",
        rtt_ms: 100,
        bits_per_sec: None,
    },
    Link {
        label: "50ms / 5 Mbit/s",
        rtt_ms: 50,
        bits_per_sec: Some(5_000_000),
    },
    Link {
        label: "100ms / 5 Mbit/s",
        rtt_ms: 100,
        bits_per_sec: Some(5_000_000),
    },
    Link {
        label: "100ms / 1 Mbit/s",
        rtt_ms: 100,
        bits_per_sec: Some(1_000_000),
    },
];

/// Compute when a packet of `bytes` arriving at `arrived` finishes delivery after one-way
/// `delay` and downstream serialization at `bits_per_sec` (monotonic token bucket).
fn release_time(
    arrived: Instant,
    bytes: usize,
    delay: Duration,
    bits_per_sec: Option<u64>,
    bucket_free: &mut Instant,
) -> Instant {
    let after_delay = arrived + delay;
    let Some(bps) = bits_per_sec else {
        return after_delay;
    };
    let start = (*bucket_free).max(after_delay);
    let nanos = (bytes as u128)
        .saturating_mul(8)
        .saturating_mul(1_000_000_000)
        .div_ceil(u128::from(bps.max(1)));
    let finish = start + Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX));
    *bucket_free = finish;
    finish
}

fn sleep_until(clock: MonotonicClock, target: Instant) {
    let now = clock.now();
    if target > now {
        thread::sleep(target - now);
    }
}

struct RelayedPeer {
    child: Child,
    tx_client: Option<mpsc::Sender<(Instant, Vec<u8>)>>,
    rx_server: mpsc::Receiver<io::Result<Option<(Server, usize)>>>,
    mirror: Mirror,
    clock: MonotonicClock,
    threads: Vec<thread::JoinHandle<()>>,
}

impl RelayedPeer {
    fn spawn(
        bench: &Bench,
        dir: &Path,
        home: &Path,
        args: &[&str],
        link: Link,
    ) -> io::Result<Self> {
        bench.caps.files.create_dir_all(home)?;
        let bin = super::felt::binary(bench)?;
        let clock = bench.caps.clock;
        let mut child = bench
            .caps
            .programs
            .command(bin)?
            .arg("--ui-stdio")
            .args(args)
            .current_dir(dir)
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("no stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("no stdout"))?;
        let half_rtt = Duration::from_millis(link.rtt_ms / 2);
        let (tx_client, rx_client) = mpsc::channel::<(Instant, Vec<u8>)>();
        let (tx_server, rx_server) = mpsc::channel();

        let up = thread::spawn(move || {
            for (due, packet) in rx_client {
                sleep_until(clock, due);
                if stdin.write_all(&packet).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        });
        let down = thread::spawn(move || {
            let mut stream = BufReader::new(stdout);
            let mut bucket = clock.now();
            loop {
                match read_packet_sized::<Server>(&mut stream) {
                    Ok(Some((msg, wire_len))) => {
                        if link.rtt_ms > 0 || link.bits_per_sec.is_some() {
                            let due = release_time(
                                clock.now(),
                                wire_len,
                                half_rtt,
                                link.bits_per_sec,
                                &mut bucket,
                            );
                            sleep_until(clock, due);
                        }
                        if tx_server.send(Ok(Some((msg, wire_len)))).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {
                        let _ = tx_server.send(Ok(None));
                        break;
                    }
                    Err(e) => {
                        let _ = tx_server.send(Err(e));
                        break;
                    }
                }
            }
        });

        let mut peer = Self {
            child,
            tx_client: Some(tx_client),
            rx_server,
            mirror: Mirror::new(),
            clock,
            threads: vec![up, down],
        };
        peer.handshake(half_rtt)?;
        Ok(peer)
    }

    fn send(&self, msg: &Client, delay: Duration) -> io::Result<()> {
        let packet = codec::encode(msg)?;
        let tx = self
            .tx_client
            .as_ref()
            .ok_or_else(|| io::Error::other("relay closed"))?;
        tx.send((self.clock.now() + delay, packet))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "relay closed"))
    }

    fn recv(&self, wait: Duration) -> io::Result<(Server, usize)> {
        match self.rx_server.recv_timeout(wait) {
            Ok(Ok(Some(pair))) => Ok(pair),
            Ok(Ok(None)) => Err(io::Error::other("bridge closed output")),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "bridge timed out")),
        }
    }

    fn handshake(&mut self, delay: Duration) -> io::Result<()> {
        match self.recv(FRAME_WAIT)? {
            (Server::Hello(_), _) => {}
            (other, _) => return Err(io::Error::other(format!("expected Hello, got {other:?}"))),
        }
        self.send(&Client::Hello(Hello::local(&[])), delay)
    }

    fn apply_frame(&mut self, frame: Frame, delay: Duration) -> io::Result<()> {
        let seq = self.mirror.apply(frame).map_err(io::Error::from)?;
        self.send(&Client::FrameAck { seq }, delay)
    }

    fn key(&self, code: KeyCode, delay: Duration) -> io::Result<()> {
        self.send(
            &Client::Input(Input::Key(KeyEvent {
                code,
                modifiers: Modifiers::default(),
                kind: KeyKind::Press,
                state: KeyState::default(),
            })),
            delay,
        )
    }

    fn wait_for(
        &mut self,
        what: &str,
        delay: Duration,
        mut pred: impl FnMut(&Mirror, usize) -> bool,
    ) -> io::Result<usize> {
        let deadline = self.clock.now() + FRAME_WAIT;
        loop {
            let left = deadline.saturating_duration_since(self.clock.now());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("expected bridge frame never arrived ({what})"),
                ));
            }
            match self.recv(left) {
                Ok((Server::Frame(frame), bytes)) => {
                    self.apply_frame(frame, delay)?;
                    if pred(&self.mirror, bytes) {
                        return Ok(bytes);
                    }
                }
                Ok((Server::Bye(bye), _)) => {
                    return Err(io::Error::other(format!(
                        "session ended ({what}): {}",
                        bye.detail
                    )));
                }
                Ok(_) => {}
                Err(e) => return Err(io::Error::new(e.kind(), format!("{e} ({what})"))),
            }
        }
    }
}

impl Drop for RelayedPeer {
    fn drop(&mut self) {
        self.tx_client.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

fn read_packet_sized<M: codec::WireMessage>(
    input: &mut impl Read,
) -> io::Result<Option<(M, usize)>> {
    let mut header = [0u8; 4];
    loop {
        match input.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    input.read_exact(&mut header[1..])?;
    let len = usize::try_from(u32::from_le_bytes(header))
        .map_err(|e| io::Error::new(io::ErrorKind::FileTooLarge, e))?;
    if len == 0 || len > codec::MAX_PAYLOAD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid packet length",
        ));
    }
    let mut raw = Vec::with_capacity(4 + len);
    raw.extend_from_slice(&header);
    raw.resize(4 + len, 0);
    input.read_exact(&mut raw[4..])?;
    let msg = codec::receive::<M>(&mut raw.as_slice())?;
    Ok(msg.map(|m| (m, raw.len())))
}

fn measure_frame_sizes(bench: &Bench, dir: &Path) -> io::Result<()> {
    let link = LINKS[0];
    let delay = Duration::ZERO;
    let mut peer = RelayedPeer::spawn(bench, dir, &dir.join("home-sizes"), &["src.rs"], link)?;
    println!("bridge_link frame wire sizes (Protocol 3 binary styled spans):");
    for (cols, rows) in [(80, 24), (160, 50), (200, 60)] {
        peer.send(&Client::Resize { cols, rows }, delay)?;
        let bytes = peer.wait_for("resize", delay, |m, _| {
            m.size() == (cols, rows) && (0..m.rows().len()).any(|r| m.row_text(r).contains("work_"))
        })?;
        println!("  full {cols}x{rows:<3}   {bytes:>6} bytes");
    }
    peer.key(KeyCode::Char('j'), delay)?;
    let move_bytes = peer.wait_for("cursor move", delay, |_, _| true)?;
    println!("  cursor move  {move_bytes:>6} bytes");
    peer.key(KeyCode::Char('i'), delay)?;
    peer.wait_for("insert", delay, |_, _| true)?;
    peer.key(KeyCode::Char('Z'), delay)?;
    let type_bytes = peer.wait_for("typing echo", delay, |m, _| {
        (0..m.rows().len()).any(|r| m.row_text(r).contains("Zfn work_"))
    })?;
    println!("  typing echo  {type_bytes:>6} bytes");
    Ok(())
}

fn measure_link(bench: &Bench, dir: &Path, idx: usize, link: Link) -> io::Result<()> {
    let delay = Duration::from_millis(link.rtt_ms / 2);
    let mut peer = RelayedPeer::spawn(
        bench,
        dir,
        &dir.join(format!("home-{idx}")),
        &["src.rs"],
        link,
    )?;
    peer.send(
        &Client::Resize {
            cols: 160,
            rows: 50,
        },
        delay,
    )?;
    peer.wait_for("initial 160x50", delay, |m, _| {
        m.size() == (160, 50) && (0..m.rows().len()).any(|r| m.row_text(r).contains("work_"))
    })?;

    // 1. Typing at 12 keys/s in Insert mode.
    peer.key(KeyCode::Char('i'), delay)?;
    peer.wait_for("enter insert", delay, |m, _| {
        (0..m.rows().len()).any(|r| m.row_text(r).contains("INSERT"))
    })?;
    let key_count = if bench.smoke { 5 } else { 24 };
    let mut typing = bench.op("typing");
    let mut expected = String::new();
    for i in 0..key_count {
        let ch = (b'a' + (i % 26) as u8) as char;
        expected.push(ch);
        let sent = bench.now();
        peer.key(KeyCode::Char(ch), delay)?;
        let needle = format!("{expected}fn work_");
        peer.wait_for("typing key", delay, |m, _| {
            (0..m.rows().len()).any(|r| m.row_text(r).contains(&needle))
        })?;
        typing.samples.push(sent.elapsed());
        if !bench.smoke {
            sleep_until(bench.caps.clock, sent + Duration::from_millis(83));
        }
    }
    // Two Escapes ensure both any completion popup and Insert mode close cleanly.
    peer.key(KeyCode::Escape, delay)?;
    peer.key(KeyCode::Escape, delay)?;
    peer.wait_for("return normal", delay, |m, _| {
        (0..m.rows().len()).any(|r| m.row_text(r).contains("NORMAL"))
    })?;

    // 2. Held `j` at 30/s (cursor motion + scroll).
    let steps = if bench.smoke { 6 } else { 30 };
    let start = bench.now();
    let mut frames_seen = 0usize;
    let mut max_gap = Duration::ZERO;
    let mut last_frame = start;
    for i in 0..steps {
        peer.key(KeyCode::Char('j'), delay)?;
        let target = start + Duration::from_millis((i as u64 + 1) * 33);
        while let Ok((Server::Frame(frame), _)) = peer.recv(Duration::from_millis(1)) {
            let now = bench.now();
            max_gap = max_gap.max(now.saturating_duration_since(last_frame));
            last_frame = now;
            frames_seen += 1;
            peer.apply_frame(frame, delay)?;
        }
        if !bench.smoke {
            sleep_until(bench.caps.clock, target);
        }
    }
    let elapsed = start.elapsed().as_secs_f64().max(0.001);
    let fps = frames_seen as f64 / elapsed;

    // 3. Key behind a scroll: send `I` + unique marker right after scroll burst.
    let sent = bench.now();
    peer.key(KeyCode::Char('I'), delay)?;
    peer.key(KeyCode::Char('Q'), delay)?;
    peer.wait_for("behind scroll", delay, |m, _| {
        (0..m.rows().len()).any(|r| m.row_text(r).contains("Qfn work_"))
    })?;
    let behind_scroll = sent.elapsed();

    println!("bridge_link [{}]:", link.label);
    typing.report();
    println!(
        "  held_j         frames={frames_seen:<3} fps={fps:>5.1} max_gap={:>6.1} ms",
        max_gap.as_secs_f64() * 1000.0
    );
    println!(
        "  behind_scroll  latency={:>6.1} ms",
        behind_scroll.as_secs_f64() * 1000.0
    );
    Ok(())
}

pub(super) fn run(bench: &Bench) -> io::Result<()> {
    let fixture = Fixture::new(bench, "bridge_link")?;
    fixture.write("src.rs", &gen_source(if bench.smoke { 120 } else { 400 }))?;
    measure_frame_sizes(bench, &fixture.dir)?;
    let links = if bench.smoke { &LINKS[..1] } else { &LINKS[..] };
    for (idx, &link) in links.iter().enumerate() {
        measure_link(bench, &fixture.dir, idx, link)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1098 acceptance: a message of `n` bytes at rate `r` after delay `d` is delivered no
    /// earlier than `d + n / r`, and a second packet queues behind the first's serialization.
    #[test]
    fn relay_respects_delay_and_bandwidth_rate() {
        let t0 = Instant::now();
        let delay = Duration::from_millis(50);
        let rate_bps = 1_000_000; // 1 Mbit/s = 125_000 bytes/s -> 12_500 bytes = 100 ms
        let mut bucket = t0;
        let first = release_time(t0, 12_500, delay, Some(rate_bps), &mut bucket);
        assert_eq!(first.duration_since(t0), Duration::from_millis(150));
        // A second 12_500-byte packet arriving immediately queues behind the first.
        let second = release_time(t0, 12_500, delay, Some(rate_bps), &mut bucket);
        assert_eq!(second.duration_since(t0), Duration::from_millis(250));
        // Unlimited link applies only the propagation delay.
        let unlimited = release_time(t0, 12_500, delay, None, &mut bucket);
        assert_eq!(unlimited.duration_since(t0), Duration::from_millis(50));
    }
}
