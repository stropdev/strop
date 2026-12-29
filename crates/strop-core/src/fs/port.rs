//! Pure local filesystem, watcher, and private-state persistence port (#500).
//!
//! `strop-core` defines the data and trait boundaries; `strop-host::fs` implements
//! them against the OS filesystem, inotify watcher, and atomic private state staging,
//! and `strop-server` installs them on the editor at startup.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::fs::batch::PreparedBatch;
use crate::fs::notify::{Event, NotifyConfig, Subscription};
use crate::fs::{Limits, Read};
use crate::worker::CancelToken;
use crate::workspace::operation::{
    FsFailure, FsFailureKind, LocatedObservation, OperationIntent, StepReceipt, VerifiedOutcome,
};
use crate::workspace::{DirectorySnapshot, ResourceLocation};

/// Pure captured platform context. Workers never change process-global environment.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Environment {
    #[serde(with = "crate::path_serde::option")]
    pub home: Option<PathBuf>,
    #[serde(with = "crate::path_serde::option")]
    pub data_home: Option<PathBuf>,
}

/// Lightweight file metadata observation (pure data, no `std::fs::Metadata`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    pub modified_ms: u64,
    pub len: u64,
    pub is_dir: bool,
}

/// Why atomic private-state publication failed.
#[derive(Debug)]
pub enum PublishError {
    Invalid(String),
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Cleanup {
        path: PathBuf,
        original: io::Error,
        cleanup_path: PathBuf,
        cleanup: io::Error,
    },
}

/// Live filesystem watch subscription owned by a watcher worker thread.
pub trait WatcherPort: Send {
    fn subscription(&self) -> Subscription;
    fn poll(&mut self, timeout: Duration) -> Result<Vec<Event>, String>;
}

/// Host port for local filesystem operations, watching, and private state storage.
pub trait LocalFsPort: Send + Sync {
    fn observe(
        &self,
        token: &CancelToken,
        locations: &[ResourceLocation],
    ) -> Result<Vec<LocatedObservation>, FsFailure>;

    fn list(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
    ) -> Result<DirectorySnapshot, FsFailure>;

    fn read(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
        limits: Limits,
    ) -> Result<Option<Read>, FsFailure>;

    fn prepare(
        &self,
        token: &CancelToken,
        intents: &[OperationIntent],
        environment: &Environment,
    ) -> Result<PreparedBatch, FsFailure>;

    fn execute(
        &self,
        token: &CancelToken,
        plan: &PreparedBatch,
        contents: &HashMap<usize, ropey::Rope>,
    ) -> Vec<StepReceipt>;

    fn verify(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure>;

    fn verify_recovered(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure>;

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;

    fn stat(&self, path: &Path) -> io::Result<FileStat>;

    fn start_watcher(
        &self,
        scope: &ResourceLocation,
        config: NotifyConfig,
    ) -> Result<Box<dyn WatcherPort>, String>;

    fn read_state(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>, PublishError>;

    fn publish_state(&self, path: &Path, bytes: &[u8]) -> Result<(), PublishError>;

    fn remove_state(&self, path: &Path) -> Result<(), PublishError>;
}

/// Default local filesystem port when no host adapter is installed.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableLocalFs;

impl UnavailableLocalFs {
    fn unavailable() -> FsFailure {
        FsFailure::new(
            FsFailureKind::Unsupported,
            "no local filesystem port installed",
        )
    }

    fn io_unavailable() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "no local filesystem port installed",
        )
    }
}

impl LocalFsPort for UnavailableLocalFs {
    fn observe(
        &self,
        _token: &CancelToken,
        _locations: &[ResourceLocation],
    ) -> Result<Vec<LocatedObservation>, FsFailure> {
        Err(Self::unavailable())
    }

    fn list(
        &self,
        _token: &CancelToken,
        _location: &ResourceLocation,
    ) -> Result<DirectorySnapshot, FsFailure> {
        Err(Self::unavailable())
    }

    fn read(
        &self,
        _token: &CancelToken,
        _location: &ResourceLocation,
        _limits: Limits,
    ) -> Result<Option<Read>, FsFailure> {
        Err(Self::unavailable())
    }

    fn prepare(
        &self,
        _token: &CancelToken,
        _intents: &[OperationIntent],
        _environment: &Environment,
    ) -> Result<PreparedBatch, FsFailure> {
        Err(Self::unavailable())
    }

    fn execute(
        &self,
        _token: &CancelToken,
        plan: &PreparedBatch,
        _contents: &HashMap<usize, ropey::Rope>,
    ) -> Vec<StepReceipt> {
        plan.steps
            .iter()
            .enumerate()
            .map(|(step, operation)| StepReceipt {
                step,
                operation: operation.clone(),
                outcome: crate::workspace::operation::StepOutcome::Refused(Self::unavailable()),
            })
            .collect()
    }

    fn verify(
        &self,
        _token: &CancelToken,
        _receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        Err(Self::unavailable())
    }

    fn verify_recovered(
        &self,
        _token: &CancelToken,
        _receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        Err(Self::unavailable())
    }

    fn canonicalize(&self, _path: &Path) -> io::Result<PathBuf> {
        Err(Self::io_unavailable())
    }

    fn stat(&self, _path: &Path) -> io::Result<FileStat> {
        Err(Self::io_unavailable())
    }

    fn start_watcher(
        &self,
        _scope: &ResourceLocation,
        _config: NotifyConfig,
    ) -> Result<Box<dyn WatcherPort>, String> {
        Err("no local filesystem port installed".into())
    }

    fn read_state(&self, path: &Path, _max_bytes: u64) -> Result<Vec<u8>, PublishError> {
        Err(PublishError::Io {
            path: path.to_path_buf(),
            source: Self::io_unavailable(),
        })
    }

    fn publish_state(&self, path: &Path, _bytes: &[u8]) -> Result<(), PublishError> {
        Err(PublishError::Io {
            path: path.to_path_buf(),
            source: Self::io_unavailable(),
        })
    }

    fn remove_state(&self, path: &Path) -> Result<(), PublishError> {
        Err(PublishError::Io {
            path: path.to_path_buf(),
            source: Self::io_unavailable(),
        })
    }
}
