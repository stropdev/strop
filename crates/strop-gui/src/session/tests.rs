use super::*;
use crate::grid::Grid;
use strop_bridge::{CursorShape, CursorStyle, Focus, Run, input::*};
fn frame(seq: u64, cols: u16, rows: Vec<(u16, Vec<Run>)>) -> Server {
    Server::Frame(Frame {
        seq,
        size: (cols, 2),
        rows,
        cursor: Some((0, 0)),
        cursor_style: CursorStyle {
            shape: CursorShape::Block,
            blinking: true,
        },
        text_input: true,
        focus: Focus {
            pane: 0,
            document: 42,
            revision: seq,
        },
    })
}
fn run(n: u16, s: &str, skip: bool) -> Run {
    Run(n, s.into(), 1, 2, 0, 0, skip)
}
#[test]
fn mismatch_names_versions_and_sends_bye() {
    let input = codec::encode(&Server::Hello {
        protocol: 99,
        strop_version: "old".into(),
    })
    .unwrap();
    let mut output = Vec::new();
    let e = negotiate(&mut input.as_slice(), &mut output).unwrap_err();
    assert!(e.contains("local 1, peer 99") && e.contains("run install.sh inside WSL"));
    let mut bytes = output.as_slice();
    assert_eq!(
        codec::receive(&mut bytes).unwrap(),
        Some(Client::Hello { protocol: PROTOCOL })
    );
    assert!(matches!(
        codec::receive(&mut bytes).unwrap(),
        Some(Client::Bye { .. })
    ));
}
#[test]
fn fake_peer_receives_key_and_acks_for_full_diff_and_resize() {
    let (mut from_client, to_server) = io::pipe().unwrap();
    let (from_server, mut to_client) = io::pipe().unwrap();
    let (events, updates) = async_channel::bounded(2);
    let (tx, inputs) = mpsc::channel();
    let driver = thread::spawn(move || drive(from_server, to_server, inputs, &events));
    let peer = thread::spawn(move || {
        codec::send(
            &mut to_client,
            &Server::Hello {
                protocol: PROTOCOL,
                strop_version: "test".into(),
            },
        )
        .unwrap();
        assert_eq!(
            codec::receive(&mut from_client).unwrap(),
            Some(Client::Hello { protocol: PROTOCOL })
        );
        codec::send(
            &mut to_client,
            &Server::SetClipboard {
                text: "native copy\n".into(),
            },
        )
        .unwrap();
        codec::send(&mut to_client, &Server::ClipboardRead { id: 71 }).unwrap();
        assert_eq!(
            codec::receive(&mut from_client).unwrap(),
            Some(Client::ClipboardReply {
                id: 71,
                result: Ok("native copy\n".into())
            })
        );
        for f in [
            frame(
                1,
                2,
                vec![
                    (0, vec![run(1, "字", false), run(1, " ", true)]),
                    (1, vec![run(2, " ", false)]),
                ],
            ),
            frame(2, 2, vec![(1, vec![run(2, "b", false)])]),
            frame(
                3,
                1,
                vec![(0, vec![run(1, "x", false)]), (1, vec![run(1, "y", false)])],
            ),
        ] {
            let Server::Frame(ref row) = f else {
                unreachable!()
            };
            codec::send(&mut to_client, &f).unwrap();
            assert_eq!(
                codec::receive(&mut from_client).unwrap(),
                Some(Client::FrameAck { seq: row.seq })
            );
            if row.seq == 1 {
                assert!(matches!(
                    codec::receive(&mut from_client).unwrap(),
                    Some(Client::Input(Input::Key(KeyEvent {
                        code: KeyCode::Char('b'),
                        kind: KeyKind::Press,
                        ..
                    })))
                ))
            }
        }
        assert_eq!(
            codec::receive(&mut from_client).unwrap(),
            Some(Client::Close)
        );
        codec::send(
            &mut to_client,
            &Server::Bye {
                reason: "editor quit".into(),
            },
        )
        .unwrap();
    });
    let Update::SetClipboard(text) = updates.recv_blocking().unwrap() else {
        panic!("expected clipboard write")
    };
    let fake_native_clipboard = text.replace('\n', "\r\n");
    let Update::ClipboardRead(id) = updates.recv_blocking().unwrap() else {
        panic!("expected clipboard read")
    };
    tx.send(
        crate::clipboard::resolve(crate::clipboard::Request::Read(id), || {
            Ok(fake_native_clipboard)
        })
        .unwrap(),
    )
    .unwrap();
    let mut grid = Grid::default();
    for seq in 1..=3 {
        let Update::Frame(frame) = updates.recv_blocking().unwrap() else {
            panic!("expected frame")
        };
        let ack = grid.apply(frame).unwrap();
        tx.send(ack).unwrap();
        if seq == 1 {
            let mut keys = crate::keys::Keys::default();
            let k = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke {
                    key: "b".into(),
                    modifiers: Default::default(),
                    key_char: None,
                },
                prefer_character_input: false,
                is_held: false,
            };
            assert_eq!(keys.down(&k), None);
            tx.send(Client::Input(keys.commit("b").unwrap())).unwrap();
        }
        if seq <= 2 {
            assert_eq!(grid.rows[0], [run(1, "字", false), run(1, " ", true)]);
        }
        if seq == 2 {
            assert_eq!(grid.rows[1], [run(2, "b", false)]);
        }
    }
    assert_eq!(
        grid.rows,
        [vec![run(1, "x", false)], vec![run(1, "y", false)]]
    );
    tx.send(Client::Close).unwrap();
    peer.join().unwrap();
    driver.join().unwrap().unwrap();
}
