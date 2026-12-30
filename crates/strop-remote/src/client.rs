//! Requests to the per-endpoint actor, made from jobs (never from input or
//! render). Cloning a client or lease never connects; every accepted
//! request retains its own lease.
use crate::exec::{ExecHost, ExecHostExt};
use crate::pool::{EndpointHandle, Job, Registry, Reply, Request, SessionState};
use crate::{Expect, Mutation, RemoteAttrs, RemoteError, RemoteFailureKind, RemoteStage, Stamp};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use strop_core::remote::{ConnectionLeasePort, RemotePort};
pub use strop_core::remote::{
    PermissionBitsError, RemoteDirectorySnapshot, RemoteEntry, RemoteEntryKind, RemotePermissions,
    RemoteResource, RemoteSnapshot,
};
use strop_core::worker::CancelToken;
use strop_core::workspace::{RemoteEndpoint, RemoteFile, RemoteLocation};
use strop_host::cap::HostCaps;

const CANCEL_POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub struct ConnectionLease {
    pub(crate) inner: Arc<EndpointHandle>,
}
impl ConnectionLease {
    pub fn endpoint(&self) -> &RemoteEndpoint {
        self.inner.endpoint()
    }
    pub fn is_connected(&self) -> bool {
        !self.inner.stop_signal().signalled() && self.inner.status() == SessionState::Connected
    }
}

impl ConnectionLeasePort for ConnectionLease {
    fn endpoint(&self) -> &RemoteEndpoint {
        self.endpoint()
    }
    fn is_connected(&self) -> bool {
        self.is_connected()
    }
}

#[derive(Clone)]
pub struct RemoteClient {
    registry: Arc<Registry>,
}
impl RemoteClient {
    /// Control sockets live in `$XDG_RUNTIME_DIR/strop-ssh` when a socket
    /// path there fits `sun_path`, else in a per-user directory under the
    /// system temporary directory (`/tmp` when that is long too); the
    /// directory is created private and refused when it is not.
    pub fn new(runtime_dir: Option<&std::path::Path>, caps: &HostCaps) -> Self {
        let user = format!("strop-ssh-{}", rustix::process::geteuid().as_raw());
        let control = runtime_dir
            .map(|dir| dir.join("strop-ssh"))
            .into_iter()
            .chain([
                std::env::temp_dir().join(&user),
                std::path::Path::new("/tmp").join(&user),
            ])
            .find(|dir| crate::exec::fits_socket_path(dir))
            .unwrap_or_else(|| std::path::Path::new("/tmp").join(user));
        Self::with_control_dir(control, caps)
    }

    pub fn with_control_dir(control: std::path::PathBuf, caps: &HostCaps) -> Self {
        Self {
            registry: Arc::new(Registry::new(caps.clone(), control)),
        }
    }

    /// Expose this client behind `strop-core`'s pure [`RemotePort`] boundary.
    pub fn into_port(self) -> strop_core::remote::RemoteClient {
        Arc::new(self)
    }

    /// A whole text file of at most `max` bytes.
    pub fn read(
        &self,
        location: &RemoteLocation,
        max: u64,
        token: &CancelToken,
    ) -> Result<RemoteSnapshot, RemoteError> {
        match self.request(
            location.endpoint(),
            Request::Read {
                location: location.clone(),
                max,
            },
            token,
            false,
        )? {
            Reply::Snapshot(snapshot) => Ok(*snapshot),
            _ => Err(wrong_reply()),
        }
    }
    pub fn open(
        &self,
        location: &RemoteLocation,
        token: &CancelToken,
    ) -> Result<RemoteResource, RemoteError> {
        match self.request(
            location.endpoint(),
            Request::Open {
                location: location.clone(),
            },
            token,
            false,
        )? {
            Reply::Snapshot(snapshot) => Ok(RemoteResource::File(snapshot)),
            Reply::Directory(snapshot) => Ok(RemoteResource::Directory(snapshot)),
            _ => Err(wrong_reply()),
        }
    }
    pub fn list(
        &self,
        location: &RemoteLocation,
        token: &CancelToken,
    ) -> Result<RemoteDirectorySnapshot, RemoteError> {
        match self.request(
            location.endpoint(),
            Request::List {
                location: location.clone(),
            },
            token,
            false,
        )? {
            Reply::Directory(snapshot) => Ok(snapshot),
            _ => Err(wrong_reply()),
        }
    }
    /// Completion never creates an actor or authenticates. The actor checks the
    /// same policy again when dequeuing, since the observed connection may die.
    pub fn list_connected(
        &self,
        directory: &RemoteFile,
        token: &CancelToken,
    ) -> Result<Vec<RemoteEntry>, RemoteError> {
        match self.request(
            directory.endpoint(),
            Request::ListConnected {
                directory: directory.clone(),
            },
            token,
            true,
        )? {
            Reply::Entries(entries) => Ok(entries),
            _ => Err(wrong_reply()),
        }
    }
    pub fn connect(
        &self,
        endpoint: &RemoteEndpoint,
        token: &CancelToken,
    ) -> Result<ConnectionLease, RemoteError> {
        match self.request(endpoint, Request::Connect, token, false)? {
            Reply::Lease(lease) => Ok(lease),
            _ => Err(wrong_reply()),
        }
    }
    /// Save `bytes` to `file` under `expect`; the new stamp is what the
    /// next save compares against.
    pub fn save(
        &self,
        file: &RemoteFile,
        bytes: Vec<u8>,
        expect: Expect,
        token: &CancelToken,
    ) -> Result<Stamp, RemoteError> {
        match self.request(
            file.endpoint(),
            Request::Save {
                file: file.clone(),
                bytes,
                expect,
            },
            token,
            false,
        )? {
            Reply::Saved(stamp) => Ok(stamp),
            _ => Err(wrong_reply()),
        }
    }
    /// What is at `file` (not following a final symlink), `None` when
    /// nothing is.
    pub fn observe(
        &self,
        file: &RemoteFile,
        token: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError> {
        match self.request(
            file.endpoint(),
            Request::Observe { file: file.clone() },
            token,
            false,
        )? {
            Reply::Observed(attrs) => Ok(attrs),
            _ => Err(wrong_reply()),
        }
    }
    /// One file-management operation on `endpoint`'s host; it never
    /// replaces an existing name. The result is what the touched name
    /// holds afterwards (`None` after a removal).
    pub fn mutate(
        &self,
        endpoint: &RemoteEndpoint,
        mutation: Mutation,
        token: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError> {
        match self.request(
            endpoint,
            Request::Mutate {
                endpoint: endpoint.clone(),
                mutation,
            },
            token,
            false,
        )? {
            Reply::Observed(attrs) => Ok(attrs),
            _ => Err(wrong_reply()),
        }
    }
    /// The endpoint's authenticated master for exec, connecting first
    /// when there is none: `rg`, `git`, language servers and terminals
    /// run as channels on it.
    pub fn host(
        &self,
        endpoint: &RemoteEndpoint,
        token: &CancelToken,
    ) -> Result<ExecHost, RemoteError> {
        let lease = self.connect(endpoint, token)?;
        lease.inner.host().ok_or_else(|| {
            RemoteError::bare(
                RemoteStage::Session,
                RemoteFailureKind::NotConnected,
                "the session has no ssh master to run commands on",
            )
            .remote(&endpoint.to_string())
        })
    }
    /// The endpoint's master when its session is connected right now: a
    /// registry lookup, no I/O, so it may run on the input path.
    pub fn connected_host(&self, endpoint: &RemoteEndpoint) -> Option<ExecHost> {
        self.registry
            .connected_handle(endpoint)
            .and_then(|handle| handle.host())
    }
    /// Stop the endpoint's session and its master, waiting for both.
    pub fn disconnect(&self, endpoint: &RemoteEndpoint) -> Result<(), RemoteError> {
        match self.registry.remove(endpoint) {
            Some(handle) => retire(&handle, self.registry.caps()),
            None => Ok(()),
        }
    }
    pub fn disconnect_all(&self) -> Result<(), RemoteError> {
        let handles = self.registry.clear();
        let mut failure = None;
        for handle in handles {
            if let Err(error) = retire(&handle, self.registry.caps()) {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
    /// Observational metadata, not a promise that the next request will succeed.
    pub fn connections(&self) -> Vec<RemoteEndpoint> {
        self.registry.connected()
    }

    fn request(
        &self,
        endpoint: &RemoteEndpoint,
        request: Request,
        cancel: &CancelToken,
        connected_only: bool,
    ) -> Result<Reply, RemoteError> {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let inner = if connected_only {
            self.registry.connected_handle(endpoint).ok_or_else(|| {
                RemoteError::bare(
                    RemoteStage::Session,
                    RemoteFailureKind::NotConnected,
                    "completion requires an existing authenticated connection",
                )
            })?
        } else {
            self.registry.acquire(endpoint)?
        };
        let (reply, receiver) = mpsc::channel();
        let job = Job {
            lease: ConnectionLease {
                inner: inner.clone(),
            },
            request,
            cancel: cancel.clone(),
            reply,
        };
        inner.jobs().try_send(job).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => RemoteError::bare(
                RemoteStage::Session,
                RemoteFailureKind::QueueFull,
                "remote session queue is full",
            ),
            mpsc::TrySendError::Disconnected(_) => stopped(),
        })?;
        loop {
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            if inner.stop_signal().signalled() {
                return Err(stopped());
            }
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(stopped()),
            }
        }
    }
}
/// Wait for the actor's cleanup, then stop the master: channels still
/// on it (a terminal, a language server) end with it.
fn retire(handle: &EndpointHandle, caps: &HostCaps) -> Result<(), RemoteError> {
    let stopped = handle.wait_stopped();
    if let Some(host) = handle.host() {
        if host.is_connected(caps) {
            host.disconnect(caps).map_err(|error| {
                RemoteError::bare(
                    RemoteStage::Teardown,
                    RemoteFailureKind::Io,
                    error.to_string(),
                )
            })?;
        }
    }
    stopped
}
fn cancelled() -> RemoteError {
    RemoteError::bare(
        RemoteStage::Session,
        RemoteFailureKind::Cancelled,
        "remote request cancelled",
    )
}
fn stopped() -> RemoteError {
    RemoteError::bare(
        RemoteStage::Session,
        RemoteFailureKind::Stopped,
        "remote session stopped before delivering a result",
    )
}
fn wrong_reply() -> RemoteError {
    RemoteError::bare(
        RemoteStage::Session,
        RemoteFailureKind::Protocol,
        "session reply does not match the accepted request",
    )
}

impl RemotePort for RemoteClient {
    fn read(
        &self,
        location: &RemoteLocation,
        max: u64,
        token: &CancelToken,
    ) -> Result<RemoteSnapshot, RemoteError> {
        RemoteClient::read(self, location, max, token)
    }

    fn open(
        &self,
        location: &RemoteLocation,
        token: &CancelToken,
    ) -> Result<RemoteResource, RemoteError> {
        RemoteClient::open(self, location, token)
    }

    fn list(
        &self,
        location: &RemoteLocation,
        token: &CancelToken,
    ) -> Result<RemoteDirectorySnapshot, RemoteError> {
        RemoteClient::list(self, location, token)
    }

    fn list_connected(
        &self,
        directory: &RemoteFile,
        token: &CancelToken,
    ) -> Result<Vec<RemoteEntry>, RemoteError> {
        RemoteClient::list_connected(self, directory, token)
    }

    fn connect(
        &self,
        endpoint: &RemoteEndpoint,
        token: &CancelToken,
    ) -> Result<strop_core::remote::ConnectionLease, RemoteError> {
        RemoteClient::connect(self, endpoint, token).map(|lease| Arc::new(lease) as _)
    }

    fn save(
        &self,
        file: &RemoteFile,
        bytes: Vec<u8>,
        expect: Expect,
        token: &CancelToken,
    ) -> Result<Stamp, RemoteError> {
        RemoteClient::save(self, file, bytes, expect, token)
    }

    fn observe(
        &self,
        file: &RemoteFile,
        token: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError> {
        RemoteClient::observe(self, file, token)
    }

    fn mutate(
        &self,
        endpoint: &RemoteEndpoint,
        mutation: Mutation,
        token: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError> {
        RemoteClient::mutate(self, endpoint, mutation, token)
    }

    fn host(
        &self,
        endpoint: &RemoteEndpoint,
        token: &CancelToken,
    ) -> Result<ExecHost, RemoteError> {
        RemoteClient::host(self, endpoint, token)
    }

    fn connected_host(&self, endpoint: &RemoteEndpoint) -> Option<ExecHost> {
        RemoteClient::connected_host(self, endpoint)
    }

    fn disconnect(&self, endpoint: &RemoteEndpoint) -> Result<(), RemoteError> {
        RemoteClient::disconnect(self, endpoint)
    }

    fn disconnect_all(&self) -> Result<(), RemoteError> {
        RemoteClient::disconnect_all(self)
    }

    fn connections(&self) -> Vec<RemoteEndpoint> {
        RemoteClient::connections(self)
    }

    fn enumerate_hosts(
        &self,
        sources: &crate::HostSources,
        history: &[crate::HostCandidate],
    ) -> crate::HostEnumeration {
        crate::enumerate_hosts(self.registry.caps().files, sources, history)
    }
}
