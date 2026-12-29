//! Pure remote transport port (`RemotePort`) and lease boundary so
//! `strop-engine` never depends on `strop-remote` (`#1177`, RFC D2).
//!
//! This module only declares the traits and data carriers — it never
//! dispatches through `dyn RemotePort`, keeping `strop-core` effect-free.
use std::fmt;
use std::sync::Arc;

use crate::remote::{
    ExecHost, Expect, HostCandidate, HostEnumeration, HostSources, Mutation, RemoteAttrs,
    RemoteEntry, RemoteError, RemoteFailureKind, RemoteStage, Stamp,
};
use crate::worker::CancelToken;
use crate::workspace::{RemoteEndpoint, RemoteFile, RemoteLocation};
use crate::Buffer;

/// One active remote connection lease. Dropping the last clone lets the
/// owning transport retire its background session.
pub trait ConnectionLeasePort: fmt::Debug + Send + Sync {
    fn endpoint(&self) -> &RemoteEndpoint;
    fn is_connected(&self) -> bool;
}

/// Shared handle to an active remote connection lease.
pub type ConnectionLease = Arc<dyn ConnectionLeasePort>;

pub struct RemoteSnapshot {
    pub file: RemoteFile,
    pub buffer: Buffer,
    /// What the read observed; a save compares against it.
    pub stamp: Stamp,
    pub connection: ConnectionLease,
}

pub struct RemoteDirectorySnapshot {
    pub directory: RemoteFile,
    pub entries: Vec<RemoteEntry>,
    pub connection: ConnectionLease,
}

pub enum RemoteResource {
    File(Box<RemoteSnapshot>),
    Directory(RemoteDirectorySnapshot),
}

/// The pure port through which `strop-engine` reaches `strop-remote`.
/// Wired by `strop-server` at startup; without one, [`UnavailableRemote`]
/// refuses every network operation honestly.
pub trait RemotePort: Send + Sync {
    fn read(
        &self,
        location: &RemoteLocation,
        max: u64,
        token: &CancelToken,
    ) -> Result<RemoteSnapshot, RemoteError>;

    fn open(
        &self,
        location: &RemoteLocation,
        token: &CancelToken,
    ) -> Result<RemoteResource, RemoteError>;

    fn list(
        &self,
        location: &RemoteLocation,
        token: &CancelToken,
    ) -> Result<RemoteDirectorySnapshot, RemoteError>;

    fn list_connected(
        &self,
        directory: &RemoteFile,
        token: &CancelToken,
    ) -> Result<Vec<RemoteEntry>, RemoteError>;

    fn connect(
        &self,
        endpoint: &RemoteEndpoint,
        token: &CancelToken,
    ) -> Result<ConnectionLease, RemoteError>;

    fn save(
        &self,
        file: &RemoteFile,
        bytes: Vec<u8>,
        expect: Expect,
        token: &CancelToken,
    ) -> Result<Stamp, RemoteError>;

    fn observe(
        &self,
        file: &RemoteFile,
        token: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError>;

    fn mutate(
        &self,
        endpoint: &RemoteEndpoint,
        mutation: Mutation,
        token: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError>;

    fn host(&self, endpoint: &RemoteEndpoint, token: &CancelToken)
        -> Result<ExecHost, RemoteError>;

    fn connected_host(&self, endpoint: &RemoteEndpoint) -> Option<ExecHost>;

    fn disconnect(&self, endpoint: &RemoteEndpoint) -> Result<(), RemoteError>;

    fn disconnect_all(&self) -> Result<(), RemoteError>;

    fn connections(&self) -> Vec<RemoteEndpoint>;

    fn enumerate_hosts(&self, sources: &HostSources, history: &[HostCandidate]) -> HostEnumeration;
}

/// Shared handle to the wired remote transport port.
pub type RemoteClient = Arc<dyn RemotePort>;

/// A pure fallback port for editors started without a wired SSH transport.
#[derive(Debug, Default)]
pub struct UnavailableRemote;

fn unavailable() -> RemoteError {
    RemoteError::bare(
        RemoteStage::Session,
        RemoteFailureKind::NotConnected,
        "remote SSH transport is not installed",
    )
}

impl RemotePort for UnavailableRemote {
    fn read(
        &self,
        _: &RemoteLocation,
        _: u64,
        _: &CancelToken,
    ) -> Result<RemoteSnapshot, RemoteError> {
        Err(unavailable())
    }

    fn open(&self, _: &RemoteLocation, _: &CancelToken) -> Result<RemoteResource, RemoteError> {
        Err(unavailable())
    }

    fn list(
        &self,
        _: &RemoteLocation,
        _: &CancelToken,
    ) -> Result<RemoteDirectorySnapshot, RemoteError> {
        Err(unavailable())
    }

    fn list_connected(
        &self,
        _: &RemoteFile,
        _: &CancelToken,
    ) -> Result<Vec<RemoteEntry>, RemoteError> {
        Err(unavailable())
    }

    fn connect(&self, _: &RemoteEndpoint, _: &CancelToken) -> Result<ConnectionLease, RemoteError> {
        Err(unavailable())
    }

    fn save(
        &self,
        _: &RemoteFile,
        _: Vec<u8>,
        _: Expect,
        _: &CancelToken,
    ) -> Result<Stamp, RemoteError> {
        Err(unavailable())
    }

    fn observe(&self, _: &RemoteFile, _: &CancelToken) -> Result<Option<RemoteAttrs>, RemoteError> {
        Err(unavailable())
    }

    fn mutate(
        &self,
        _: &RemoteEndpoint,
        _: Mutation,
        _: &CancelToken,
    ) -> Result<Option<RemoteAttrs>, RemoteError> {
        Err(unavailable())
    }

    fn host(&self, _: &RemoteEndpoint, _: &CancelToken) -> Result<ExecHost, RemoteError> {
        Err(unavailable())
    }

    fn connected_host(&self, _: &RemoteEndpoint) -> Option<ExecHost> {
        None
    }

    fn disconnect(&self, _: &RemoteEndpoint) -> Result<(), RemoteError> {
        Ok(())
    }

    fn disconnect_all(&self) -> Result<(), RemoteError> {
        Ok(())
    }

    fn connections(&self) -> Vec<RemoteEndpoint> {
        Vec::new()
    }

    fn enumerate_hosts(&self, _: &HostSources, history: &[HostCandidate]) -> HostEnumeration {
        let mut admitted = Vec::new();
        for candidate in history {
            if candidate.admissible() {
                admitted.push(candidate.clone());
            }
        }
        HostEnumeration::from_parts(admitted, Vec::new(), 0, Vec::new())
    }
}

/// Construct a pure fallback [`RemoteClient`] with no network or filesystem access.
pub fn unavailable_client() -> RemoteClient {
    Arc::new(UnavailableRemote)
}
