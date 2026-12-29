//! Chunked clipboard wire tests (#408, BRIDGE-17/18) over the Protocol 3 binary codec.
use std::fmt::Debug;
use strop_bridge::{codec::*, wirelog::WireLog, *};

fn roundtrip<M: WireMessage + Debug + PartialEq>(message: M) {
    let packet = encode(&message).unwrap();
    assert_eq!(
        u32::from_le_bytes(packet[..4].try_into().unwrap()) as usize,
        packet.len() - 4
    );
    assert_eq!(receive::<M>(&mut packet.as_slice()).unwrap(), Some(message));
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
