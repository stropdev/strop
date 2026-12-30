//! Host implementation of [`strop_core::fs::LocalFsPort`] (#500): in-process
//! local observation/listing/read/batch execution, inotify watcher, and atomic
//! private state persistence (0700 directories, 0600 staging, fsynced publish).

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use strop_core::fs::batch::PreparedBatch;
use strop_core::fs::notify::{Event, NotifyConfig, Subscription};
use strop_core::fs::{Environment, FileStat, Limits, LocalFsPort, PublishError, Read, WatcherPort};
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{
    FsFailure, LocatedObservation, OperationIntent, StepReceipt, VerifiedOutcome,
};
use strop_core::workspace::{DirectorySnapshot, EntryKind, ResourceLocation};

use super::notify::NotifyManager;
use super::ExecutionContext;
use crate::cap::{HostCaps, LocalFs};

/// Host local filesystem adapter bound to one native [`ExecutionContext`].
pub struct HostLocalFs {
    context: Arc<ExecutionContext>,
}

impl HostLocalFs {
    pub fn new(caps: &HostCaps) -> Self {
        Self {
            context: Arc::new(ExecutionContext::native(caps)),
        }
    }
}

/// Shared host local filesystem port installed by `strop-server` on the editor.
pub fn local_fs_port(caps: &HostCaps) -> Arc<dyn LocalFsPort> {
    Arc::new(HostLocalFs::new(caps))
}

struct HostWatcher {
    manager: NotifyManager,
    subscription: Subscription,
}

impl WatcherPort for HostWatcher {
    fn subscription(&self) -> Subscription {
        self.subscription
    }

    fn poll(&mut self, timeout: Duration) -> Result<Vec<Event>, String> {
        self.manager
            .poll(Some(timeout))
            .and_then(|_| self.manager.drain())
            .map_err(|error| error.to_string())
    }
}

fn system_time_millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64)
}

fn parent_directory(path: &Path) -> Result<&Path, PublishError> {
    path.parent()
        .ok_or_else(|| PublishError::Invalid("state path has no parent".into()))
}

fn sync_directory(files: LocalFs, parent: &Path) -> Result<(), PublishError> {
    files
        .open(parent)
        .and_then(|file| file.sync_all())
        .map_err(|source| PublishError::Io {
            path: parent.to_path_buf(),
            source,
        })
}

/// Private exclusive staging; updates replace the directory entry atomically.
/// The store callback is also the fault-injection seam for tests.
pub fn publish_state_with(
    files: LocalFs,
    path: &Path,
    store: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), PublishError> {
    let parent = parent_directory(path)?;
    let mut directory = std::fs::DirBuilder::new();
    directory.recursive(true);
    use std::os::unix::fs::DirBuilderExt;
    directory.mode(0o700);
    files
        .create_dir_with(&directory, parent)
        .map_err(|source| PublishError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    // NamedTempFile creates with 0600 before any sensitive bytes are written.
    let mut staged = tempfile::Builder::new()
        .prefix(".strop-state-")
        .tempfile_in(parent)
        .map_err(|source| PublishError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    if let Err(original) = store(staged.as_file_mut()) {
        return match staged.close() {
            Ok(()) => Err(PublishError::Io {
                path: path.to_path_buf(),
                source: original,
            }),
            Err(cleanup) => Err(PublishError::Cleanup {
                path: path.to_path_buf(),
                original,
                cleanup_path: parent.to_path_buf(),
                cleanup,
            }),
        };
    }
    if let Err(error) = staged.persist(path) {
        let original = error.error;
        return match error.file.close() {
            Ok(()) => Err(PublishError::Io {
                path: path.to_path_buf(),
                source: original,
            }),
            Err(cleanup) => Err(PublishError::Cleanup {
                path: path.to_path_buf(),
                original,
                cleanup_path: parent.to_path_buf(),
                cleanup,
            }),
        };
    }
    sync_directory(files, parent)
}

impl LocalFsPort for HostLocalFs {
    fn observe(
        &self,
        token: &CancelToken,
        locations: &[ResourceLocation],
    ) -> Result<Vec<LocatedObservation>, FsFailure> {
        let mut observations = Vec::with_capacity(locations.len());
        for location in locations {
            self.context.admit(location)?;
            let value = super::observe(self.context.files(), &location.path, false, false, token)?;
            let value = match value {
                Some(observation) if observation.kind == EntryKind::SymbolicLink => {
                    match self.context.files().canonicalize(&location.path) {
                        Ok(target) => {
                            super::observe(self.context.files(), &target, false, false, token)?
                                .or(Some(observation))
                        }
                        Err(_) => Some(observation),
                    }
                }
                other => other,
            };
            observations.push(LocatedObservation {
                location: location.clone(),
                value,
            });
        }
        Ok(observations)
    }

    fn list(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
    ) -> Result<DirectorySnapshot, FsFailure> {
        Ok(super::list(&self.context, location, token)?.snapshot)
    }

    fn read(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
        limits: Limits,
    ) -> Result<Option<Read>, FsFailure> {
        super::read(&self.context, location, limits, token)
    }

    fn prepare(
        &self,
        token: &CancelToken,
        intents: &[OperationIntent],
        environment: &Environment,
    ) -> Result<PreparedBatch, FsFailure> {
        super::batch::prepare(&*self.context, intents, environment, token)
    }

    fn execute(
        &self,
        token: &CancelToken,
        plan: &PreparedBatch,
        contents: &HashMap<usize, ropey::Rope>,
    ) -> Vec<StepReceipt> {
        super::batch::execute(&*self.context, plan, contents, token)
    }

    fn verify(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        super::batch::verify(&*self.context, receipt, token)
    }

    fn verify_recovered(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        super::batch::verify_recovered(&self.context, receipt, token)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.context.files().canonicalize(path)
    }

    fn stat(&self, path: &Path) -> io::Result<FileStat> {
        let metadata = self.context.files().metadata(path)?;
        Ok(FileStat {
            modified_ms: metadata.modified().map_or(0, system_time_millis),
            len: metadata.len(),
            is_dir: metadata.is_dir(),
        })
    }

    fn start_watcher(
        &self,
        scope: &ResourceLocation,
        config: NotifyConfig,
    ) -> Result<Box<dyn WatcherPort>, String> {
        let mut manager = NotifyManager::new(config, self.context.files());
        let subscription = manager
            .subscribe(scope, true)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(HostWatcher {
            manager,
            subscription,
        }))
    }

    fn read_state(&self, path: &Path, max_bytes: u64) -> Result<Vec<u8>, PublishError> {
        let file = self
            .context
            .files()
            .open(path)
            .map_err(|source| PublishError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        let mut bytes = Vec::new();
        file.take(max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|source| PublishError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        if bytes.len() as u64 > max_bytes {
            return Err(PublishError::Invalid(
                "state exceeds the 16 MiB capture limit".into(),
            ));
        }
        Ok(bytes)
    }

    fn publish_state(&self, path: &Path, bytes: &[u8]) -> Result<(), PublishError> {
        publish_state_with(self.context.files(), path, |file| {
            file.write_all(bytes).and_then(|()| file.sync_all())
        })
    }

    fn remove_state(&self, path: &Path) -> Result<(), PublishError> {
        match self.context.files().remove_file(path) {
            Ok(()) => sync_directory(self.context.files(), parent_directory(path)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(PublishError::Io {
                path: path.to_path_buf(),
                source,
            }),
        }
    }
}
