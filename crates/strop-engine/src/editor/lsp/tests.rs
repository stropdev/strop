use super::attach::{AttachDecision, AttachRecord};
use super::*;
use crate::editor::{document::Document, events::Completion};
use strop_core::frontend_input::Key;
use strop_core::worker::WorkerId;
use strop_core::{
    id::{BufferRevision, ByteColumn, LineIndex},
    Buffer,
};
use strop_lsp::protocol::{Diag, ResolvedDiag, Severity};
use strop_lsp::{
    LspEvent, PositionEncoding, ReplyContext, RequestId, RequestKind, RequestStamp, ServerColumn,
    ServerId, ServerPosition, WireVersion,
};

/// A real ticket from the scheduler's table, as the attach launch issues.
fn issue_ticket(e: &mut Editor) -> WorkerId {
    e.scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        .unwrap()
        .id
}

fn editor(text: &str) -> Editor {
    let mut buffer = Buffer::from_text(text);
    buffer.path = Some(PathBuf::from("/workspace/origin.txt"));
    Editor::new_in(buffer, PathBuf::from("/workspace"))
}

fn attach_key(e: &Editor, language: &str) -> super::attach::AttachKey {
    super::attach::AttachKey {
        target: strop_core::workspace::Filesystem::Local,
        language: language.into(),
        path: e.buf().path.clone().unwrap(),
    }
}

fn diag_key(path: &std::path::Path) -> strop_core::workspace::ResourceLocation {
    strop_core::workspace::ResourceLocation::local(path.to_path_buf())
}

fn arm(e: &mut Editor, id: u64, kind: RequestKind, encoding: PositionEncoding) -> ReplyContext {
    let document = e.current();
    let revision = e.buf().revision();
    let server = ServerId::new(7);
    let path = e.buf().path.clone().unwrap();
    e.lsp_state.bindings.insert(
        document,
        state::Binding {
            server,
            revision,
            path,
            root: PathBuf::from("/workspace"),
            language: "rust".into(),
            target: strop_core::workspace::Filesystem::Local,
        },
    );
    let stamp = RequestStamp {
        request: RequestId::new(id),
        server,
        document,
        revision,
    };
    if kind == RequestKind::Hover {
        e.lsp_state.hover = Some(stamp);
    } else {
        e.lsp_state.navigation = Some(stamp);
    }
    ReplyContext {
        stamp,
        encoding,
        kind,
    }
}

mod hover;

fn hover(e: &mut Editor, context: ReplyContext, text: &str) {
    e.handle_app_event(Completion::Lsp(LspEvent::HoverText {
        context,
        text: text.into(),
    }));
    e.wait_analysis();
}

fn diagnostics(
    e: &mut Editor,
    context: ReplyContext,
    encoding: PositionEncoding,
    diags: Vec<Diag>,
) {
    let path = e.buf().path.clone().unwrap();
    e.handle_app_event(Completion::Lsp(LspEvent::Diagnostics {
        context: strop_lsp::DiagnosticContext {
            server: context.stamp.server,
            document: context.stamp.document,
            revision: context.stamp.revision,
            encoding,
            version: Some(WireVersion::new(1)),
        },
        doc: diag_key(&path),
        diags,
    }));
}

#[test]
fn moving_the_cursor_revokes_a_pending_hover() {
    let mut editor = editor("abc\n");
    let context = arm(&mut editor, 0, RequestKind::Hover, PositionEncoding::Utf8);
    editor.feed(Key::Char('l'));
    hover(&mut editor, context, "old cursor documentation");
    assert!(editor.lsp_state.hover_card.is_none());
}

#[test]
fn older_hover_cannot_overwrite_newer_reply_at_revision_zero() {
    let mut e = editor("let x = 1;\n");
    assert_eq!(e.buf().revision(), BufferRevision::new(0));
    let old = arm(&mut e, 0, RequestKind::Hover, PositionEncoding::Utf8);
    let new = arm(&mut e, 1, RequestKind::Hover, PositionEncoding::Utf8);
    hover(&mut e, new, "new answer");
    hover(&mut e, old, "old answer");
    assert_eq!(e.hover_card(), Some("new answer"));
}

#[test]
fn equal_revision_documents_do_not_share_hover_ownership() {
    let mut e = editor("a\n");
    e.feed_text("ix");
    e.feed(Key::Esc);
    let old = arm(&mut e, 0, RequestKind::Hover, PositionEncoding::Utf8);
    let mut buffer = Buffer::from_text("b\n");
    buffer.path = Some(PathBuf::from("/workspace/other.txt"));
    let other = e.world.docs.try_insert(Document::new(buffer)).unwrap();
    e.switch_to(other);
    e.feed_text("iy");
    e.feed(Key::Esc);
    let new = arm(&mut e, 1, RequestKind::Hover, PositionEncoding::Utf8);
    assert_eq!(old.stamp.revision, new.stamp.revision);
    assert_ne!(old.stamp.document, new.stamp.document);
    hover(&mut e, old, "wrong document");
    assert!(e.lsp_state.hover_card.is_none());
    hover(&mut e, new, "right document");
    assert_eq!(e.hover_card(), Some("right document"));
}

#[test]
fn a_hover_card_arriving_mid_insert_swallows_no_keystroke() {
    // field report: "esc from insert sometimes needs a second press" —
    // an async hover reply opened its card over insert mode and the next
    // key died dismissing it. Now the card dismisses AND the key lands.
    let mut e = editor("a\n");
    e.feed_text("i");
    assert_eq!(e.world.mode, crate::editor::Mode::Insert);
    e.fixture_set_hover_card(Some("late answer".into()))
        .unwrap();
    e.feed(Key::Esc);
    assert!(e.lsp_state.hover_card.is_none(), "card dismissed");
    assert_eq!(
        e.world.mode,
        crate::editor::Mode::Normal,
        "esc still exits insert"
    );
    // a typed char dismisses the card and still inserts
    e.feed_text("i");
    e.fixture_set_hover_card(Some("late again".into())).unwrap();
    e.feed_text("z");
    assert_eq!(e.buf().text().to_string(), "za\n");
    assert!(e.lsp_state.hover_card.is_none());
}

#[test]
fn revision_zero_is_valid_but_does_not_bypass_edit_rejection() {
    let mut e = editor("a\n");
    let zero = arm(&mut e, 0, RequestKind::SwitchHeader, PositionEncoding::Utf8);
    e.handle_lsp_event(LspEvent::Note {
        context: zero,
        text: "valid zero".into(),
    });
    assert_eq!(e.world.message, "valid zero");
    let stale = arm(&mut e, 1, RequestKind::SwitchHeader, PositionEncoding::Utf8);
    e.feed_text("ix");
    e.feed(Key::Esc);
    assert_ne!(e.buf().revision(), stale.stamp.revision);
    e.world.message = "after edit".into();
    e.handle_lsp_event(LspEvent::Note {
        context: stale,
        text: "stale zero".into(),
    });
    assert_eq!(e.world.message, "after edit");
}

#[test]
fn close_reopen_same_path_rejects_old_incarnation_reply() {
    let mut e = editor("old disk text\n");
    let old = arm(&mut e, 0, RequestKind::Hover, PositionEncoding::Utf8);
    let path = e.buf().path.clone().unwrap();
    let mut other = Buffer::from_text("keep editor alive\n");
    other.path = Some(PathBuf::from("/workspace/other.txt"));
    e.world.docs.try_insert(Document::new(other)).unwrap();
    assert!(e.close_buffer(true));
    let mut reopened = Buffer::from_text("externally replaced content\n");
    reopened.path = Some(path);
    let replacement = e.world.docs.try_insert(Document::new(reopened)).unwrap();
    e.switch_to(replacement);
    let new = arm(&mut e, 1, RequestKind::Hover, PositionEncoding::Utf8);
    assert_ne!(old.stamp.document, new.stamp.document);
    assert_eq!(old.stamp.revision, new.stamp.revision);
    hover(&mut e, old, "closed document");
    assert!(e.lsp_state.hover_card.is_none());
    hover(&mut e, new, "fresh document");
    assert_eq!(e.hover_card(), Some("fresh document"));
    assert_eq!(e.buf().text().to_string(), "externally replaced content\n");
}

#[test]
fn old_server_reply_is_not_accepted_by_replacement_binding() {
    let mut e = editor("a\n");
    let old = arm(&mut e, 0, RequestKind::Hover, PositionEncoding::Utf8);
    e.lsp_state
        .bindings
        .get_mut(&old.stamp.document)
        .unwrap()
        .server = ServerId::new(8);
    hover(&mut e, old, "dead connection");
    assert!(e.lsp_state.hover_card.is_none());
}

/// A cpp binding at a custom root, mirroring arm().
fn arm_cpp(e: &mut Editor, id: u64, server_id: u64, root: &str) -> ReplyContext {
    let document = e.current();
    let revision = e.buf().revision();
    let server = ServerId::new(server_id);
    let path = e.buf().path.clone().unwrap();
    e.lsp_state.bindings.insert(
        document,
        state::Binding {
            server,
            revision,
            path,
            root: PathBuf::from(root),
            language: "cpp".into(),
            target: strop_core::workspace::Filesystem::Local,
        },
    );
    let stamp = RequestStamp {
        request: RequestId::new(id),
        server,
        document,
        revision,
    };
    e.lsp_state.navigation = Some(stamp);
    ReplyContext {
        stamp,
        encoding: PositionEncoding::Utf8,
        kind: RequestKind::Goto,
    }
}

fn cpp_editor() -> Editor {
    let mut buffer = Buffer::from_text("#include <vector.hpp>\n");
    buffer.path = Some(PathBuf::from("/proj/main.cpp"));
    Editor::new_in(buffer, PathBuf::from("/proj"))
}

fn insert_target(e: &mut Editor, path: &str, text: &str) -> strop_core::id::DocumentId {
    let mut buffer = Buffer::from_text(text);
    buffer.path = Some(PathBuf::from(path));
    e.world.docs.try_insert(Document::new(buffer)).unwrap()
}

fn at_origin() -> ServerPosition {
    ServerPosition {
        line: LineIndex::new(0),
        column: ServerColumn::new(0),
    }
}

/// window/showMessage reaches the modeline from its owning server;
/// a message for an unknown server is refused, not shown.
#[test]
fn server_message_reaches_the_modeline_from_its_owner() {
    let mut e = editor("a\n");
    e.fixture_path(Some(PathBuf::from("/workspace/origin.rs")));
    let server = ServerId::new(6);
    e.lsp_state.servers.push(LspServer {
        id: server,
        name: "pyright".into(),
        language: "python".into(),
        root: PathBuf::from("/workspace"),
        target: strop_core::workspace::Filesystem::Local,
        client: None,
        ready: true,
    });
    e.handle_lsp_event(LspEvent::ServerMessage {
        server,
        name: "pyright".into(),
        text: "stubPath is not a valid directory".into(),
    });
    assert_eq!(
        e.world.message,
        "lsp: pyright: stubPath is not a valid directory"
    );
    e.world.message = "later state".into();
    e.handle_lsp_event(LspEvent::ServerMessage {
        server: ServerId::new(99),
        name: "ghost".into(),
        text: "stale".into(),
    });
    assert_eq!(e.world.message, "later state");
}

#[test]
fn a_dropped_notification_is_said_for_its_owner_only() {
    let mut e = editor("a\n");
    let server = ServerId::new(6);
    e.lsp_state.servers.push(LspServer {
        id: server,
        name: "pyright".into(),
        language: "python".into(),
        root: PathBuf::from("/workspace"),
        target: strop_core::workspace::Filesystem::Local,
        client: None,
        ready: true,
    });
    e.handle_lsp_event(LspEvent::NotificationDropped {
        server,
        name: "pyright".into(),
        tokens: 2_000_000,
    });
    assert_eq!(
        e.world.message,
        "lsp: pyright: a notification too large to decode (over 512 MiB) was ignored"
    );
    e.world.message = "later state".into();
    e.handle_lsp_event(LspEvent::NotificationDropped {
        server: ServerId::new(99),
        name: "ghost".into(),
        tokens: 2_000_000,
    });
    assert_eq!(e.world.message, "later state");
}

#[test]
fn resolved_diag_round_trips_serde() {
    let diag = ResolvedDiag {
        line: LineIndex::new(2),
        col: ByteColumn::new(7),
        end_line: LineIndex::new(2),
        end_col: ByteColumn::new(11),
        severity: Severity::Warning,
        message: "unused".into(),
    };
    let bytes = serde_json::to_vec(&diag).unwrap();
    let back: ResolvedDiag = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(diag, back);
}

mod remote;

mod navigation;

mod diagnostics;
mod walk;

mod attachment;
mod project;

mod warm_up;

fn owned_server(e: &mut Editor, id: u64) -> ServerId {
    let server = ServerId::new(id);
    e.lsp_state.servers.push(LspServer {
        id: server,
        name: "pyright".into(),
        language: "python".into(),
        root: PathBuf::from("/workspace"),
        target: strop_core::workspace::Filesystem::Local,
        client: None,
        ready: true,
    });
    server
}

#[test]
fn a_server_crash_ends_every_ticket_it_still_owed_a_reply_for() {
    let mut e = editor("a\n");
    let context = arm(&mut e, 1, RequestKind::Hover, PositionEncoding::Utf16);
    let server = context.stamp.server;
    owned_server(&mut e, 7);
    let other = owned_server(&mut e, 8);
    let document = context.stamp.document;
    let stamped = [1, 2].map(|request| {
        e.lsp_track_request(
            state::ReplyKey::Stamp(server, RequestId::new(request)),
            Some(document),
        )
        .unwrap()
    });
    let workspace = e
        .lsp_track_request(state::ReplyKey::Workspace(server, 9), None)
        .unwrap();
    let elsewhere = e
        .lsp_track_request(state::ReplyKey::Workspace(other, 1), None)
        .unwrap();
    e.handle_lsp_event(LspEvent::Failed {
        server,
        name: "pyright".into(),
        hint: "crashed".into(),
    });
    for id in stamped.into_iter().chain([workspace]) {
        assert!(
            !e.scheduler.table.is_open(id),
            "ticket {id:?} outlived its server"
        );
    }
    assert!(
        e.scheduler.table.is_open(elsewhere),
        "another server's request is not this crash's to end"
    );
    // The reply the crash made impossible, arriving anyway, ends nothing twice.
    hover(&mut e, context, "late");
    assert!(e.scheduler.table.is_open(elsewhere));
}

/// The crash arrives the way a client's own sink delivers it: through the
/// scheduler's channel and the event lane, not by a direct call.
#[test]
fn a_crash_posted_by_the_clients_sink_ends_the_tickets_it_owed_a_reply_for() {
    use strop_host::lsp::EventSink;
    let mut e = editor("a\n");
    let (lane, events) = crate::editor::events::channel();
    e.connect_events(crate::editor::events::TestLane::arc(lane));
    let context = arm(&mut e, 1, RequestKind::Hover, PositionEncoding::Utf16);
    let server = context.stamp.server;
    owned_server(&mut e, 7);
    let id = e
        .lsp_track_request(
            state::ReplyKey::Stamp(server, RequestId::new(1)),
            Some(context.stamp.document),
        )
        .unwrap();
    let sink = super::events::ServerEvents::held();
    sink.release(e.scheduler.engine_sender());
    assert!(sink.post(LspEvent::Failed {
        server,
        name: "pyright".into(),
        hint: "crashed".into(),
    }));
    let event = loop {
        let event = events
            .recv_timeout(crate::editor::test_support::PATIENCE)
            .expect("the crash reaches the event lane");
        if matches!(
            &event,
            crate::editor::events::Event::Completion(crate::editor::events::Completion::Lsp(_))
        ) {
            break event;
        }
    };
    assert!(e.scheduler.table.is_open(id), "nothing ended it yet");
    e.handle_app_event(event);
    assert!(
        !e.scheduler.table.is_open(id),
        "the crash drained the ticket through the scheduler's channel"
    );
}

/// A client's shutdown and join is a ticket of its own: open until the
/// worker has joined it, ended once by the recorded outcome.
#[test]
fn a_retired_client_holds_a_ticket_until_it_is_joined() {
    use strop_lsp::registry::ServerSpec;
    let mut e = editor("a\n");
    let root = e.world.cwd.clone();
    let spec = ServerSpec {
        name: "rust-analyzer",
        command: "strop-test-no-such-lsp-server",
        args: &[],
        install_hint: None,
        init_options: None,
        project_executable: false,
    };
    let (tx, _rx) = std::sync::mpsc::channel();
    let client = std::sync::Arc::new(
        strop_host::lsp::Client::spawn(
            &spec,
            strop_lsp::Workspace::Local { root: root.clone() },
            tx,
            strop_host::lsp::local_command(
                &strop_host::cap::mint_host_caps().programs,
                &spec,
                &root,
            )
            .unwrap(),
            strop_host::cap::mint_host_caps().files,
        )
        .expect("the client fixture starts"),
    );
    let server = client.id();
    assert!(!e.async_pending());
    e.lsp_retire_client(server, client);
    assert!(e.async_pending(), "the retirement is pending work");
    let event = e
        .recv_io(crate::editor::test_support::PATIENCE)
        .expect("the join reports");
    assert!(matches!(
        event,
        crate::editor::io::IoEvent::LspRetired { .. }
    ));
    assert!(
        e.async_pending(),
        "the ticket outlives the join until its event is handled"
    );
    e.handle_io(event);
    assert!(!e.async_pending());
}

#[test]
fn a_document_close_ends_the_tickets_asked_of_it() {
    let mut e = editor("a\n");
    let context = arm(&mut e, 1, RequestKind::Hover, PositionEncoding::Utf16);
    let document = context.stamp.document;
    let id = e
        .lsp_track_request(
            state::ReplyKey::Stamp(context.stamp.server, context.stamp.request),
            Some(document),
        )
        .unwrap();
    e.lsp_close_document(document);
    assert!(!e.scheduler.table.is_open(id));
}

#[test]
fn quiescence_is_false_while_a_reply_is_outstanding() {
    let mut e = editor("a\n");
    let server = owned_server(&mut e, 7);
    assert!(!e.async_pending(), "nothing is owed before the request");
    let id = e
        .lsp_track_request(state::ReplyKey::Workspace(server, 3), None)
        .unwrap();
    assert!(
        e.async_pending(),
        "a request awaiting its reply is pending work"
    );
    e.handle_lsp_event(LspEvent::WorkspaceSymbols {
        server,
        encoding: PositionEncoding::Utf16,
        generation: 3,
        symbols: Vec::new(),
    });
    assert!(!e.scheduler.table.is_open(id));
    assert!(!e.async_pending(), "the reply settled it");
}

#[test]
fn shutdown_does_not_wait_for_a_reply_a_closed_server_will_never_send() {
    let mut e = editor("a\n");
    let server = owned_server(&mut e, 7);
    let id = e
        .lsp_track_request(state::ReplyKey::Workspace(server, 3), None)
        .unwrap();
    assert!(e.async_pending());
    e.finish_background_work();
    assert!(!e.scheduler.table.is_open(id));
    assert!(
        !e.async_pending(),
        "an outstanding language-server reply held shutdown open"
    );
}
