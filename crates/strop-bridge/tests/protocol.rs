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
