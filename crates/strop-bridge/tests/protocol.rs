use serde::{de::DeserializeOwned, Serialize};
use std::{fmt::Debug, io::ErrorKind};
use strop_bridge::{
    codec::*,
    frames::{Frames, Grid},
    *,
};
fn roundtrip<M: Serialize + DeserializeOwned + Debug + PartialEq>(message: M) {
    let packet = encode(&message).unwrap();
    assert_eq!(
        u32::from_le_bytes(packet[..4].try_into().unwrap()) as usize,
        packet.len() - 4
    );
    assert_eq!(receive::<M>(&mut packet.as_slice()).unwrap(), Some(message));
}
fn grid(lines: &[&str]) -> Grid {
    Grid {
        size: (1, lines.len() as u16),
        rows: lines
            .iter()
            .map(|line| vec![Run(1, (*line).into(), 0, 1, 2, 3, false)])
            .collect(),
        cursor: Some((0, 0)),
        cursor_style: CursorStyle {
            shape: CursorShape::Bar,
            blinking: true,
        },
        focus: Focus {
            pane: 0,
            document: 1 << 32,
            revision: 7,
        },
        text_input: true,
    }
}
#[test]
fn every_v1_message_is_framed_and_roundtrips() {
    for msg in [
        Client::Hello { protocol: PROTOCOL },
        Client::Bye {
            reason: "mismatch".into(),
        },
        Client::Input(input::Input::Text("é".into())),
        Client::Resize { cols: 10, rows: 40 },
        Client::Focus(true),
        Client::FrameAck { seq: 9 },
        Client::ClipboardReply {
            id: 1,
            result: Ok("abc".into()),
        },
        Client::ClipboardReply {
            id: 7,
            result: Err(ClipboardError::Failed("busy".into())),
        },
        Client::Close,
    ] {
        roundtrip(msg);
    }
    let mut flow = Frames::default();
    flow.offer(grid(&["字"]), false);
    for msg in [
        Server::Hello {
            protocol: PROTOCOL,
            strop_version: "x".into(),
        },
        Server::Frame(flow.next_frame().unwrap().unwrap()),
        Server::SetClipboard {
            text: "a\nb".into(),
        },
        Server::ClipboardRead { id: 9 },
        Server::Bye {
            reason: "quit".into(),
        },
    ] {
        roundtrip(msg);
    }
}
#[test]
fn clean_eof_truncation_and_oversize_are_distinct() {
    let packet = encode(&Client::Close).unwrap();
    assert_eq!(receive::<Client>(&mut &[][..]).unwrap(), None);
    for end in 1..packet.len() {
        assert_eq!(
            receive::<Client>(&mut &packet[..end]).unwrap_err().kind(),
            ErrorKind::UnexpectedEof
        );
    }
    // Only the length is present: rejection must precede any payload read.
    assert_eq!(
        receive::<Client>(&mut &u32::MAX.to_le_bytes()[..])
            .unwrap_err()
            .kind(),
        ErrorKind::FileTooLarge
    );
    let escaped = Server::SetClipboard {
        text: "\0".repeat(MAX_PAYLOAD / 4),
    };
    assert_eq!(
        encode(&escaped).unwrap_err().kind(),
        ErrorKind::FileTooLarge
    );
    assert!(mismatch(PROTOCOL).is_none());
    let why = mismatch(99).unwrap();
    assert!(why.contains("99") && why.contains(&PROTOCOL.to_string()));
}
#[test]
fn diff_is_based_on_the_acknowledged_grid_not_a_skipped_paint() {
    let mut flow = Frames::default();
    flow.offer(grid(&["a", "b"]), false);
    let first = flow.next_frame().unwrap().unwrap();
    assert_eq!(first.rows.len(), 2);
    flow.offer(grid(&["x", "c"]), false);
    assert!(flow.next_frame().unwrap().is_none());
    flow.offer(grid(&["x", "b"]), false);
    flow.acknowledge(first.seq).unwrap();
    let latest = flow.next_frame().unwrap().unwrap();
    assert_eq!(latest.rows, vec![(0, grid(&["x"]).rows.remove(0))]);
    flow.offer(grid(&["x"]), true);
    flow.offer(grid(&["x", "b"]), true);
    assert!(flow.next_frame().unwrap().is_none());
    flow.acknowledge(latest.seq).unwrap();
    let resized = flow.next_frame().unwrap().unwrap();
    assert_eq!(resized.rows.len(), 2);
    assert!(flow.acknowledge(resized.seq + 1).is_err());
}
/// A JSON string whose encoded payload (quotes included) is exactly `payload` bytes.
fn text_of_payload(payload: usize) -> String {
    "a".repeat(payload - 2)
}
#[test]
fn a_payload_of_exactly_the_limit_is_accepted_and_one_more_byte_is_refused() {
    let packet = encode(&text_of_payload(MAX_PAYLOAD)).unwrap();
    assert_eq!(packet.len(), MAX_PAYLOAD + 4);
    let back = receive::<String>(&mut packet.as_slice()).unwrap().unwrap();
    assert_eq!(back.len(), MAX_PAYLOAD - 2);
    assert_eq!(
        encode(&text_of_payload(MAX_PAYLOAD + 1))
            .unwrap_err()
            .kind(),
        ErrorKind::FileTooLarge
    );
    // The receiver applies the same limit to the header alone, before reading any payload.
    let header = |len: usize| (len as u32).to_le_bytes();
    assert_eq!(
        receive::<String>(&mut &header(MAX_PAYLOAD + 1)[..])
            .unwrap_err()
            .kind(),
        ErrorKind::FileTooLarge
    );
    // At the limit the header is accepted, so a missing payload is a truncation instead.
    assert_eq!(
        receive::<String>(&mut &header(MAX_PAYLOAD)[..])
            .unwrap_err()
            .kind(),
        ErrorKind::UnexpectedEof
    );
}
/// Fails with `kind` on the first `failures` reads, then serves `data`.
struct Flaky<'a> {
    kind: ErrorKind,
    failures: usize,
    data: &'a [u8],
}
impl std::io::Read for Flaky<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.failures > 0 {
            self.failures -= 1;
            return Err(self.kind.into());
        }
        self.data.read(buf)
    }
}
#[test]
fn an_interrupted_read_is_retried_and_any_other_error_is_surfaced() {
    let packet = encode(&Client::Close).unwrap();
    let mut reader = Flaky {
        kind: ErrorKind::Interrupted,
        failures: 3,
        data: &packet,
    };
    assert_eq!(receive::<Client>(&mut reader).unwrap(), Some(Client::Close));
    let mut reader = Flaky {
        kind: ErrorKind::BrokenPipe,
        failures: 1,
        data: &packet,
    };
    assert_eq!(
        receive::<Client>(&mut reader).unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
}
#[derive(Default)]
struct Sink {
    bytes: Vec<u8>,
    flushed_after: Option<usize>,
}
impl std::io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.flushed_after = Some(self.bytes.len());
        Ok(())
    }
}
#[test]
fn send_writes_the_exact_packet_then_flushes() {
    let mut sink = Sink::default();
    send(&mut sink, &Client::Focus(true)).unwrap();
    let packet = encode(&Client::Focus(true)).unwrap();
    assert_eq!(sink.bytes, packet);
    assert_eq!(sink.flushed_after, Some(packet.len()));
    // An oversize message writes nothing at all.
    let mut sink = Sink::default();
    let err = send(&mut sink, &text_of_payload(MAX_PAYLOAD + 1)).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::FileTooLarge);
    assert!(sink.bytes.is_empty() && sink.flushed_after.is_none());
}

/// A writer the test can read back while the log owns a handle to it.
#[derive(Clone, Default)]
struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
impl std::io::Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_wire_log_holds_kinds_sequence_numbers_and_ids_and_no_content() {
    use strop_bridge::wirelog::WireLog;
    let sink = Shared::default();
    let log = WireLog::to_writer(sink.clone());
    let secret = "SECRET-TEXT-0451";
    let mut row = grid(&[secret]);
    row.rows[0][0].1 = secret.into();
    let mut frames = Frames::default();
    frames.offer(row, false);
    let frame = frames.next_frame().unwrap().unwrap();
    encode_logged(&Server::Frame(frame), &log).unwrap();
    encode_logged(
        &Server::SetClipboard {
            text: secret.into(),
        },
        &log,
    )
    .unwrap();
    encode_logged(&Server::ClipboardRead { id: 7 }, &log).unwrap();
    encode_logged(
        &Server::Bye {
            reason: secret.into(),
        },
        &log,
    )
    .unwrap();
    let mut wire = Vec::new();
    for message in [
        Client::Hello { protocol: PROTOCOL },
        Client::Input(input::Input::Text(secret.into())),
        Client::Input(input::Input::Paste(secret.into())),
        Client::Resize { cols: 80, rows: 24 },
        Client::FrameAck { seq: 1 },
        Client::ClipboardReply {
            id: 7,
            result: Ok(secret.into()),
        },
        Client::Close,
    ] {
        wire.extend(encode(&message).unwrap());
    }
    let mut input = wire.as_slice();
    while receive_logged::<Client>(&mut input, &log)
        .unwrap()
        .is_some()
    {}
    let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    assert!(!text.contains(secret), "{text}");
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let allowed = [
        "n",
        "dir",
        "kind",
        "seq",
        "size",
        "rows",
        "facts",
        "id",
        "ok",
        "bytes",
        "protocol",
        "lowest",
        "capabilities",
        "bye",
    ];
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(line["n"], i as u64 + 1);
        for key in line.as_object().unwrap().keys() {
            assert!(allowed.contains(&key.as_str()), "{key} is not a log field");
        }
    }
    let kinds: Vec<_> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "Frame",
            "SetClipboard",
            "ClipboardRead",
            "Bye",
            "Hello",
            "Input",
            "Input",
            "Resize",
            "FrameAck",
            "ClipboardReply",
            "Close",
            "Eof"
        ]
    );
    assert_eq!(lines[0]["seq"], 1);
    assert_eq!(lines[2]["id"], 7);
    assert_eq!(lines[6]["bytes"], secret.len());
    assert_eq!(
        lines[11].get("dir"),
        None,
        "the end of input has no direction"
    );
}

fn frame_of(cols: u16, rows: u16, cell: impl Fn() -> Run) -> Frame {
    Frame {
        seq: u64::MAX,
        size: (cols, rows),
        rows: (0..rows)
            .map(|y| (y, (0..cols).map(|_| cell()).collect()))
            .collect(),
        cursor: Some((u16::MAX, u16::MAX)),
        cursor_style: CursorStyle {
            shape: CursorShape::Underline,
            blinking: true,
        },
        focus: Focus {
            pane: u32::MAX,
            document: u64::MAX,
            revision: u64::MAX,
        },
        text_input: true,
    }
}

/// #436: the arithmetic of `Frame::cap_symbols`, checked at its worst. Every cell is its own
/// run (nothing merges), carries the widest colours and attributes, and has a four-byte base
/// character; the grid has the most cells the window accepts, in the shapes that cost the
/// most (one row per cell, one row, and a square).
#[test]
fn a_frame_of_base_characters_fits_in_one_message() {
    for (cols, rows) in [(1, 65535), (65535, 2), (362, 362)] {
        let mut frame = frame_of(cols, rows, || {
            Run(
                1,
                "\u{1F600}\u{301}\u{302}".into(),
                16843267,
                16843267,
                16843267,
                u16::MAX,
                true,
            )
        });
        frame.cap_symbols(LAST_CAP);
        let bytes = encode(&Server::Frame(frame)).unwrap().len() - 4;
        assert!(bytes < MAX_PAYLOAD, "{cols}x{rows}: {bytes} bytes");
    }
}

/// #436: a grid of combining-mark-heavy text does not fit as it is, fits with the first marks
/// kept, and the base character survives every cap.
#[test]
fn a_cluster_with_many_marks_is_capped_not_refused() {
    let zalgo = format!("z{}", "\u{301}".repeat(31));
    let mut frame = frame_of(512, 256, || Run(1, zalgo.clone(), 1, 2, 3, 0, false));
    assert_eq!(
        encode(&Server::Frame(frame.clone())).unwrap_err().kind(),
        ErrorKind::FileTooLarge
    );
    frame.cap_symbols(FIRST_CAP);
    assert!(encode(&Server::Frame(frame.clone())).is_ok());
    let symbol = &frame.rows[0].1[0].1;
    assert_eq!(symbol.chars().count(), FIRST_CAP);
    assert!(symbol.starts_with('z'));
    frame.cap_symbols(LAST_CAP);
    assert_eq!(frame.rows[0].1[0].1, "z");
    assert_eq!(frame.rows[0].1[0].2, 1, "colours are untouched");
}

#[test]
fn a_logged_send_writes_the_message_flushes_and_logs_it() {
    use strop_bridge::wirelog::WireLog;
    let log_sink = Shared::default();
    let log = WireLog::to_writer(log_sink.clone());
    let mut sink = Sink::default();
    send_logged(&mut sink, &Client::Close, &log).unwrap();
    assert_eq!(sink.bytes, encode(&Client::Close).unwrap());
    assert!(sink.flushed_after.is_some());
    let text = String::from_utf8(log_sink.0.lock().unwrap().clone()).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("\"send\""), "{text}");
}
