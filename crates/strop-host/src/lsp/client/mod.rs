//! The LSP connection handle, spawn/initialize, synchronized document
//! lifecycle, ordered wire queue and wire helpers.
use async_lsp::lsp_types::Url;
use async_lsp::ServerSocket;
use std::path::Path;
use strop_lsp::protocol::ServerId;
use strop_lsp::target::Workspace;
use strop_lsp::ServerCaps;

mod api;
mod completion;
mod events;
mod frame_limits;
mod outbound;
mod process;
mod queue;
mod spawn;
mod symbols;
mod sync;
#[cfg(test)]
mod tests;

mod trace_io;
mod wire;

pub use events::{EventSink, Events};
pub use frame_limits::{
    structure_tokens, DECODE_BYTES_PER_TOKEN, MAX_DECODE_BYTES, MAX_DECODE_TOKENS,
};
pub use spawn::SpawnError;

/// Pending server-initiated `workspace/applyEdit` reply channels (`#74`).
pub(super) type ApplyEditReplies = Arc<
    parking_lot::Mutex<
        std::collections::HashMap<
            u64,
            tokio::sync::oneshot::Sender<async_lsp::lsp_types::ApplyWorkspaceEditResponse>,
        >,
    >,
>;

use std::sync::Arc;

/// Clones share one connection, its wire queue and runtime thread.
/// Shutdown is idempotent; wait joins once, never underneath another
/// handle's shutdown path.
#[derive(Clone)]
pub struct Client {
    id: ServerId,
    next_request: std::sync::Arc<std::sync::atomic::AtomicU64>,
    sync: std::sync::Arc<parking_lot::Mutex<sync::SyncState>>,
    socket: ServerSocket,
    handle: tokio::runtime::Handle,
    tx: Events,
    /// Where this server runs and which filesystem its paths name:
    /// local disk or one remote endpoint (0036 RW8).
    workspace: Workspace,
    caps: ServerCaps,
    /// A server exit after shutdown is not a crash.
    quitting: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Joined on shutdown: dropping the socket while this lives can panic
    /// inside async-lsp ("Sender is alive").
    thread: std::sync::Arc<std::sync::Mutex<Option<std::thread::JoinHandle<()>>>>,
    /// The ordered wire queue (R6): admission order == wire order.
    queue: queue::WireTx,
    completion: std::sync::Arc<completion::CompletionClient>,
    stop: std::sync::Arc<ServiceStop>,
    tasks: std::sync::Arc<TaskSupervisor>,
    apply_edit_replies: ApplyEditReplies,
}

/// Structured supervisor for LSP async tasks: prunes completed tasks on
/// spawn and aborts in-flight tasks on client shutdown/drop (TAU-A020).
pub(super) struct TaskSupervisor(parking_lot::Mutex<tokio::task::JoinSet<()>>);

impl TaskSupervisor {
    pub(super) fn new() -> Self {
        Self(parking_lot::Mutex::new(tokio::task::JoinSet::new()))
    }

    pub(super) fn spawn<F>(&self, handle: &tokio::runtime::Handle, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = self.0.lock();
        while tasks.try_join_next().is_some() {}
        tasks.spawn_on(fut, handle);
    }

    pub(super) fn abort_all(&self) {
        self.0.lock().abort_all();
    }
}

struct ServiceStop {
    signal: parking_lot::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    tasks: std::sync::Arc<TaskSupervisor>,
}
impl ServiceStop {
    fn new(
        signal: tokio::sync::oneshot::Sender<()>,
        tasks: std::sync::Arc<TaskSupervisor>,
    ) -> Self {
        Self {
            signal: parking_lot::Mutex::new(Some(signal)),
            tasks,
        }
    }

    fn halt(&self) {
        self.tasks.abort_all();
        if let Some(signal) = self.signal.lock().take() {
            // a closed receiver means the service has already stopped
            strop_core::shutdown::send_once_or_shutdown(|()| signal.send(()), ());
        }
    }
}
impl Drop for ServiceStop {
    fn drop(&mut self) {
        self.halt();
    }
}

/// clangd's proprietary extension, absent from lsp-types.
enum SwitchSourceHeader {}
impl async_lsp::lsp_types::request::Request for SwitchSourceHeader {
    type Params = async_lsp::lsp_types::TextDocumentIdentifier;
    type Result = Option<async_lsp::lsp_types::Url>;
    const METHOD: &'static str = "textDocument/switchSourceHeader";
}

impl Client {
    /// The negotiated capabilities (shared slot; unknown-is-no rules live
    /// on ServerCaps).
    pub fn caps(&self) -> &ServerCaps {
        &self.caps
    }

    pub fn id(&self) -> ServerId {
        self.id
    }

    /// Answer a server-initiated `workspace/applyEdit` request (`#74`).
    pub fn reply_apply_edit(&self, request_id: u64, applied: bool, failure_reason: Option<String>) {
        if let Some(tx) = self.apply_edit_replies.lock().remove(&request_id) {
            let _ = tx.send(async_lsp::lsp_types::ApplyWorkspaceEditResponse {
                applied,
                failure_reason,
                failed_change: None,
            });
        }
    }

    /// The LSP exit sequence: shutdown request, then exit notification.
    pub fn shutdown(&self) {
        if self
            .quitting
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        let sock = self.socket.clone();
        let stop = self.stop.clone();
        self.tasks.spawn(&self.handle, async move {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                sock.request::<async_lsp::lsp_types::request::Shutdown>(()),
            )
            .await;
            let _ = sock.notify::<async_lsp::lsp_types::notification::Exit>(());
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            stop.halt();
        });
    }

    /// Join once after shutdown. A timeout stops the mainloop; the client
    /// thread then closes the server's stdin, waits its grace and kills it.
    pub fn wait(&self, timeout: std::time::Duration) {
        let handle = match self.thread.lock() {
            Ok(mut slot) => slot.take(),
            Err(_) => None,
        };
        let Some(handle) = handle else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            // a panic is recorded as a trace `Panic` event at the join
            crate::shutdown::join_reporting("lsp-client", handle).ok();
            strop_core::shutdown::send_or_shutdown(&tx, ());
        });
        crate::shutdown::supervise("lsp-client-wait", waiter);
        if rx.recv_timeout(timeout).is_err() {
            self.stop.halt();
        }
    }

    fn uri(&self, path: &Path) -> Option<Url> {
        self.workspace.uri(path)
    }

    /// Where this server runs: local root or remote endpoint+root.
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }
}
