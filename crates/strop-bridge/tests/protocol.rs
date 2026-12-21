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
        facts: Facts::default(),
    }
}
#[test]
fn every_v1_message_is_framed_and_roundtrips() {
    for msg in [
        Client::Hello(Hello::local(&[Capability::Title])),
        Client::Bye(Bye::new(ByeKind::Mismatch, "mismatch")),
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
        Client::Detach,
        Client::Open {
            path: "/mnt/c/Users/a b/日本.rs".into(),
        },
    ] {
        roundtrip(msg);
    }
    let mut flow = Frames::default();
    flow.offer(grid(&["字"]), false);
    for msg in [
        Server::Hello(Hello::local(&[])),
        Server::Frame(flow.next_frame().unwrap().unwrap()),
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
    let escaped = Server::SetClipboard {
        text: "\0".repeat(MAX_PAYLOAD / 4),
    };
    assert_eq!(
        encode(&escaped).unwrap_err().kind(),
        ErrorKind::FileTooLarge
    );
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
fn copy(g: &Grid) -> Grid {
    Grid {
        size: g.size,
        rows: g.rows.clone(),
        cursor: g.cursor,
        cursor_style: g.cursor_style,
        focus: g.focus,
        text_input: g.text_input,
        facts: g.facts.clone(),
    }
}
/// #442: a paint that shows the client nothing new produces no frame; any visible change does.
#[test]
fn a_paint_equal_to_the_acknowledged_grid_sends_no_frame() {
    let mut flow = Frames::default();
    flow.offer(grid(&["a", "b"]), false);
    let first = flow.next_frame().unwrap().unwrap();
    flow.acknowledge(first.seq).unwrap();
    flow.offer(grid(&["a", "b"]), false);
    assert!(flow.next_frame().unwrap().is_none());
    // The skipped paint consumed no sequence number.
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
        flow.offer(copy(&shown), false);
        let frame = flow
            .next_frame()
            .unwrap()
            .expect("a visible change is sent");
        assert_eq!(frame.seq, seq + 1);
        seq = frame.seq;
        flow.acknowledge(seq).unwrap();
    }
    // A forced full frame is sent even when nothing differs.
    flow.offer(grid(&["a", "b"]), true);
    assert_eq!(flow.next_frame().unwrap().unwrap().rows.len(), 2);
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
    encode_logged(&Server::Bye(Bye::new(ByeKind::Failed, secret)), &log).unwrap();
    let mut wire = Vec::new();
    for message in [
        Client::Hello(Hello::local(&[])),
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
    assert_eq!(lines[2]["id"], 7);
    assert_eq!(lines[6]["bytes"], secret.len());
    assert_eq!(
        lines[13].get("dir"),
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
        facts: None,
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

fn hello(lowest: u32, protocol: u32, capabilities: &[&str]) -> Hello {
    Hello {
        protocol,
        lowest,
        capabilities: capabilities.iter().map(|name| (*name).into()).collect(),
        strop_version: format!("v{protocol}"),
    }
}

/// BRIDGE-3: both sides compute the same result over every pair of ranges.
#[test]
fn negotiation_is_symmetric_and_picks_the_highest_common_protocol() {
    for (a_lo, a_hi) in [(1, 1), (1, 2), (2, 2), (2, 3), (3, 3)] {
        for (b_lo, b_hi) in [(1, 1), (1, 2), (2, 2), (2, 3), (3, 3)] {
            let a = hello(a_lo, a_hi, &["title", "theme"]);
            let b = hello(b_lo, b_hi, &["theme", "mouse_capture"]);
            let (x, y) = (negotiate(&a, &b), negotiate(&b, &a));
            match (x, y) {
                (Ok(x), Ok(y)) => {
                    assert_eq!(x, y);
                    assert_eq!(x.protocol, a_hi.min(b_hi));
                    assert!(x.protocol >= a_lo.max(b_lo));
                    assert_eq!(x.capabilities, [Capability::Theme].into());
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
    let old = hello(1, 1, &[]);
    let new = hello(2, 2, &[]);
    let seen_by_new = negotiate(&new, &old).unwrap_err().detail;
    assert!(
        seen_by_new.contains("the peer is the older one"),
        "{seen_by_new}"
    );
    assert!(seen_by_new.contains("v1") && seen_by_new.contains("v2"));
    assert!(seen_by_new.contains("strop update"));
    let seen_by_old = negotiate(&old, &new).unwrap_err().detail;
    assert!(
        seen_by_old.contains("this side is the older one"),
        "{seen_by_old}"
    );
}

/// Wire compatibility: a protocol 1 `Hello` decodes (and is refused by the ordinary rule); an
/// unknown capability name decodes and is ignored.
#[test]
fn a_protocol_1_hello_decodes_and_an_unknown_capability_is_ignored() {
    let v1: Client = serde_json::from_str(r#"{"Hello":{"protocol":1}}"#).unwrap();
    let Client::Hello(v1) = v1 else { panic!() };
    assert_eq!((v1.protocol, v1.lowest, v1.capabilities.len()), (1, 1, 0));
    assert_eq!(
        negotiate(&Hello::local(&[]), &v1).unwrap_err().kind,
        ByeKind::Mismatch
    );
    let future: Server = serde_json::from_str(
        r#"{"Hello":{"protocol":2,"lowest":2,"capabilities":["title","teleport"],"strop_version":"9","later":1}}"#,
    )
    .unwrap();
    let Server::Hello(future) = future else {
        panic!()
    };
    let agreed = negotiate(&Hello::local(&[Capability::Title]), &future).unwrap();
    assert_eq!(agreed.protocol, 2);
    assert_eq!(agreed.capabilities, [Capability::Title].into());
}

/// What a protocol 1 peer sends and reads still decodes at the `Hello` level: ours carries the
/// field it reads.
#[test]
fn our_hello_carries_the_field_protocol_1_reads() {
    let json = serde_json::to_value(Server::Hello(Hello::local(&[]))).unwrap();
    assert_eq!(json["Hello"]["protocol"], PROTOCOL);
    assert_eq!(json["Hello"]["lowest"], LOWEST);
}

/// BRIDGE-11: no code compares a `Bye` detail. The detail of an editor's own quit is
/// formatted in one place and read nowhere.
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

/// BRIDGE-4: a fact travels only when its capability was agreed.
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

/// One fact set is not empty, whichever one it is.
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

/// Facts ride in the frame when they differ from the acknowledged frame's, or the frame is full.
#[test]
fn facts_are_sent_with_the_first_frame_and_again_only_when_they_change() {
    let with = |lines: &[&str], facts: Facts| Grid {
        facts,
        ..grid(lines)
    };
    let mut flow = Frames::default();
    flow.offer(with(&["a"], facts("one", true)), false);
    let first = flow.next_frame().unwrap().unwrap();
    assert_eq!(first.facts, Some(facts("one", true)));
    flow.acknowledge(first.seq).unwrap();
    flow.offer(with(&["b"], facts("one", true)), false);
    let second = flow.next_frame().unwrap().unwrap();
    assert_eq!(second.facts, None, "unchanged facts are not repeated");
    flow.acknowledge(second.seq).unwrap();
    flow.offer(with(&["b"], facts("one", false)), false);
    let third = flow.next_frame().unwrap().unwrap();
    assert_eq!(
        third.facts,
        Some(facts("one", false)),
        "mouse capture changed"
    );
    flow.acknowledge(third.seq).unwrap();
    flow.offer(with(&["b"], facts("one", false)), true);
    let full = flow.next_frame().unwrap().unwrap();
    assert_eq!(
        full.facts,
        Some(facts("one", false)),
        "a full frame carries them"
    );
    // No capability agreed: no facts, ever.
    let mut bare = Frames::default();
    bare.offer(with(&["a"], Facts::default()), false);
    assert_eq!(bare.next_frame().unwrap().unwrap().facts, None);
}

/// A frame from before facts existed still decodes; a title is bounded and clean.
#[test]
fn a_frame_without_facts_decodes_and_a_title_is_bounded() {
    let mut flow = Frames::default();
    flow.offer(grid(&["a"]), false);
    let mut value = serde_json::to_value(flow.next_frame().unwrap().unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("facts");
    let frame: Frame = serde_json::from_value(value).unwrap();
    assert_eq!(frame.facts, None);
    let long = "é\u{7}".repeat(400);
    let title = Title::new(&long, true);
    assert!(title.name.len() <= Title::MAX_NAME && !title.name.contains('\u{7}'));
}

/// BRIDGE-4: `Open` is for a pair that both named `open`. One side naming it is not enough, and
/// the name is stable on the wire.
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

/// A text sent as the chunk messages of one direction and put back by `Assembly`: every
/// message goes through the codec, so each one is under the limit.
fn through_the_wire(text: &str) -> Option<String> {
    let mut wire = Vec::new();
    wire.extend(
        encode(&Client::ClipboardReplyBegin {
            id: 3,
            total: text.len() as u64,
        })
        .unwrap(),
    );
    let mut at = 0;
    while at < text.len() {
        let (piece, next) = clipboard::next_chunk(text, at);
        let message = Client::ClipboardReplyChunk {
            id: 3,
            text: piece.into(),
        };
        wire.extend(encode(&message).expect("a chunk fits one message"));
        assert!(next > at, "a chunk makes progress");
        at = next;
    }
    let mut input = wire.as_slice();
    let Some(Client::ClipboardReplyBegin { id: 3, total }) = receive(&mut input).unwrap() else {
        panic!("no Begin");
    };
    let mut assembly = clipboard::Assembly::begin(total).unwrap();
    let mut done = None;
    while let Some(message) = receive::<Client>(&mut input).unwrap() {
        let Client::ClipboardReplyChunk { id: 3, text } = message else {
            panic!("not a chunk");
        };
        assert!(done.is_none(), "chunks after completion");
        done = assembly.push(&text).unwrap();
    }
    done
}

#[test]
fn a_32_mib_text_crosses_in_chunks_and_reassembles_exactly() {
    let unit = "line é€😀 \"quoted\" \\ \t\n\r\u{1}\n";
    let text = unit.repeat((32 << 20) / unit.len() + 1);
    assert!(text.len() > 32 << 20);
    assert!(encode(&Client::ClipboardReply {
        id: 3,
        result: Ok(text.clone())
    })
    .is_err());
    assert!(through_the_wire(&text).as_deref() == Some(text.as_str()));
}

#[test]
fn the_worst_chunk_still_fits_one_message() {
    // Every byte an escaped control character: six bytes of JSON each.
    let text = "\u{1}".repeat(clipboard::CHUNK);
    let packet = encode(&Server::SetClipboardChunk {
        transfer: u64::MAX,
        text,
    })
    .unwrap();
    assert!(packet.len() <= MAX_PAYLOAD + 4);
}

#[test]
fn the_chunk_messages_roundtrip_and_name_their_capability() {
    roundtrip(Server::SetClipboardBegin {
        transfer: 2,
        total: 9,
    });
    roundtrip(Server::SetClipboardChunk {
        transfer: 2,
        text: "é".into(),
    });
    roundtrip(Server::SetClipboardCancel { transfer: 2 });
    roundtrip(Server::ClipboardReadCancel { id: 4 });
    roundtrip(Client::ClipboardReplyBegin { id: 4, total: 9 });
    roundtrip(Client::ClipboardReplyChunk {
        id: 4,
        text: "é".into(),
    });
    roundtrip(Client::SetClipboardCancel { transfer: 2 });
    assert_eq!(Capability::ClipboardChunks.name(), "clipboard_chunks");
    assert_eq!(
        Capability::from_name("clipboard_chunks"),
        Some(Capability::ClipboardChunks)
    );
    let both = negotiate(
        &Hello::local(&[Capability::ClipboardChunks]),
        &Hello::local(&[Capability::ClipboardChunks, Capability::Title]),
    )
    .unwrap();
    assert_eq!(both.capabilities, [Capability::ClipboardChunks].into());
    let one_sided = negotiate(
        &Hello::local(&[Capability::ClipboardChunks]),
        &Hello::local(&[]),
    )
    .unwrap();
    assert!(one_sided.capabilities.is_empty());
}

#[test]
fn the_wire_log_of_a_transfer_holds_ids_sizes_and_no_text() {
    use strop_bridge::wirelog::WireLog;
    let sink = Shared::default();
    let log = WireLog::to_writer(sink.clone());
    let secret = "SECRET-CHUNK-0451";
    encode_logged(
        &Server::SetClipboardBegin {
            transfer: 5,
            total: 99,
        },
        &log,
    )
    .unwrap();
    encode_logged(
        &Server::SetClipboardChunk {
            transfer: 5,
            text: secret.into(),
        },
        &log,
    )
    .unwrap();
    encode_logged(&Server::SetClipboardCancel { transfer: 5 }, &log).unwrap();
    encode_logged(&Server::ClipboardReadCancel { id: 8 }, &log).unwrap();
    encode_logged(&Client::ClipboardReplyBegin { id: 8, total: 7 }, &log).unwrap();
    encode_logged(
        &Client::ClipboardReplyChunk {
            id: 8,
            text: secret.into(),
        },
        &log,
    )
    .unwrap();
    encode_logged(&Client::SetClipboardCancel { transfer: 5 }, &log).unwrap();
    let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    assert!(!text.contains(secret), "{text}");
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let kinds: Vec<_> = lines.iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "SetClipboardBegin",
            "SetClipboardChunk",
            "SetClipboardCancel",
            "ClipboardReadCancel",
            "ClipboardReplyBegin",
            "ClipboardReplyChunk",
            "SetClipboardCancel"
        ]
    );
    assert_eq!(
        (lines[0]["transfer"].as_u64(), lines[0]["total"].as_u64()),
        (Some(5), Some(99))
    );
    assert_eq!(lines[1]["bytes"], secret.len());
    assert_eq!(lines[3]["id"], 8);
    assert_eq!(lines[4]["total"], 7);
}
