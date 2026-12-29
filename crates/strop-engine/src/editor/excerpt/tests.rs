//! Unit tests for server-initiated LSP `workspace/applyEdit` (`EXCERPT-3`, `#74`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use strop_core::frontend_input::Key;
use strop_core::id::{BufferRevision, DocumentId, LineIndex};
use strop_core::worker::CancelReason;
use strop_core::workspace::{Filesystem, ResourceLocation};
use strop_core::Buffer;
use strop_lsp::completion::{CompletionCall, CompletionSink, CompletionWake, PendingCompletion};
use strop_lsp::port::LspClient;
use strop_lsp::protocol::{
    LspEvent, PendingRequest, RequestInput, RequestRefusal, RequestStamp, ServerColumn, ServerEdit,
    ServerPosition,
};
use strop_lsp::target::Workspace;
use strop_lsp::{PositionEncoding, ServerCaps, ServerId};

use super::super::Editor;

type ApplyEditReply = (u64, bool, Option<String>);

struct RecordingLspClient {
    server: ServerId,
    caps: ServerCaps,
    workspace: Workspace,
    replies: Arc<Mutex<Vec<ApplyEditReply>>>,
}

impl RecordingLspClient {
    fn new(server: ServerId, root: PathBuf) -> Self {
        Self {
            server,
            caps: ServerCaps::default(),
            workspace: Workspace::Local { root },
            replies: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl LspClient for RecordingLspClient {
    fn id(&self) -> ServerId {
        self.server
    }
    fn caps(&self) -> &ServerCaps {
        &self.caps
    }
    fn workspace(&self) -> &Workspace {
        &self.workspace
    }
    fn did_open(
        &self,
        _: DocumentId,
        _: BufferRevision,
        _: &Path,
        _: &str,
        _: ropey::Rope,
    ) -> bool {
        true
    }
    fn did_change(&self, _: DocumentId, _: BufferRevision, _: &Path, _: ropey::Rope) -> bool {
        true
    }
    fn did_close(&self, _: DocumentId, _: &Path) {}
    fn did_rename_files(&self, _: Vec<(PathBuf, PathBuf)>) {}
    fn prepare_request(&self, _: RequestInput) -> Result<PendingRequest, RequestRefusal> {
        Err(RequestRefusal::Unsupported)
    }
    fn launch_request(&self, _: PendingRequest) {}
    fn workspace_symbols(&self, _: u64, _: &str) -> Result<(), RequestRefusal> {
        Err(RequestRefusal::Unsupported)
    }
    fn will_rename_files(
        &self,
        _: RequestInput,
        _: Vec<(PathBuf, PathBuf)>,
    ) -> Result<RequestStamp, RequestRefusal> {
        Err(RequestRefusal::Unsupported)
    }
    fn wake_completion_when_available(&self, _: &CompletionWake) {}
    fn prepare_completion(
        &self,
        _: RequestInput,
        _: CompletionCall,
    ) -> Result<PendingCompletion, RequestRefusal> {
        Err(RequestRefusal::Unsupported)
    }
    fn launch_completion(
        &self,
        _: PendingCompletion,
        _: &CompletionSink,
    ) -> Result<(), RequestRefusal> {
        Err(RequestRefusal::Unsupported)
    }
    fn cancel_completion(&self, _: RequestStamp, _: CancelReason) {}
    fn reply_apply_edit(&self, request_id: u64, applied: bool, failure_reason: Option<String>) {
        self.replies
            .lock()
            .unwrap()
            .push((request_id, applied, failure_reason));
    }
    fn shutdown(&self) {}
    fn wait(&self, _: Duration) {}
}

/// EXCERPT-3 + #74: server-initiated LSP `workspace/applyEdit` opens ONE
/// `ExcerptSet` review buffer and replies with the user's real decision:
/// `:w` applies and replies `applied: true`, while `q` discards with zero
/// writes and replies `applied: false`.
#[test]
fn server_apply_edit_routes_through_excerpt_set_and_replies_honestly() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("lib.rs");
    std::fs::write(&target, "pub fn old() {}\n").unwrap();

    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_owned());
    editor.open_fixture(&target).unwrap();
    let doc = editor.current();

    let server = ServerId::allocate();
    let recorder = Arc::new(RecordingLspClient::new(server, dir.path().to_owned()));
    editor
        .lsp_state
        .servers
        .push(crate::reducers::lsp::LspServer {
            id: server,
            name: "test-lsp".into(),
            language: "rust".into(),
            root: dir.path().to_owned(),
            target: Filesystem::Local,
            client: Some(recorder.clone()),
            ready: true,
        });

    let make_event = |request_id: u64, replacement: &str| LspEvent::ServerApplyEdit {
        server,
        request_id,
        encoding: PositionEncoding::Utf8,
        label: Some("rename old -> fresh".into()),
        edits: vec![(
            ResourceLocation::local(target.clone()),
            vec![ServerEdit {
                start: ServerPosition {
                    line: LineIndex::new(0),
                    column: ServerColumn::new(7),
                },
                end: ServerPosition {
                    line: LineIndex::new(0),
                    column: ServerColumn::new(10),
                },
                new_text: replacement.into(),
            }],
        )],
    };

    // 1. User discards with `q` -> applied: false, file untouched.
    editor.handle_lsp_event(make_event(11, "fresh"));
    assert!(editor
        .buf()
        .text()
        .to_string()
        .contains("pub fn fresh() {}"));
    editor.feed(Key::Char('q'));
    assert_eq!(
        editor.doc(doc).buf().text().to_string(),
        "pub fn old() {}\n"
    );
    {
        let replies = recorder.replies.lock().unwrap();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].0, 11);
        assert!(!replies[0].1);
        assert!(replies[0].2.is_some());
    }

    // 2. User accepts with `:w` -> applied: true, file updated on buffer & disk.
    editor.handle_lsp_event(make_event(12, "fresh"));
    editor.feed_text(":w<cr>");
    assert_eq!(
        editor.doc(doc).buf().text().to_string(),
        "pub fn fresh() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "pub fn fresh() {}\n"
    );
    {
        let replies = recorder.replies.lock().unwrap();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[1], (12, true, None));
    }
}
