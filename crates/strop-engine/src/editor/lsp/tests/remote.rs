//! Remote endpoint, document and capability regressions.
use super::*;
use crate::editor::io::OpenDestination;

fn remote_doc(e: &mut Editor, uri: &str, text: &str) -> strop_core::id::DocumentId {
    let file = strop_core::workspace::RemoteFile::parse(uri).expect("canonical remote uri");
    e.world
        .docs
        .try_insert(Document::remote(
            strop_core::Buffer::from_text(text),
            crate::world::document::RemoteDocument {
                file,
                stamp: strop_core::remote::Stamp { size: 1, mtime: 1 },
                connection: None,
                return_to: None,
            },
        ))
        .unwrap()
}

fn remote_arm(
    e: &mut Editor,
    document: strop_core::id::DocumentId,
    endpoint: &strop_core::workspace::RemoteEndpoint,
    path: &std::path::Path,
) -> ReplyContext {
    let revision = e.world.docs.get(document).unwrap().buf().revision();
    let server = ServerId::new(11);
    e.lsp_state.bindings.insert(
        document,
        state::Binding {
            server,
            revision,
            path: path.to_path_buf(),
            root: PathBuf::from("/w/proj"),
            language: "rust".into(),
            target: strop_core::workspace::Filesystem::Remote(endpoint.clone()),
        },
    );
    let stamp = RequestStamp {
        request: RequestId::new(0),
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

/// The same remote path bytes must never collide with the local
/// diagnostics store: endpoints are part of the key.
#[test]
fn remote_diagnostics_never_alias_local_paths() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
    let mut e = editor("local twin\n");
    let path = Path::new("/w/proj/a file.rs");
    e.fixture_path(Some(path.to_owned()));
    let local = e.current();
    let remote = remote_doc(
        &mut e,
        "ssh://builder.example/w/proj/a%20file.rs",
        "remote twin\n",
    );
    let _local_arm = arm(&mut e, 0, RequestKind::Hover, PositionEncoding::Utf8);
    let context = remote_arm(&mut e, remote, &endpoint, path);
    e.handle_lsp_event(LspEvent::Diagnostics {
        context: strop_lsp::DiagnosticContext {
            server: context.stamp.server,
            document: context.stamp.document,
            revision: context.stamp.revision,
            encoding: PositionEncoding::Utf8,
            version: Some(WireVersion::new(1)),
        },
        doc: strop_core::workspace::ResourceLocation::remote(endpoint, path.to_owned()),
        diags: vec![
            Diag {
                line: LineIndex::new(0),
                col: ServerColumn::new(2),
                end_line: LineIndex::new(0),
                end_col: ServerColumn::new(4),
                severity: Severity::Error,
                message: "remote problem".into(),
            },
            Diag {
                line: LineIndex::new(0),
                col: ServerColumn::new(7),
                end_line: LineIndex::new(0),
                end_col: ServerColumn::new(8),
                severity: Severity::Warning,
                message: "remote warning".into(),
            },
        ],
    });
    assert_eq!(e.diag_counts(remote), (1, 1));
    assert_eq!(e.diag_counts(local), (0, 0));

    e.feed_text(" d");
    e.wait_picker();
    let item = e.picker().unwrap().picker.current().unwrap();
    assert_eq!(item.facts().text, "remote problem");
    assert_eq!(item.facts().path, path.to_str());
    assert_eq!(item.badge.as_deref(), Some("E"));
    e.prepare_view(crate::view::ViewGeometry {
        columns: 100,
        rows: 30,
    });
    let preview = crate::editor::paint_view::view(&e)
        .picker
        .unwrap()
        .preview
        .unwrap();
    assert_eq!(preview.authority.as_deref(), Some("ssh:builder.example"));
    assert_eq!(preview.path, "/w/proj/a file.rs");
    assert_eq!(preview.focus_line, Some(1));
    let crate::view::PreviewBody::Source { rope, .. } = preview.body else {
        panic!("expected the open remote document");
    };
    assert_eq!(rope, "remote twin\n");
    e.feed(Key::Enter);
    assert_eq!((e.current(), e.head()), (remote, 2));
    e.switch_to(local);
    e.feed_text("]q");
    assert_eq!((e.current(), e.head()), (remote, 7));
    assert_eq!(e.message(), "hit 2 of 2");
    e.switch_to(local);
    e.release_document(remote);
    let here = e.head();
    e.feed_text("[q");
    assert_eq!((e.current(), e.head()), (local, here));
    assert_eq!(e.message(), "first hit", "the closed endpoint has no seed");
    assert!(e.files.io.open.is_empty());
}

/// A goto on a remote server routes to the endpoint's file identity —
/// through the already-open remote document, never the analogous
/// local path.
/// A jump that lands on a LOCAL document never inherits a remote
/// binding — namespaces never cross (0049 §4.7).
#[test]
fn remote_navigation_context_never_binds_local_targets() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
    let mut e = editor("origin\n");
    e.fixture_path(Some(PathBuf::from("/w/proj/origin.rs")));
    let origin = e.current();
    let context = remote_arm(&mut e, origin, &endpoint, Path::new("/w/proj/origin.rs"));
    let mut buffer = Buffer::from_text("local\n");
    buffer.path = Some(PathBuf::from("/usr/include/twin.hpp"));
    let local = e.world.docs.try_insert(Document::new(buffer)).unwrap();
    e.switch_to(origin);
    e.finish_lsp_jump(
        local,
        ServerPosition {
            line: LineIndex::new(0),
            column: ServerColumn::new(0),
        },
        context,
        OpenDestination::Current,
    );
    assert!(
        !e.lsp_state.bindings.contains_key(&local),
        "a remote context never binds a local document"
    );
}

#[test]
fn remote_goto_routes_to_the_remote_target_not_local() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
    let mut e = editor("origin\n");
    e.fixture_path(Some(PathBuf::from("/w/proj/origin.rs")));
    let origin = e.current();
    let target = remote_doc(&mut e, "ssh://builder.example/w/proj/other.rs", "a😀z\n");
    e.switch_to(origin);
    let context = remote_arm(&mut e, origin, &endpoint, Path::new("/w/proj/origin.rs"));
    e.handle_lsp_event(LspEvent::GotoLocation {
        context,
        location: strop_lsp::ServerLocation {
            doc: strop_core::workspace::ResourceLocation::remote(
                endpoint,
                PathBuf::from("/w/proj/other.rs"),
            ),
            position: ServerPosition {
                line: LineIndex::new(0),
                column: ServerColumn::new(1),
            },
        },
    });
    // The already-open remote document was reused: no local open was
    // requested, and the switch landed on the remote target.
    assert_eq!(e.current(), target);
    assert_eq!(e.head(), 1);
}

/// Server columns on a remote jump resolve against the remote
/// document's rope with the negotiated encoding — same ownership as
/// local navigation.
#[test]
fn remote_goto_resolves_utf16_columns_against_the_remote_rope() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
    let mut e = editor("origin\n");
    e.fixture_path(Some(PathBuf::from("/w/proj/origin.rs")));
    let origin = e.current();
    let target = remote_doc(&mut e, "ssh://builder.example/w/proj/other.rs", "a😀z\n");
    e.switch_to(origin);
    let mut context = remote_arm(&mut e, origin, &endpoint, Path::new("/w/proj/origin.rs"));
    context.encoding = PositionEncoding::Utf16;
    e.finish_lsp_jump(
        target,
        ServerPosition {
            line: LineIndex::new(0),
            column: ServerColumn::new(3),
        },
        context,
        OpenDestination::Current,
    );
    assert_eq!(e.current(), target);
    assert_eq!(e.head(), 5, "utf16 column 3 is byte 5 (after the emoji)");
}

/// Closing the last document of a remote workspace retires its server
/// (0036): no orphan ssh client, no live placement.
#[test]
fn closing_the_last_remote_document_retires_its_server() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
    let mut e = editor("keepalive\n");
    e.fixture_path(Some(PathBuf::from("/w/keep.txt")));
    let remote = remote_doc(&mut e, "ssh://builder.example/w/proj/a.rs", "remote\n");
    remote_doc(
        &mut e,
        "ssh://builder.example/another-project/a.rs",
        "other workspace\n",
    );
    let ticket = issue_ticket(&mut e);
    e.lsp_state.attach.pending.insert(
        super::super::attach::AttachKey {
            target: strop_core::workspace::Filesystem::Remote(endpoint.clone()),
            language: "rust".into(),
            path: "/w/proj/a.rs".into(),
        },
        ticket,
    );
    e.handle_lsp_attach(AttachRecord {
        ticket,
        server: Some(ServerId::new(31)),
        language: "rust".into(),
        name: "rust-analyzer".into(),
        root: PathBuf::from("/w/proj"),
        target: strop_core::workspace::Filesystem::Remote(endpoint),
        outcome: AttachDecision::Attached,
        layers: Vec::new(),
    });
    assert_eq!(e.lsp_state.servers.len(), 1);
    let status = e.lsp_statuses().next().unwrap();
    assert_eq!(status.phase, LspPhase::Starting);
    assert_eq!(status.resource, PathBuf::from("/w/proj"));
    assert!(status.target.label().contains("builder.example"));
    // Another remote project on the same endpoint must not retain this server.
    e.lsp_close_document(remote);
    e.world.docs.remove(remote);
    e.lsp_retire_workspace_servers();
    assert!(
        e.lsp_state.servers.is_empty(),
        "the last owning remote workspace retires its server"
    );
    assert!(e.lsp_state.attach.attached.is_empty());
}

#[test]
fn split_location_preserves_endpoint_encoding_and_the_original_server() {
    let endpoint = strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
    let mut e = editor("local twin\n");
    e.fixture_path(Some(PathBuf::from("/elsewhere/other.rs")));
    let origin = remote_doc(&mut e, "ssh://builder.example/w/proj/origin.rs", "origin\n");
    let target = remote_doc(&mut e, "ssh://builder.example/elsewhere/other.rs", "a😀z\n");
    e.switch_to(origin);
    let mut context = remote_arm(&mut e, origin, &endpoint, Path::new("/w/proj/origin.rs"));
    let kind = strop_lsp::LocKind::References;
    context.kind = RequestKind::Locations(kind);
    context.encoding = PositionEncoding::Utf16;
    let location = |column| strop_lsp::ServerLocation {
        doc: strop_core::workspace::ResourceLocation::remote(
            endpoint.clone(),
            "/elsewhere/other.rs".into(),
        ),
        position: ServerPosition {
            line: LineIndex::new(0),
            column: ServerColumn::new(column),
        },
    };
    e.handle_lsp_event(LspEvent::Locations {
        context,
        kind,
        items: vec![location(3), location(0)],
        sources: Vec::new(),
    });
    e.wait_picker();
    e.feed(Key::Alt('s'));
    assert_eq!(e.panes().len(), 2, "{}", e.message());
    assert_eq!(e.panes()[0].doc, origin);
    assert_eq!((e.current(), e.head()), (target, 5));
    assert!(e.buf().readonly, "outside workspace");
    assert_eq!(
        e.lsp_state.jump_contexts[&target].server,
        context.stamp.server
    );
    e.feed(Key::CtrlO);
    assert_eq!(e.current(), origin);
    e.feed_text("]q");
    assert_eq!((e.current(), e.head()), (target, 0));
    assert_eq!(e.message(), "hit 2 of 2");
    e.feed_text("[q");
    assert_eq!((e.current(), e.head()), (target, 5));
    assert_eq!(e.panes().len(), 2);
    assert_eq!(e.panes()[0].doc, origin);
}
