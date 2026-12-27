use super::*;
use crate::grid::Grid;
use strop_bridge::{Bye, ByeKind, Capability, CursorShape, CursorStyle, Focus, Run, input::*};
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
        facts: None,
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
/// The next update, failing fast once `ended` says a thread that must outlive
/// the exchange (the peer, the driver) is gone, and after a backstop deadline.
/// The writer thread holds a sender clone until `tx` drops, so the channel
/// never closes on its own when either side fails.
fn next(updates: &async_channel::Receiver<Update>, ended: impl Fn() -> bool) -> Update {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        match updates.try_recv() {
            Ok(update) => return update,
            Err(async_channel::TryRecvError::Closed) => panic!("the driver ended"),
            Err(async_channel::TryRecvError::Empty) => {
                assert!(!ended(), "the peer or the driver stopped before the update");
                assert!(std::time::Instant::now() < deadline, "no update in 10 s");
                thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }
}
#[test]
fn mismatch_names_versions_and_sends_bye() {
    let mut later = Hello::local(&[]);
    (later.protocol, later.lowest, later.strop_version) = (99, 98, "new".into());
    let input = codec::encode(&Server::Hello(later)).unwrap();
    let mut output = Vec::new();
    let e = negotiate(&mut input.as_slice(), &mut output, false).unwrap_err();
    assert!(e.contains("98-99") && e.contains("strop update"), "{e}");
    let mut bytes = output.as_slice();
    assert_eq!(
        codec::receive(&mut bytes).unwrap(),
        Some(Client::Hello(Hello::local(&[
            Capability::Title,
            Capability::Theme,
            Capability::MouseCapture,
            Capability::Open,
            Capability::ClipboardChunks
        ])))
    );
    assert!(matches!(
        codec::receive(&mut bytes).unwrap(),
        Some(Client::Bye(Bye {
            kind: ByeKind::Mismatch,
            ..
        }))
    ));
}
#[test]
fn fake_peer_receives_key_and_acks_for_full_diff_and_resize() {
    let (mut from_client, to_server) = io::pipe().unwrap();
    let (from_server, mut to_client) = io::pipe().unwrap();
    let (events, updates) = async_channel::bounded(2);
    let (tx, inputs) = mpsc::channel();
    let driver = thread::spawn(move || drive(from_server, to_server, inputs, &events, false));
    let peer = thread::spawn(move || {
        codec::send(
            &mut to_client,
            &Server::Hello(Hello {
                strop_version: "test".into(),
                ..Hello::local(&[])
            }),
        )
        .unwrap();
        assert_eq!(
            codec::receive(&mut from_client).unwrap(),
            Some(Client::Hello(Hello::local(&[
                Capability::Title,
                Capability::Theme,
                Capability::MouseCapture,
                Capability::Open,
                Capability::ClipboardChunks
            ])))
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
            &Server::Bye(Bye::new(ByeKind::Quit, "the editor quit")),
        )
        .unwrap();
    });
    // The window writes the native clipboard (CRLF there) and answers the read from it.
    let Update::SetClipboard(text) = next(&updates, || peer.is_finished() || driver.is_finished())
    else {
        panic!("expected a clipboard write")
    };
    let native = text.replace('\n', "\r\n");
    let Update::ClipboardRead(id) = next(&updates, || peer.is_finished() || driver.is_finished())
    else {
        panic!("expected a clipboard read")
    };
    use crate::clipboard::rules::{Reply, Request, resolve};
    let Reply::Message(reply) = resolve(Request::Read(id), false, || Ok(native)).unwrap() else {
        panic!("a short text goes whole")
    };
    tx.send(reply).unwrap();
    let mut grid = Grid::default();
    for seq in 1..=3 {
        let Update::Frame(frame) = next(&updates, || peer.is_finished() || driver.is_finished())
        else {
            panic!("expected a frame")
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
#[cfg(unix)]
fn exit(code: u8) -> ExitStatus {
    std::os::unix::process::ExitStatusExt::from_raw(i32::from(code) << 8)
}
#[cfg(windows)]
fn exit(code: u8) -> ExitStatus {
    std::os::windows::process::ExitStatusExt::from_raw(u32::from(code))
}
/// A process that is still running (`running`) until killed, or has already exited.
struct Fake {
    status: ExitStatus,
    running: bool,
    killed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What a kill does to the editor's pipes: the peer that holds them lets go.
    on_kill: Option<mpsc::Sender<()>>,
}
impl Process for Fake {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        Ok((!self.running).then_some(self.status))
    }
    fn kill(&mut self) -> io::Result<()> {
        self.killed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.running = false;
        if let Some(release) = &self.on_kill {
            crate::shutdown::delivered(release.send(()));
        }
        Ok(())
    }
    fn wait(&mut self) -> io::Result<ExitStatus> {
        Ok(self.status)
    }
}
struct Outcome {
    result: Result<(), String>,
    killed: bool,
}
/// Runs `run` against a fake editor whose protocol side is `peer`, given the
/// editor's end of the pipes, with the stated stderr and exit.
fn supervised(
    peer: impl FnOnce(&mut io::PipeReader, &mut io::PipeWriter) + Send + 'static,
    stderr: Vec<u8>,
    status: ExitStatus,
    running: bool,
) -> Outcome {
    let (mut from_client, to_server) = io::pipe().unwrap();
    let (from_server, mut to_client) = io::pipe().unwrap();
    let killed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let process = Fake {
        status,
        running,
        killed: killed.clone(),
        on_kill: None,
    };
    let (events, _updates) = async_channel::unbounded();
    let (tx, inputs) = mpsc::channel();
    let peer = thread::spawn(move || peer(&mut from_client, &mut to_client));
    let launch = move || {
        Ok(Launched {
            process: Box::new(process),
            stdout: Box::new(from_server),
            stdin: Box::new(to_server),
            stderr: Box::new(io::Cursor::new(stderr)),
        })
    };
    let result = super::run("strop", false, launch, &Slot::default(), inputs, &events);
    // The input writer holds the editor's stdin until its queue closes; without
    // this a peer still waiting for a Hello that never came would wait forever.
    drop(tx);
    peer.join().unwrap();
    Outcome {
        result,
        killed: killed.load(std::sync::atomic::Ordering::SeqCst),
    }
}
fn handshake_then(
    bye: Bye,
) -> impl FnOnce(&mut io::PipeReader, &mut io::PipeWriter) + Send + 'static {
    move |from_client, to_client| {
        codec::send(
            to_client,
            &Server::Hello(Hello {
                strop_version: "test".into(),
                ..Hello::local(&[])
            }),
        )
        .unwrap();
        assert!(matches!(
            codec::receive(from_client).unwrap(),
            Some(Client::Hello(_))
        ));
        codec::send(to_client, &Server::Bye(bye)).unwrap();
    }
}
#[test]
fn a_quit_and_a_clean_exit_end_the_session_without_killing_the_editor() {
    let out = supervised(
        handshake_then(Bye::new(ByeKind::Quit, "the editor quit")),
        b"noise".to_vec(),
        exit(0),
        true,
    );
    assert_eq!(out.result, Ok(()));
    assert!(!out.killed);
}
#[test]
fn a_failed_editor_that_keeps_running_is_killed_and_explained_with_its_stderr() {
    let out = supervised(
        handshake_then(Bye::new(ByeKind::Failed, "no room")),
        b"  disk is full\n".to_vec(),
        exit(3),
        true,
    );
    let e = out.result.unwrap_err();
    assert!(
        e.starts_with(&format!("no room (editor \"strop\", WSL {})", exit(3)))
            && e.ends_with("Details: disk is full"),
        "{e}"
    );
    assert!(out.killed);
}
#[test]
fn a_failure_after_the_editor_exited_is_not_a_kill() {
    let out = supervised(
        handshake_then(Bye::new(ByeKind::Failed, "no room")),
        Vec::new(),
        exit(0),
        false,
    );
    assert!(out.result.unwrap_err().starts_with("no room (editor"));
    assert!(!out.killed);
}
#[test]
fn a_bad_exit_status_fails_a_session_that_ended_with_a_quit() {
    let out = supervised(
        handshake_then(Bye::new(ByeKind::Quit, "the editor quit")),
        Vec::new(),
        exit(2),
        false,
    );
    let e = out.result.unwrap_err();
    assert_eq!(
        e,
        format!("child exited early (editor \"strop\", WSL {})", exit(2))
    );
    assert!(!out.killed);
}
#[test]
fn only_the_last_8192_bytes_of_stderr_are_kept() {
    let mut stderr = vec![b'A'; 5000];
    stderr.extend([b'B'; 5000]);
    let out = supervised(
        handshake_then(Bye::new(ByeKind::Failed, "x")),
        stderr,
        exit(1),
        false,
    );
    let e = out.result.unwrap_err();
    let details = e.split_once("Details: ").unwrap().1;
    assert_eq!(details, format!("{}{}", "A".repeat(3192), "B".repeat(5000)));
}
/// What `drive` makes of a peer that sends `script` and then closes.
fn driven(script: &[Server]) -> Result<(), String> {
    let bytes: Vec<u8> = script
        .iter()
        .flat_map(|m| codec::encode(m).unwrap())
        .collect();
    let (events, _updates) = async_channel::unbounded();
    let (_tx, inputs) = mpsc::channel();
    drive(bytes.as_slice(), io::sink(), inputs, &events, false)
}
fn peer_hello() -> Server {
    Server::Hello(Hello {
        strop_version: "test".into(),
        ..Hello::local(&[])
    })
}
#[test]
fn the_bye_kind_decides_whether_the_session_failed() {
    for (kind, ok) in [
        (ByeKind::Quit, true),
        (ByeKind::Detached, true),
        (ByeKind::Mismatch, false),
        (ByeKind::Failed, false),
    ] {
        let result = driven(&[peer_hello(), Server::Bye(Bye::new(kind, "detail"))]);
        assert_eq!(result.is_ok(), ok, "{kind:?}");
        if !ok {
            assert_eq!(result, Err("detail".into()));
        }
    }
}
#[test]
fn a_second_hello_and_a_missing_bye_are_errors() {
    assert_eq!(
        driven(&[peer_hello(), peer_hello()]),
        Err("unexpected second Hello".into())
    );
    assert_eq!(
        driven(&[peer_hello()]),
        Err("WSL exited without Bye".into())
    );
}
#[test]
fn a_bye_instead_of_a_hello_is_the_peers_reason_and_anything_else_is_not_strop() {
    let mut out = Vec::new();
    let bye = Server::Bye(Bye::new(ByeKind::Failed, "no strop here"));
    let input = codec::encode(&bye).unwrap();
    assert_eq!(
        negotiate(&mut input.as_slice(), &mut out, false),
        Err("no strop here".into())
    );
    let input = codec::encode(&Server::ClipboardRead { id: 1 }).unwrap();
    assert_eq!(
        negotiate(&mut input.as_slice(), &mut out, false),
        Err("expected strop Hello".into())
    );
    assert_eq!(
        negotiate(&mut [].as_slice(), &mut out, false),
        Err("expected strop Hello".into())
    );
}
/// Not a test of its own: the editor stand-in for `a_real_child_is_waited_on_polled_and_killed`.
/// It blocks until its stdin closes, so it ends only when killed or abandoned.
#[test]
#[ignore = "only runs as the child of a_real_child_is_waited_on_polled_and_killed"]
fn blocks_on_stdin() {
    io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
}
#[test]
fn a_real_child_is_waited_on_polled_and_killed() {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "session::tests::blocks_on_stdin"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let process: &mut dyn Process = &mut child;
    assert_eq!(process.try_wait().unwrap(), None);
    process.kill().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while process.try_wait().unwrap().is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "the kill did not end it"
        );
        thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!process.wait().unwrap().success());
}
/// A session client against a fake session server: `server` plays the bridge's end and is
/// given the client's messages up to the end of the connection.
fn attached(
    server: impl FnOnce(&mut io::PipeReader, &mut io::PipeWriter) + Send + 'static,
    send: Option<Client>,
) -> (Result<(), String>, Vec<Update>) {
    attached_naming(&[Capability::Detach], server, send)
}
/// `attached`, with the capabilities the server names in its Hello.
fn attached_naming(
    names: &'static [Capability],
    server: impl FnOnce(&mut io::PipeReader, &mut io::PipeWriter) + Send + 'static,
    send: impl IntoIterator<Item = Client>,
) -> (Result<(), String>, Vec<Update>) {
    let (mut from_client, to_server) = io::pipe().unwrap();
    let (from_server, mut to_client) = io::pipe().unwrap();
    let (events, updates) = async_channel::unbounded();
    let (tx, inputs) = mpsc::channel();
    for message in send {
        tx.send(message).unwrap();
    }
    // The peer may wait for EOF. Even a writer that ignores Detach must run out of input.
    drop(tx);
    let peer = thread::spawn(move || {
        codec::send(&mut to_client, &Server::Hello(Hello::local(names))).unwrap();
        server(&mut from_client, &mut to_client)
    });
    let result = drive(from_server, to_server, inputs, &events, true);
    peer.join().unwrap();
    (
        result,
        std::iter::from_fn(|| updates.try_recv().ok()).collect(),
    )
}
#[test]
fn a_session_names_detach_and_closing_sends_it_and_just_closes() {
    let (result, updates) = attached(
        |from_client, to_client| {
            let Some(Client::Hello(hello)) = codec::receive(from_client).unwrap() else {
                panic!("expected the window's Hello")
            };
            assert!(hello.capabilities.iter().any(|c| c == "detach"));
            assert_eq!(codec::receive(from_client).unwrap(), Some(Client::Detach));
            codec::send(
                to_client,
                &Server::Bye(Bye::new(ByeKind::Detached, "detached")),
            )
            .unwrap();
        },
        Some(crate::detach::close_message(true)),
    );
    assert_eq!(result, Ok(()));
    assert!(updates.is_empty(), "no message for our own detach");
}
#[test]
fn a_relay_that_leaves_after_our_detach_is_not_a_failure() {
    let (result, updates) = attached(
        |from_client, _| {
            assert!(matches!(
                codec::receive(from_client).unwrap(),
                Some(Client::Hello(_))
            ));
            assert_eq!(codec::receive(from_client).unwrap(), Some(Client::Detach));
        },
        Some(Client::Detach),
    );
    assert_eq!(result, Ok(()));
    assert!(updates.is_empty());
}
#[test]
fn a_take_over_is_shown_not_failed() {
    let (result, updates) = attached(
        |_, to_client| {
            codec::send(
                to_client,
                &Server::Bye(Bye::new(ByeKind::Detached, "attached elsewhere")),
            )
            .unwrap();
        },
        None,
    );
    assert_eq!(result, Ok(()));
    let [Update::Displaced(message)] = updates.as_slice() else {
        panic!("expected one take-over message")
    };
    assert!(
        message.starts_with("This session was opened in another window."),
        "{message}"
    );
}
#[test]
fn a_session_client_never_writes_a_detach_the_server_did_not_name() {
    let (result, updates) = attached_naming(
        &[],
        |from_client, _| {
            let Some(Client::Hello(hello)) = codec::receive(from_client).unwrap() else {
                panic!("expected the window's Hello")
            };
            // A session window names `detach`; the server does not, so none is agreed.
            assert!(hello.capabilities.iter().any(|c| c == "detach"));
            // The window leaves by closing the pipe: end of input, no `Detach`.
            assert_eq!(codec::receive(from_client).unwrap(), None::<Client>);
        },
        // Leaving must close the pipe before any later input can reach the editor.
        [Client::Detach, Client::Focus(false)],
    );
    assert_eq!(result, Ok(()));
    assert!(
        updates.is_empty(),
        "closing is not a failure: {}",
        updates.len()
    );
}
#[test]
fn a_client_without_a_session_does_not_name_detach() {
    let mut out = Vec::new();
    let input = codec::encode(&Server::Hello(Hello::local(&[]))).unwrap();
    negotiate(&mut input.as_slice(), &mut out, false).unwrap();
    let Some(Client::Hello(hello)) = codec::receive(&mut out.as_slice()).unwrap() else {
        panic!("expected a Hello")
    };
    assert!(!hello.capabilities.iter().any(|c| c == "detach"));
}

/// BRIDGE-4: the window never sends an `Open` the editor did not agree to, and says why.
#[test]
fn an_open_the_editor_did_not_agree_to_is_never_sent() {
    let agreed = |caps: &[Capability]| {
        strop_bridge::negotiate(&Hello::local(&[Capability::Open]), &Hello::local(caps)).unwrap()
    };
    let open = || Client::Open {
        path: "/mnt/c/a.rs".into(),
    };
    let Err(Refused::Notice(refused)) = permitted(open(), &agreed(&[])) else {
        panic!("an unagreed Open is refused with a notice")
    };
    assert!(refused.contains("cannot open dropped files"), "{refused}");
    assert!(refused.contains("strop update"), "{refused}");
    assert_eq!(permitted(open(), &agreed(&[Capability::Open])), Ok(open()));
    assert_eq!(permitted(Client::Close, &agreed(&[])), Ok(Client::Close));
}
/// The updates `drive` makes of a peer that agreed `clipboard_chunks` and sends `script`.
fn updates_of(script: &[Server]) -> Vec<Update> {
    let hello = Server::Hello(Hello {
        strop_version: "test".into(),
        ..Hello::local(&[Capability::ClipboardChunks])
    });
    let bytes: Vec<u8> = std::iter::once(&hello)
        .chain(script)
        .flat_map(|m| codec::encode(m).unwrap())
        .chain(codec::encode(&Server::Bye(Bye::new(ByeKind::Quit, "done"))).unwrap())
        .collect();
    let (events, updates) = async_channel::unbounded();
    let (_tx, inputs) = mpsc::channel();
    drive(bytes.as_slice(), io::sink(), inputs, &events, false).unwrap();
    drop(events);
    std::iter::from_fn(|| updates.try_recv().ok()).collect()
}
fn chunk(transfer: u64, text: &str) -> Server {
    Server::SetClipboardChunk {
        transfer,
        text: text.into(),
    }
}
#[test]
fn a_copy_in_chunks_is_set_once_and_only_when_whole() {
    let updates = updates_of(&[
        Server::SetClipboardBegin {
            transfer: 1,
            total: 6,
        },
        chunk(1, "abc"),
        Server::SetClipboardBegin {
            transfer: 2,
            total: 6,
        },
        chunk(1, "zzz"), // the superseded one: ignored
        chunk(2, "abc"),
        chunk(2, "def"),
        Server::SetClipboardBegin {
            transfer: 3,
            total: 4,
        },
        chunk(3, "ab"),
        Server::SetClipboardCancel { transfer: 3 },
        chunk(3, "cd"), // after the cancel: ignored, nothing is set
        Server::ClipboardReadCancel { id: 9 },
    ]);
    let kinds: Vec<_> = updates
        .iter()
        .map(|u| match u {
            Update::ChunksAgreed => "agreed".to_owned(),
            Update::SetClipboard(text) => format!("set {text}"),
            Update::CancelRead(id) => format!("cancel {id}"),
            _ => "other".to_owned(),
        })
        .collect();
    assert_eq!(kinds, ["agreed", "set abcdef", "cancel 9"]);
}
#[test]
fn a_copy_over_the_limit_is_refused_with_a_cancel_and_a_notice() {
    let total = strop_bridge::clipboard::MAX_TOTAL as u64 + 1;
    let updates = updates_of(&[
        Server::SetClipboardBegin { transfer: 4, total },
        chunk(4, "late"),
    ]);
    assert!(matches!(updates[0], Update::ChunksAgreed));
    let Update::RefuseCopy(4, why) = &updates[1] else {
        panic!("not refused")
    };
    assert!(why.contains("64 MiB"), "{why}");
    assert_eq!(updates.len(), 2, "the late chunk set nothing");
}
/// BRIDGE-4: `permitted` is the one gate, for every message that needs a capability.
#[test]
fn every_client_message_is_gated_by_the_capability_it_needs() {
    use strop_bridge::{ClipboardError, Hello as H};
    let all = [
        Capability::Detach,
        Capability::Open,
        Capability::ClipboardChunks,
    ];
    let every: Vec<(Client, Option<Capability>)> = vec![
        (Client::Hello(H::local(&[])), None),
        (Client::Bye(Bye::new(ByeKind::Failed, "x")), None),
        (Client::Input(Input::Paste("p".into())), None),
        (Client::Resize { cols: 1, rows: 1 }, None),
        (Client::Focus(true), None),
        (Client::FrameAck { seq: 1 }, None),
        (
            Client::ClipboardReply {
                id: 1,
                result: Err(ClipboardError::Unavailable),
            },
            None,
        ),
        (
            Client::ClipboardReplyBegin { id: 1, total: 2 },
            Some(Capability::ClipboardChunks),
        ),
        (
            Client::ClipboardReplyChunk {
                id: 1,
                text: "t".into(),
            },
            Some(Capability::ClipboardChunks),
        ),
        (
            Client::SetClipboardCancel { transfer: 1 },
            Some(Capability::ClipboardChunks),
        ),
        (Client::Close, None),
        (Client::Detach, Some(Capability::Detach)),
        (Client::Open { path: "/a".into() }, Some(Capability::Open)),
    ];
    let agreeing = |names: &[Capability]| {
        strop_bridge::negotiate(&Hello::local(&all), &Hello::local(names)).unwrap()
    };
    for (msg, needed) in &every {
        let copy = |m: &Client| bridge_copy(m);
        for named in all {
            // The server names exactly one capability.
            let agreed = agreeing(&[named]);
            let result = permitted(copy(msg), &agreed);
            if needed.is_none_or(|n| n == named) {
                assert_eq!(result, Ok(copy(msg)), "{msg:?} with {named:?}");
            } else {
                assert!(result.is_err(), "{msg:?} with only {named:?}");
            }
        }
        let none = permitted(copy(msg), &agreeing(&[]));
        assert_eq!(
            none.is_err(),
            needed.is_some(),
            "{msg:?} with nothing agreed"
        );
        assert_eq!(permitted(copy(msg), &agreeing(&all)), Ok(copy(msg)));
    }
    // The refusal of `Detach` is the one that is not a notice.
    assert_eq!(
        permitted(Client::Detach, &agreeing(&[])),
        Err(Refused::Detach)
    );
}
/// `Client` is not `Clone`; round-trip it through the codec.
fn bridge_copy(msg: &Client) -> Client {
    let bytes = codec::encode(msg).unwrap();
    codec::receive(&mut bytes.as_slice()).unwrap().unwrap()
}
/// The editor hangs after its Hello: it holds its pipes until `release` is told, with a
/// deadline on that wait. Returns the process, its pipes and the sender that releases it.
fn hung(
    on_kill: bool,
    leaves: bool,
) -> (
    Launched,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    mpsc::Sender<()>,
) {
    let (mut from_client, to_server) = io::pipe().unwrap();
    let (from_server, mut to_client) = io::pipe().unwrap();
    let (release, released) = mpsc::channel();
    let killed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let process = Fake {
        status: exit(if leaves { 0 } else { 1 }),
        running: true,
        killed: killed.clone(),
        on_kill: on_kill.then(|| release.clone()),
    };
    thread::spawn(move || {
        codec::send(
            &mut to_client,
            &Server::Hello(Hello {
                strop_version: "test".into(),
                ..Hello::local(&[])
            }),
        )
        .unwrap();
        assert!(matches!(
            codec::receive(&mut from_client).unwrap(),
            Some(Client::Hello(_))
        ));
        // Hung: no answer to anything until released (or the test is long over).
        released
            .recv_timeout(std::time::Duration::from_secs(30))
            .ok();
        if leaves {
            crate::shutdown::delivered(codec::send(
                &mut to_client,
                &Server::Bye(Bye::new(ByeKind::Quit, "bye")),
            ));
        }
    });
    let launched = Launched {
        process: Box::new(process),
        stdout: Box::new(from_server),
        stdin: Box::new(to_server),
        stderr: Box::new(io::empty()),
    };
    (launched, killed, release)
}
const TEST_BOUND: std::time::Duration = std::time::Duration::from_secs(20);
#[test]
fn a_hung_editor_is_killed_after_the_grace_and_the_session_ends() {
    let (launched, killed, _release) = hung(true, false);
    let (events, updates) = async_channel::unbounded();
    let (_tx, inputs) = mpsc::channel();
    let supervisor = supervise("strop".into(), false, move || Ok(launched), inputs, events);
    let started = std::time::Instant::now();
    let how = supervisor.shut_down(std::time::Duration::from_millis(20), TEST_BOUND);
    assert_eq!(how, Shutdown::Killed);
    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(started.elapsed() < TEST_BOUND);
    // The session reports how it ended; nobody is listening in a real window by now.
    assert!(matches!(next(&updates, || false), Update::Error(_)));
}
#[test]
fn an_editor_that_ends_within_the_grace_is_not_killed() {
    let (launched, killed, release) = hung(false, true);
    let (events, _updates) = async_channel::unbounded();
    let (_tx, inputs) = mpsc::channel();
    let supervisor = supervise("strop".into(), false, move || Ok(launched), inputs, events);
    // A leaving editor says Bye and the session ends by itself.
    release.send(()).unwrap();
    assert_eq!(
        supervisor.shut_down(TEST_BOUND, TEST_BOUND),
        Shutdown::Ended
    );
    assert!(!killed.load(std::sync::atomic::Ordering::SeqCst));
}
#[test]
fn a_session_that_survives_the_kill_is_abandoned_not_waited_for() {
    let (launched, killed, release) = hung(false, false);
    let (events, _updates) = async_channel::unbounded();
    let (_tx, inputs) = mpsc::channel();
    let supervisor = supervise("strop".into(), false, move || Ok(launched), inputs, events);
    let how = supervisor.shut_down(
        std::time::Duration::from_millis(20),
        std::time::Duration::from_millis(20),
    );
    assert_eq!(how, Shutdown::Abandoned);
    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
    release.send(()).unwrap();
}
/// A reader that panics on its first read.
struct Panics;
fn explode() -> ! {
    panic!("reader exploded")
}
impl Read for Panics {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        explode()
    }
}
#[test]
fn a_panicking_reader_reaches_the_strip_and_ends_the_editor() {
    let (_peer_out, to_server) = io::pipe().unwrap();
    let killed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let launched = Launched {
        process: Box::new(Fake {
            status: exit(1),
            running: true,
            killed: killed.clone(),
            on_kill: None,
        }),
        stdout: Box::new(Panics),
        stdin: Box::new(to_server),
        stderr: Box::new(io::empty()),
    };
    let (events, updates) = async_channel::unbounded();
    let (_tx, inputs) = mpsc::channel();
    let supervisor = supervise("strop".into(), false, move || Ok(launched), inputs, events);
    let Update::Error(e) = next(&updates, || false) else {
        panic!("the panic is a fatal error")
    };
    assert!(
        e.contains("session reader") && e.contains("reader exploded"),
        "{e}"
    );
    assert_eq!(
        supervisor.shut_down(TEST_BOUND, TEST_BOUND),
        Shutdown::Ended
    );
    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
}
#[test]
fn a_panicking_worker_reaches_the_strip_by_name() {
    let (events, updates) = async_channel::unbounded();
    watched("input writer", &events, || panic!("writer exploded"));
    let Update::Error(e) = next(&updates, || false) else {
        panic!("the panic is a fatal error")
    };
    assert!(
        e.contains("input writer") && e.contains("writer exploded"),
        "{e}"
    );
}
