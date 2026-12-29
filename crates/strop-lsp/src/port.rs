//! Pure LSP client and host ports (#500).
//!
//! `strop-lsp` owns the protocol model, event sink, and trait boundaries;
//! `strop-host::lsp` implements [`LspClient`] and [`LspHostPort`] against
//! local/remote language server processes and host config files, and
//! `strop-server` installs the host port on the editor at startup.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ropey::Rope;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::remote::ExecHost;
use strop_core::worker::CancelReason;

use crate::completion::{CompletionCall, CompletionSink, CompletionWake, PendingCompletion};
use crate::languages::{Languages, RemoteLayer};
use crate::protocol::{
    LspEvent, PendingRequest, RequestInput, RequestRefusal, RequestStamp, ServerId,
};
use crate::registry::{CommandStatus, ServerSpec};
use crate::target::Workspace;
use crate::ServerCaps;

/// A place for one client's events. A post fails only when the owner has gone
/// away, which is shutdown: the event has nobody to tell.
pub trait EventSink: Send + Sync + 'static {
    /// Whether the event was taken.
    fn post(&self, event: LspEvent) -> bool;
}

impl EventSink for std::sync::mpsc::Sender<LspEvent> {
    fn post(&self, event: LspEvent) -> bool {
        self.send(event).is_ok()
    }
}

/// A shared handle on an [`EventSink`], cloned into every task of a client.
#[derive(Clone)]
pub struct Events(Arc<dyn EventSink>);

impl Events {
    pub fn new(sink: impl EventSink) -> Self {
        Self(Arc::new(sink))
    }

    /// A handle on a sink its owner keeps hold of too.
    pub fn shared(sink: Arc<dyn EventSink>) -> Self {
        Self(sink)
    }
}

impl From<std::sync::mpsc::Sender<LspEvent>> for Events {
    fn from(tx: std::sync::mpsc::Sender<LspEvent>) -> Self {
        Self::new(tx)
    }
}

impl strop_core::shutdown::ShutdownSender<LspEvent> for Events {
    fn deliver(&self, event: LspEvent) -> bool {
        self.0.post(event)
    }
}

/// Live language server client transport boundary.
pub trait LspClient: Send + Sync {
    fn id(&self) -> ServerId;
    fn caps(&self) -> &ServerCaps;
    fn workspace(&self) -> &Workspace;

    fn did_open(
        &self,
        document: DocumentId,
        revision: BufferRevision,
        path: &Path,
        language_id: &str,
        text: Rope,
    ) -> bool;

    fn did_change(
        &self,
        document: DocumentId,
        revision: BufferRevision,
        path: &Path,
        text: Rope,
    ) -> bool;

    fn did_close(&self, document: DocumentId, path: &Path);

    fn did_rename_files(&self, files: Vec<(PathBuf, PathBuf)>);

    fn prepare_request(&self, input: RequestInput) -> Result<PendingRequest, RequestRefusal>;

    fn launch_request(&self, request: PendingRequest);

    fn workspace_symbols(&self, generation: u64, query: &str) -> Result<(), RequestRefusal>;

    fn will_rename_files(
        &self,
        input: RequestInput,
        files: Vec<(PathBuf, PathBuf)>,
    ) -> Result<RequestStamp, RequestRefusal>;

    fn wake_completion_when_available(&self, wake: &CompletionWake);

    fn prepare_completion(
        &self,
        input: RequestInput,
        call: CompletionCall,
    ) -> Result<PendingCompletion, RequestRefusal>;

    fn launch_completion(
        &self,
        pending: PendingCompletion,
        observer: &CompletionSink,
    ) -> Result<(), RequestRefusal>;

    fn cancel_completion(&self, stamp: RequestStamp, reason: CancelReason);

    /// Answer a server-initiated `workspace/applyEdit` request (#74) with the
    /// user's real review decision (`applied: true` on commit, `false` on discard/refusal).
    fn reply_apply_edit(&self, _request_id: u64, _applied: bool, _failure_reason: Option<String>) {}

    fn shutdown(&self);

    fn wait(&self, timeout: Duration);
}

/// A pinned local project directory verified by descriptor identity (`openat2`).
pub trait PinnedProject: Send {
    fn project(&self) -> &Path;
    fn identity(&self) -> (u64, u64);
    fn probe_root(&self) -> PathBuf;
    fn spawn(
        self: Box<Self>,
        spec: &ServerSpec<'_>,
        workspace: Workspace,
        events: Events,
        launch_check: Box<dyn FnOnce() -> io::Result<()> + Send>,
    ) -> Result<Arc<dyn LspClient>, String>;
}

/// Outcome of resolving a discovered local workspace member against host directories.
pub struct ResolvedLocalMember {
    pub languages: Languages,
    pub root: PathBuf,
    pub pin: Box<dyn PinnedProject>,
}

/// Host port for LSP configuration discovery, executability probing, and spawning.
pub trait LspHostPort: Send + Sync {
    /// Whether a real host adapter is installed (`false` on `UnavailableLspHost`).
    fn is_available(&self) -> bool {
        true
    }

    fn xdg_path(&self) -> Option<PathBuf>;

    fn project_path(&self, directory: &Path) -> Option<PathBuf>;

    fn load_local_languages(&self, xdg: Option<&Path>, directory: &Path) -> Languages;

    fn load_remote_languages(
        &self,
        xdg: Option<&Path>,
        project: Option<RemoteLayer<'_>>,
    ) -> Languages;

    fn workspace_root(&self, directory: &Path, cwd: &Path) -> PathBuf;

    fn command_status(
        &self,
        spec: &ServerSpec<'_>,
        root: &Path,
        path: Option<&OsStr>,
    ) -> CommandStatus;

    #[allow(clippy::too_many_arguments)]
    fn resolve_member(
        &self,
        workspace: &Path,
        project_root: &Path,
        target: &Path,
        directory: &Path,
        warm: bool,
        xdg: Option<&Path>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<ResolvedLocalMember>;

    fn spawn_local(
        &self,
        spec: &ServerSpec<'_>,
        workspace: Workspace,
        events: Events,
        root: &Path,
    ) -> Result<Arc<dyn LspClient>, String>;

    fn spawn_remote(
        &self,
        spec: &ServerSpec<'_>,
        workspace: Workspace,
        events: Events,
        host: &ExecHost,
        root: &Path,
    ) -> Result<Arc<dyn LspClient>, String>;
}

/// Default LSP host port when no host adapter is installed.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableLspHost;

impl LspHostPort for UnavailableLspHost {
    fn is_available(&self) -> bool {
        false
    }

    fn xdg_path(&self) -> Option<PathBuf> {
        None
    }

    fn project_path(&self, _directory: &Path) -> Option<PathBuf> {
        None
    }

    fn load_local_languages(&self, _xdg: Option<&Path>, _directory: &Path) -> Languages {
        Languages::default()
    }

    fn load_remote_languages(
        &self,
        _xdg: Option<&Path>,
        project: Option<RemoteLayer<'_>>,
    ) -> Languages {
        Languages::load_remote_layers(None, project)
    }

    fn workspace_root(&self, directory: &Path, cwd: &Path) -> PathBuf {
        if directory.is_absolute() {
            directory.to_path_buf()
        } else {
            cwd.join(directory)
        }
    }

    fn command_status(
        &self,
        _spec: &ServerSpec<'_>,
        _root: &Path,
        _path: Option<&OsStr>,
    ) -> CommandStatus {
        CommandStatus::Unrunnable("no LSP host port installed")
    }

    fn resolve_member(
        &self,
        _workspace: &Path,
        _project_root: &Path,
        _target: &Path,
        _directory: &Path,
        _warm: bool,
        _xdg: Option<&Path>,
        _cancelled: &dyn Fn() -> bool,
    ) -> io::Result<ResolvedLocalMember> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no LSP host port installed",
        ))
    }

    fn spawn_local(
        &self,
        _spec: &ServerSpec<'_>,
        _workspace: Workspace,
        _events: Events,
        _root: &Path,
    ) -> Result<Arc<dyn LspClient>, String> {
        Err("no LSP host port installed".into())
    }

    fn spawn_remote(
        &self,
        _spec: &ServerSpec<'_>,
        _workspace: Workspace,
        _events: Events,
        _host: &ExecHost,
        _root: &Path,
    ) -> Result<Arc<dyn LspClient>, String> {
        Err("no LSP host port installed".into())
    }
}
