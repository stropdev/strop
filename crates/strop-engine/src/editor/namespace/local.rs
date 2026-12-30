//! The local filesystem behind [`strop_core::fs::LocalFsPort`] (#500):
//! observation, listing, reads, checked file operations, watching, and atomic
//! state persistence, called on jobs through the installed host port.
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use strop_core::fs::batch::PreparedBatch;
use strop_core::fs::notify::NotifyConfig;
use strop_core::fs::{Environment, FileStat, LocalFsPort, WatcherPort};
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{
    FsFailure, FsFailureKind, LocatedObservation, OperationIntent, PreparedOperation, StepOutcome,
    StepReceipt, VerifiedOutcome,
};
use strop_core::workspace::{DirectorySnapshot, ResourceLocation};

/// The editor's handle to the installed local filesystem port. Cloning shares it.
#[derive(Clone)]
pub(crate) struct LocalFs {
    port: Arc<dyn LocalFsPort>,
}

impl Default for LocalFs {
    fn default() -> Self {
        let port: Arc<dyn LocalFsPort> = {
            #[cfg(test)]
            {
                crate::editor::test_support::git::provided_local_fs().unwrap_or_else(|| {
                    strop_host::fs::local_fs_port(&strop_host::cap::mint_host_caps())
                })
            }
            #[cfg(all(not(test), feature = "test-support"))]
            {
                crate::editor::test_support::git::provided_local_fs()
                    .unwrap_or_else(|| Arc::new(strop_core::fs::UnavailableLocalFs))
            }
            #[cfg(all(not(test), not(feature = "test-support")))]
            {
                Arc::new(strop_core::fs::UnavailableLocalFs)
            }
        };
        Self { port }
    }
}

impl LocalFs {
    pub(crate) fn new(port: Arc<dyn LocalFsPort>) -> Self {
        Self { port }
    }

    pub(crate) fn port(&self) -> Arc<dyn LocalFsPort> {
        self.port.clone()
    }

    pub(crate) fn as_port(&self) -> &dyn LocalFsPort {
        &*self.port
    }

    /// Each location's observation.
    pub(crate) fn observe(
        &self,
        token: &CancelToken,
        locations: &[ResourceLocation],
    ) -> Result<Vec<LocatedObservation>, FsFailure> {
        self.port.observe(token, locations)
    }

    pub(crate) fn list(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
    ) -> Result<DirectorySnapshot, FsFailure> {
        self.port.list(token, location)
    }

    /// The one read of user file content. `Ok(None)`: nothing is there.
    pub(crate) fn read(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
        limits: strop_core::fs::Limits,
    ) -> Result<Option<strop_core::fs::Read>, FsFailure> {
        self.port.read(token, location, limits)
    }

    /// Prepare one reviewed batch under `environment` (its trash roots).
    pub(crate) fn prepare(
        &self,
        token: &CancelToken,
        intents: &[OperationIntent],
        environment: &Environment,
    ) -> Result<PreparedBatch, FsFailure> {
        self.port.prepare(token, intents, environment)
    }

    /// Execute one prepared batch; `contents` are the frozen buffer texts
    /// of the steps that carry one.
    pub(crate) fn execute(
        &self,
        token: &CancelToken,
        plan: &PreparedBatch,
        contents: &HashMap<usize, ropey::Rope>,
    ) -> Vec<StepReceipt> {
        self.port.execute(token, plan, contents)
    }

    pub(crate) fn verify(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        self.port.verify(token, receipt)
    }

    pub(crate) fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.port.canonicalize(path)
    }

    pub(crate) fn stat(&self, path: &Path) -> io::Result<FileStat> {
        self.port.stat(path)
    }

    pub(crate) fn start_watcher(
        &self,
        scope: &ResourceLocation,
        config: NotifyConfig,
    ) -> Result<Box<dyn WatcherPort>, String> {
        self.port.start_watcher(scope, config)
    }

    /// Prepare one document Store: the admitted step (its destination
    /// observation is the editor's evidence) or the typed refusal.
    pub(crate) fn prepare_store(
        &self,
        token: &CancelToken,
        intent: OperationIntent,
        environment: &Environment,
    ) -> Result<PreparedOperation, FsFailure> {
        let PreparedBatch { mut steps, refused } = self.prepare(token, &[intent], environment)?;
        if let Some(refusal) = refused.into_iter().next() {
            return Err(refusal.failure);
        }
        if steps.len() != 1 {
            return Err(FsFailure::new(
                FsFailureKind::Protocol,
                "a document store prepares exactly one step",
            ));
        }
        Ok(steps.remove(0))
    }

    /// Apply one prepared Store step with its frozen text: exactly one
    /// receipt — committed, refused, cancelled, or unconfirmed with its
    /// frozen evidence.
    pub(crate) fn apply_store(
        &self,
        token: &CancelToken,
        operation: PreparedOperation,
        text: ropey::Rope,
    ) -> StepReceipt {
        let plan = PreparedBatch {
            steps: vec![operation.clone()],
            refused: Vec::new(),
        };
        let contents = HashMap::from([(0, text)]);
        match <[StepReceipt; 1]>::try_from(self.execute(token, &plan, &contents)) {
            Ok([receipt]) => receipt,
            Err(_) => StepReceipt {
                step: 0,
                operation,
                outcome: StepOutcome::Unconfirmed {
                    detail: "a store produced the wrong receipt count".into(),
                    observed_destination: None,
                    recovery: None,
                    publication: None,
                },
            },
        }
    }

    /// Verify a frozen unconfirmed Store without reviving its prepared
    /// mutation capability: observation and durable synchronization only.
    pub(crate) fn verify_recovered(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        self.port.verify_recovered(token, receipt)
    }
}
