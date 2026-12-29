use std::{fmt::Debug, io::ErrorKind};
use strop_bridge::{
    codec::*,
    frames::{Frames, Grid},
    *,
};

fn take_frame(flow: &mut Frames, wire_bytes: usize) -> Option<Frame> {
    flow.send_next(|frame| Ok((wire_bytes, frame))).unwrap()
}

fn roundtrip<M: WireMessage + Debug + PartialEq>(message: M) {
    let packet = encode(&message).unwrap();
    assert_eq!(
        u32::from_le_bytes(packet[..4].try_into().unwrap()) as usize,
        packet.len() - 4
    );
    assert_eq!(receive::<M>(&mut packet.as_slice()).unwrap(), Some(message));
}

fn default_style() -> StyleEntry {
    StyleEntry {
        fg: 0,
        bg: 1,
        underline: 2,
        modifiers: 3,
    }
}

fn grid(lines: &[&str]) -> Grid {
    Grid {
        size: (1, lines.len() as u16),
        rows: lines
            .iter()
            .map(|line| {
                vec![CellSpan {
                    style: default_style(),
                    cell_width: 1,
                    text: (*line).into(),
                }]
            })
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
        facts: Facts::default(),
    }
}

#[test]
fn every_v3_message_is_framed_and_roundtrips() {
    for msg in [
        Client::Hello(
            Hello::local(&[Capability::Title, Capability::Osc52Clipboard])
                .with_color_depth(ColorDepth::Ansi256),
        ),
        Client::Bye(Bye::new(ByeKind::Mismatch, "mismatch")),
        Client::Input(input::Input::Key(input::KeyEvent {
            code: input::KeyCode::Char('字'),
            modifiers: input::Modifiers {
                shift: true,
                control: true,
                alt: false,
                super_key: true,
                hyper: false,
                meta: true,
            },
            kind: input::KeyKind::Repeat,
            state: input::KeyState {
                keypad: true,
                caps_lock: false,
                num_lock: true,
            },
        })),
        Client::Input(input::Input::Key(input::KeyEvent {
            code: input::KeyCode::Function(12),
            modifiers: Default::default(),
            kind: input::KeyKind::Press,
            state: Default::default(),
        })),
        Client::Input(input::Input::Key(input::KeyEvent {
            code: input::KeyCode::Media(input::MediaKey::PlayPause),
            modifiers: Default::default(),
            kind: input::KeyKind::Release,
            state: Default::default(),
        })),
        Client::Input(input::Input::Key(input::KeyEvent {
            code: input::KeyCode::Modifier(input::ModifierKey::IsoLevel5Shift),
            modifiers: Default::default(),
            kind: input::KeyKind::Press,
            state: Default::default(),
        })),
        Client::Input(input::Input::Text("é".into())),
        Client::Input(input::Input::Paste("line1\nline2".into())),
        Client::Input(input::Input::Mouse(input::MouseEvent {
            kind: input::MouseKind::Drag(input::MouseButton::Middle),
            column: 42,
            row: 19,
            modifiers: input::Modifiers {
                alt: true,
                ..Default::default()
            },
            clicks: 2,
        })),
        Client::Input(input::Input::Mouse(input::MouseEvent {
            kind: input::MouseKind::Wheel(input::Wheel::Left),
            column: 1,
            row: 2,
            modifiers: Default::default(),
            clicks: 1,
        })),
        Client::Resize { cols: 10, rows: 40 },
        Client::Focus(true),
        Client::Focus(false),
        Client::FrameAck { seq: 9 },
        Client::ClipboardReply {
            id: 1,
            result: Ok("abc".into()),
        },
        Client::ClipboardReply {
            id: 2,
            result: Err(ClipboardError::Unavailable),
        },
        Client::ClipboardReply {
            id: 3,
            result: Err(ClipboardError::TooLarge),
        },
        Client::ClipboardReply {
            id: 7,
            result: Err(ClipboardError::Failed("busy".into())),
        },
        Client::Close,
        Client::Detach,
        Client::Open {
            path: "/mnt/c/Users/a b/日本.rs".into(),
        },
    ] {
        roundtrip(msg);
    }
    let mut flow = Frames::default();
    let mut g = grid(&["字"]);
    g.facts = facts("note.rs", true);
    flow.offer(g, false);
    for msg in [
        Server::Hello(Hello::local(&[]).with_color_depth(ColorDepth::Ansi16)),
        Server::Frame(take_frame(&mut flow, 128).unwrap()),
        Server::SetClipboard {
            text: "a\nb".into(),
        },
        Server::ClipboardRead { id: 9 },
        Server::Bye(Bye::new(ByeKind::Quit, "quit")),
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
    // Zero-length packet is invalid data.
    assert_eq!(
        receive::<Client>(&mut &0u32.to_le_bytes()[..])
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    let oversized = Server::SetClipboard {
        text: "a".repeat(MAX_PAYLOAD),
    };
    assert_eq!(
        encode(&oversized).unwrap_err().kind(),
        ErrorKind::FileTooLarge
    );
}

#[test]
fn corrupt_tags_utf8_and_trailing_bytes_are_refused() {
    let raw = |payload: &[u8]| {
        let mut out = (payload.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(payload);
        out
    };
    // Unknown message tags
    assert_eq!(
        receive::<Client>(&mut raw(&[0xff]).as_slice())
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    assert_eq!(
        receive::<Server>(&mut raw(&[0xfe]).as_slice())
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    // Trailing garbage after a valid Close (0x15)
    assert_eq!(
        receive::<Client>(&mut raw(&[0x15, 0x00]).as_slice())
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    // Invalid boolean byte in Focus (0x12)
    assert_eq!(
        receive::<Client>(&mut raw(&[0x12, 0x02]).as_slice())
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    // Invalid UTF-8 in Open (0x16, len=2, 0xff 0xfe)
    assert_eq!(
        receive::<Client>(&mut raw(&[0x16, 2, 0, 0xff, 0xfe]).as_slice())
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
    // Truncated payload inside an intact length prefix
    assert_eq!(
        receive::<Client>(&mut raw(&[0x11, 80, 0]).as_slice())
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
}

#[test]
fn diff_is_based_on_the_last_sent_grid_not_a_skipped_paint() {
    use strop_bridge::frames::{BYTE_BUDGET, FRAME_CAP};
    let mut flow = Frames::default();
    // Large first frame fills BYTE_BUDGET: a second frame must wait until acknowledged.
    flow.offer(grid(&["a", "b"]), false);
    let first = take_frame(&mut flow, BYTE_BUDGET).unwrap();
    assert!(first.full);
    assert_eq!(first.rows.len(), 2);
    assert_eq!(flow.in_flight_count(), 1);
    assert_eq!(flow.in_flight_bytes(), BYTE_BUDGET);

    // While blocked by the byte budget, a newer paint replaces the waiting one.
    flow.offer(grid(&["x", "c"]), false);
    assert!(take_frame(&mut flow, 64).is_none());
    flow.offer(grid(&["x", "b"]), false);
    flow.acknowledge(first.seq).unwrap();
    assert_eq!(flow.in_flight_count(), 0);
    assert_eq!(flow.in_flight_bytes(), 0);

    // Diffed against `first` ("a", "b"), never the superseded paint ("x", "c").
    let latest = take_frame(&mut flow, 100).unwrap();
    assert!(!latest.full);
    assert_eq!(latest.rows.len(), 1);
    assert_eq!(latest.rows[0].0, 0);
    assert_eq!(latest.rows[0].1[0].text, "x");

    // Small frames pipeline up to FRAME_CAP while under BYTE_BUDGET, diffed against last_sent.
    for n in 2..=FRAME_CAP {
        let label = format!("{n}");
        flow.offer(grid(&[&label, "b"]), false);
        let f = take_frame(&mut flow, 100).expect("window has room");
        assert_eq!(f.seq, (n + 1) as u64);
        assert_eq!(f.rows.len(), 1);
    }
    assert_eq!(flow.in_flight_count(), FRAME_CAP);
    flow.offer(grid(&["z", "b"]), false);
    assert!(
        take_frame(&mut flow, 100).is_none(),
        "blocked at FRAME_CAP until acknowledged"
    );

    // Cumulative ack releases every frame up to seq, unblocking the waiting paint.
    flow.acknowledge(flow.in_flight_count() as u64 + 1).unwrap();
    assert_eq!(flow.in_flight_count(), 0);
    let resumed = take_frame(&mut flow, 100).unwrap();
    assert_eq!(resumed.rows[0].1[0].text, "z");

    // A single oversized frame (> BYTE_BUDGET) is still sent when nothing is in flight.
    flow.acknowledge(resumed.seq).unwrap();
    flow.offer(grid(&["big", "b"]), true);
    let oversized = take_frame(&mut flow, BYTE_BUDGET * 2).unwrap();
    assert!(oversized.full);
    assert!(flow.acknowledge(oversized.seq + 1).is_err());
}

/// #442: a paint that shows the client nothing new produces no frame; any visible change does.
#[test]
fn a_paint_equal_to_the_acknowledged_grid_sends_no_frame() {
    let mut flow = Frames::default();
    flow.offer(grid(&["a", "b"]), false);
    let first = take_frame(&mut flow, 64).unwrap();
    flow.acknowledge(first.seq).unwrap();
    flow.offer(grid(&["a", "b"]), false);
    assert!(take_frame(&mut flow, 64).is_none());
    let changes: [fn(&mut Grid); 5] = [
        |g| g.cursor = Some((0, 1)),
        |g| g.cursor_style.blinking = false,
        |g| g.focus.revision += 1,
        |g| g.text_input = false,
        |g| g.facts.mouse_capture = Some(true),
    ];
    let mut seq = first.seq;
    let mut shown = grid(&["a", "b"]);
    for change in changes {
        change(&mut shown);
        flow.offer(shown.clone(), false);
        let frame = take_frame(&mut flow, 64).expect("a visible change is sent");
        assert_eq!(frame.seq, seq + 1);
        seq = frame.seq;
        flow.acknowledge(seq).unwrap();
    }
    flow.offer(grid(&["a", "b"]), true);
    let forced = take_frame(&mut flow, 64).unwrap();
    assert!(forced.full);
    assert_eq!(forced.rows.len(), 2);
}

#[test]
fn a_payload_of_exactly_the_limit_is_accepted_and_one_more_byte_is_refused() {
    // Server::SetClipboard overhead: 1-byte tag + 4-byte str32 length = 5 bytes.
    let exact = Server::SetClipboard {
        text: "a".repeat(MAX_PAYLOAD - 5),
    };
    let packet = encode(&exact).unwrap();
    assert_eq!(packet.len(), MAX_PAYLOAD + 4);
    let Some(Server::SetClipboard { text }) = receive::<Server>(&mut packet.as_slice()).unwrap()
    else {
        panic!("expected SetClipboard")
    };
    assert_eq!(text.len(), MAX_PAYLOAD - 5);

    let one_over = Server::SetClipboard {
        text: "a".repeat(MAX_PAYLOAD - 4),
    };
    assert_eq!(
        encode(&one_over).unwrap_err().kind(),
        ErrorKind::FileTooLarge
    );

    // The receiver applies the same limit to the header alone, before reading any payload.
    let header = |len: usize| (len as u32).to_le_bytes();
    assert_eq!(
        receive::<Server>(&mut &header(MAX_PAYLOAD + 1)[..])
            .unwrap_err()
            .kind(),
        ErrorKind::FileTooLarge
    );
    // At the limit the header is accepted, so a missing payload is a truncation instead.
    assert_eq!(
        receive::<Server>(&mut &header(MAX_PAYLOAD)[..])
            .unwrap_err()
            .kind(),
        ErrorKind::UnexpectedEof
    );
}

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
struct WriteSink {
    bytes: Vec<u8>,
    flushed_after: Option<usize>,
}
impl std::io::Write for WriteSink {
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
    let mut sink = WriteSink::default();
    send(&mut sink, &Client::Focus(true)).unwrap();
    let packet = encode(&Client::Focus(true)).unwrap();
    assert_eq!(sink.bytes, packet);
    assert_eq!(sink.flushed_after, Some(packet.len()));
    let mut sink = WriteSink::default();
    let err = send(
        &mut sink,
        &Server::SetClipboard {
            text: "x".repeat(MAX_PAYLOAD),
        },
    )
    .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::FileTooLarge);
    assert!(sink.bytes.is_empty() && sink.flushed_after.is_none());
}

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
    let row = grid(&[secret]);
    let mut frames = Frames::default();
    frames.offer(row, false);
    let frame = take_frame(&mut frames, 64).unwrap();
    let frame_packet = encode_logged(&Server::Frame(frame), &log).unwrap();
    encode_logged(
        &Server::SetClipboard {
            text: secret.into(),
        },
        &log,
    )
    .unwrap();
    encode_logged(&Server::ClipboardRead { id: 7 }, &log).unwrap();
    encode_logged(&Server::Bye(Bye::new(ByeKind::Failed, secret)), &log).unwrap();
    let mut wire = Vec::new();
    for message in [
        Client::Hello(Hello::local(&[Capability::Title])),
        Client::Input(input::Input::Text(secret.into())),
        Client::Input(input::Input::Paste(secret.into())),
        Client::Resize { cols: 80, rows: 24 },
        Client::FrameAck { seq: 1 },
        Client::ClipboardReply {
            id: 7,
            result: Ok(secret.into()),
        },
        Client::Close,
        Client::Detach,
        Client::Open {
            path: secret.into(),
        },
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
            "Detach",
            "Open",
            "Eof"
        ]
    );
    assert_eq!(lines[0]["seq"], 1);
    assert_eq!(lines[0]["bytes"], frame_packet.len());
    assert_eq!(lines[2]["id"], 7);
    assert_eq!(lines[4]["capabilities"], serde_json::json!(["title"]));
    assert_eq!(lines[6]["bytes"], secret.len());
    assert_eq!(
        lines[13].get("dir"),
        None,
        "the end of input has no direction"
    );
}

fn frame_of(cols: u16, rows: u16, span: impl Fn() -> StyledSpan) -> Frame {
    Frame {
        seq: u64::MAX,
        size: (cols, rows),
        full: true,
        styles: vec![StyleEntry {
            fg: 16843267,
            bg: 16843267,
            underline: 16843267,
            modifiers: u16::MAX,
        }],
        rows: (0..rows)
            .map(|y| (y, (0..cols).map(|_| span()).collect()))
            .collect(),
        cursor: Some((cols - 1, rows - 1)),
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
        facts: None,
    }
}

/// #436: worst-case arithmetic for `Frame::cap_symbols` under Protocol 3 binary encoding.
#[test]
fn a_frame_of_base_characters_fits_in_one_message() {
    for (cols, rows) in [(1, 65535), (65535, 2), (362, 362)] {
        let mut frame = frame_of(cols, rows, || StyledSpan {
            style_idx: 0,
            cell_width: 1,
            text: "\u{1F600}\u{301}\u{302}".into(),
        });
        frame.cap_symbols(LAST_CAP);
        let bytes = encode(&Server::Frame(frame)).unwrap().len() - 4;
        assert!(bytes < MAX_PAYLOAD, "{cols}x{rows}: {bytes} bytes");
    }
}

/// #436: combining-mark-heavy text exceeds 8 MiB raw, fits after `FIRST_CAP`, and preserves
/// the base character under `LAST_CAP` while leaving ordinary merged spans untouched.
#[test]
fn a_cluster_with_many_marks_is_capped_not_refused() {
    let zalgo = format!("z{}", "\u{301}".repeat(32));
    let mut frame = frame_of(512, 256, || StyledSpan {
        style_idx: 0,
        cell_width: 1,
        text: zalgo.clone(),
    });
    assert_eq!(
        encode(&Server::Frame(frame.clone())).unwrap_err().kind(),
        ErrorKind::FileTooLarge
    );
    frame.cap_symbols(FIRST_CAP);
    assert!(encode(&Server::Frame(frame.clone())).is_ok());
    let symbol = &frame.rows[0].1[0].text;
    assert_eq!(symbol.chars().count(), FIRST_CAP);
    assert!(symbol.starts_with('z'));
    frame.cap_symbols(LAST_CAP);
    assert_eq!(frame.rows[0].1[0].text, "z");
    assert_eq!(frame.styles[0].fg, 16843267, "colours are untouched");

    // Ordinary merged text span is untouched by LAST_CAP.
    let mut merged = Frame {
        seq: 1,
        size: (11, 1),
        full: true,
        styles: vec![default_style()],
        rows: vec![(
            0,
            vec![StyledSpan {
                style_idx: 0,
                cell_width: 11,
                text: "hello world".into(),
            }],
        )],
        cursor: None,
        cursor_style: CursorStyle::default(),
        focus: Focus::default(),
        text_input: false,
        facts: None,
    };
    merged.cap_symbols(LAST_CAP);
    assert_eq!(merged.rows[0].1[0].text, "hello world");
}

#[test]
fn a_logged_send_writes_the_message_flushes_and_logs_it() {
    use strop_bridge::wirelog::WireLog;
    let log_sink = Shared::default();
    let log = WireLog::to_writer(log_sink.clone());
    let mut sink = WriteSink::default();
    send_logged(&mut sink, &Client::Close, &log).unwrap();
    assert_eq!(sink.bytes, encode(&Client::Close).unwrap());
    assert!(sink.flushed_after.is_some());
    let text = String::from_utf8(log_sink.0.lock().unwrap().clone()).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("\"send\""), "{text}");
}

fn hello(lowest: u32, protocol: u32, capabilities: &[Capability], depth: ColorDepth) -> Hello {
    Hello {
        protocol,
        lowest,
        cap_bits: Capability::bits_of(capabilities),
        color_depth: depth,
        strop_version: format!("v{protocol}"),
    }
}

/// BRIDGE-3: both sides compute the same result over every pair of ranges, caps, and color depths.
#[test]
fn negotiation_is_symmetric_and_picks_the_highest_common_protocol() {
    for (a_lo, a_hi) in [(1, 1), (1, 2), (2, 3), (3, 3), (3, 4)] {
        for (b_lo, b_hi) in [(1, 1), (1, 2), (2, 3), (3, 3), (3, 4)] {
            let a = hello(
                a_lo,
                a_hi,
                &[Capability::Title, Capability::Theme],
                ColorDepth::TrueColor,
            );
            let b = hello(
                b_lo,
                b_hi,
                &[Capability::Theme, Capability::MouseCapture],
                ColorDepth::Ansi256,
            );
            let (x, y) = (negotiate(&a, &b), negotiate(&b, &a));
            match (x, y) {
                (Ok(x), Ok(y)) => {
                    assert_eq!(x, y);
                    assert_eq!(x.protocol, a_hi.min(b_hi));
                    assert!(x.protocol >= a_lo.max(b_lo));
                    assert_eq!(x.capabilities, [Capability::Theme].into());
                    assert_eq!(x.color_depth, ColorDepth::Ansi256);
                }
                (Err(x), Err(y)) => {
                    assert_eq!((x.kind, y.kind), (ByeKind::Mismatch, ByeKind::Mismatch));
                    assert!(a_hi.min(b_hi) < a_lo.max(b_lo));
                    for detail in [&x.detail, &y.detail] {
                        assert!(detail.contains(&format!("{a_lo}-{a_hi}")), "{detail}");
                        assert!(detail.contains(&format!("{b_lo}-{b_hi}")), "{detail}");
                    }
                }
                other => {
                    panic!("the sides disagree for {a_lo}-{a_hi} and {b_lo}-{b_hi}: {other:?}")
                }
            }
        }
    }
}

#[test]
fn a_mismatch_names_the_older_side_and_how_to_update() {
    let old = hello(2, 2, &[], ColorDepth::TrueColor);
    let new = hello(3, 3, &[], ColorDepth::TrueColor);
    let seen_by_new = negotiate(&new, &old).unwrap_err().detail;
    assert!(
        seen_by_new.contains("the peer is the older one"),
        "{seen_by_new}"
    );
    assert!(seen_by_new.contains("v2") && seen_by_new.contains("v3"));
    assert!(seen_by_new.contains("strop update"));
    let seen_by_old = negotiate(&old, &new).unwrap_err().detail;
    assert!(
        seen_by_old.contains("this side is the older one"),
        "{seen_by_old}"
    );
}

#[test]
fn unknown_capability_bits_are_ignored_and_older_protocols_refused() {
    let older = hello(2, 2, &[], ColorDepth::TrueColor);
    assert_eq!(
        negotiate(&Hello::local(&[]), &older).unwrap_err().kind,
        ByeKind::Mismatch
    );
    let mut future = Hello::local(&[Capability::Title]);
    future.cap_bits |= 1 << 42;
    let packet = encode(&Server::Hello(future.clone())).unwrap();
    let Some(Server::Hello(decoded)) = receive::<Server>(&mut packet.as_slice()).unwrap() else {
        panic!("expected Hello")
    };
    assert_eq!(decoded, future);
    let agreed = negotiate(&Hello::local(&[Capability::Title]), &decoded).unwrap();
    assert_eq!(agreed.protocol, PROTOCOL);
    assert_eq!(agreed.capabilities, [Capability::Title].into());
}

/// BRIDGE-11: no code compares a `Bye` detail.
#[test]
fn the_editor_quit_detail_is_formatted_once_and_compared_nowhere() {
    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, hits);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.ends_with("strop-bridge/tests/protocol.rs")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                if text.contains("\"editor quit\"") {
                    hits.push(path.display().to_string());
                }
            }
        }
    }
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut hits = Vec::new();
    walk(&crates, &mut hits);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(
        hits[0].ends_with("strop-server/src/ui_stdio/mod.rs"),
        "{hits:?}"
    );
}

fn facts(name: &str, mouse: bool) -> Facts {
    Facts {
        title: Some(Title::new(name, false)),
        theme: Some(Theme {
            base: 0x101010,
            text: 0xeeeeee,
            accent: 0xffaa00,
            cursor: 0xeeeeee,
        }),
        mouse_capture: Some(mouse),
    }
}

#[test]
fn a_fact_whose_capability_was_not_agreed_is_never_kept() {
    let agreed = negotiate(
        &Hello::local(&[
            Capability::Title,
            Capability::Theme,
            Capability::MouseCapture,
        ]),
        &Hello::local(&[Capability::Title]),
    )
    .unwrap();
    let kept = facts("a", true).only(&agreed);
    assert!(kept.title.is_some() && kept.theme.is_none() && kept.mouse_capture.is_none());
    let none = negotiate(&Hello::local(&[]), &Hello::local(&[Capability::Title])).unwrap();
    assert!(facts("a", true).only(&none).is_empty());
}

#[test]
fn facts_with_a_single_field_are_not_empty() {
    let full = facts("a", true);
    assert!(Facts::default().is_empty());
    let title = Facts {
        title: full.title.clone(),
        ..Facts::default()
    };
    let theme = Facts {
        theme: full.theme,
        ..Facts::default()
    };
    let mouse = Facts {
        mouse_capture: Some(false),
        ..Facts::default()
    };
    assert!(!title.is_empty() && !theme.is_empty() && !mouse.is_empty());
}

#[test]
fn facts_are_sent_with_the_first_frame_and_again_only_when_they_change() {
    let with = |lines: &[&str], facts: Facts| Grid {
        facts,
        ..grid(lines)
    };
    let mut flow = Frames::default();
    flow.offer(with(&["a"], facts("one", true)), false);
    let first = take_frame(&mut flow, 64).unwrap();
    assert_eq!(first.facts, Some(facts("one", true)));
    flow.acknowledge(first.seq).unwrap();
    flow.offer(with(&["b"], facts("one", true)), false);
    let second = take_frame(&mut flow, 64).unwrap();
    assert_eq!(second.facts, None, "unchanged facts are not repeated");
    flow.acknowledge(second.seq).unwrap();
    flow.offer(with(&["b"], facts("one", false)), false);
    let third = take_frame(&mut flow, 64).unwrap();
    assert_eq!(
        third.facts,
        Some(facts("one", false)),
        "mouse capture changed"
    );
    flow.acknowledge(third.seq).unwrap();
    flow.offer(with(&["b"], facts("one", false)), true);
    let full = take_frame(&mut flow, 64).unwrap();
    assert_eq!(
        full.facts,
        Some(facts("one", false)),
        "a full frame carries them"
    );
    let mut bare = Frames::default();
    bare.offer(with(&["a"], Facts::default()), false);
    assert_eq!(take_frame(&mut bare, 64).unwrap().facts, None);
}

#[test]
fn title_is_bounded_and_clean() {
    let long = "é\u{7}".repeat(400);
    let title = Title::new(&long, true);
    assert!(title.is_valid());
    assert!(title.name.len() <= Title::MAX_NAME && !title.name.contains('\u{7}'));
}

#[test]
fn open_is_agreed_only_when_both_sides_name_it() {
    assert_eq!(Capability::Open.name(), "open");
    assert_eq!(Capability::from_name("open"), Some(Capability::Open));
    let both = negotiate(
        &Hello::local(&[Capability::Open]),
        &Hello::local(&[Capability::Open, Capability::Title]),
    )
    .unwrap();
    assert_eq!(both.capabilities, [Capability::Open].into());
    for (server, client) in [
        (&[Capability::Open][..], &[][..]),
        (&[][..], &[Capability::Open][..]),
    ] {
        let agreed = negotiate(&Hello::local(server), &Hello::local(client)).unwrap();
        assert!(!agreed.capabilities.contains(&Capability::Open));
    }
}
