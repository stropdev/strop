//! The local filesystem, in process (plan 0090 §2): observation, listing,
//! reads and the checked operation kernel of `strop-fs`, called directly
//! on jobs. One execution context per editor binds every prepared plan to
//! this process; nothing here runs on input or render.
use std::collections::HashMap;
use std::sync::Arc;

use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{
    FsFailure, FsFailureKind, LocatedObservation, OperationIntent, PreparedOperation, StepOutcome,
    StepReceipt, VerifiedOutcome,
};
use strop_core::workspace::{DirectorySnapshot, EntryKind, ResourceLocation};
use strop_host::fs::batch::PreparedBatch;
use strop_host::fs::{Environment, ExecutionContext};

/// The editor's one local execution context. Cloning shares it.
#[derive(Clone)]
pub(crate) struct LocalFs {
    context: Arc<ExecutionContext>,
}

impl Default for LocalFs {
    fn default() -> Self {
        Self {
            context: Arc::new(ExecutionContext::native()),
        }
    }
}

impl LocalFs {
    /// Each location's observation. A valid symlink reports its target's
    /// observation; a broken one reports the link itself, so the opener
    /// keeps its typed "target unavailable" outcome instead of a new file.
    pub(crate) fn observe(
        &self,
        token: &CancelToken,
        locations: &[ResourceLocation],
    ) -> Result<Vec<LocatedObservation>, FsFailure> {
        let mut observations = Vec::with_capacity(locations.len());
        for location in locations {
            self.context.admit(location)?;
            let value = strop_host::fs::observe(&location.path, false, false, token)?;
            let value = match value {
                Some(observation) if observation.kind == EntryKind::SymbolicLink => {
                    match std::fs::canonicalize(&location.path) {
                        Ok(target) => strop_host::fs::observe(&target, false, false, token)?
                            .or(Some(observation)),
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

    pub(crate) fn list(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
    ) -> Result<DirectorySnapshot, FsFailure> {
        Ok(strop_host::fs::list(&self.context, location, token)?.snapshot)
    }

    /// The one read of user file content: the whole file as text with the
    /// observation of the descriptor it came from (`strop_host::fs::read`).
    /// `Ok(None)`: nothing is there.
    pub(crate) fn read(
        &self,
        token: &CancelToken,
        location: &ResourceLocation,
        limits: strop_core::fs::Limits,
    ) -> Result<Option<strop_core::fs::Read>, FsFailure> {
        strop_host::fs::read(&self.context, location, limits, token)
    }

    /// Prepare one reviewed batch under `environment` (its trash roots).
    pub(crate) fn prepare(
        &self,
        token: &CancelToken,
        intents: &[OperationIntent],
        environment: &Environment,
    ) -> Result<PreparedBatch, FsFailure> {
        strop_host::fs::batch::prepare(&*self.context, intents, environment, token)
    }

    /// Execute one prepared batch; `contents` are the frozen buffer texts
    /// of the steps that carry one.
    pub(crate) fn execute(
        &self,
        token: &CancelToken,
        plan: &PreparedBatch,
        contents: &HashMap<usize, ropey::Rope>,
    ) -> Vec<StepReceipt> {
        strop_host::fs::batch::execute(&*self.context, plan, contents, token)
    }

    pub(crate) fn verify(
        &self,
        token: &CancelToken,
        receipt: &StepReceipt,
    ) -> Result<VerifiedOutcome, FsFailure> {
        strop_host::fs::batch::verify(&*self.context, receipt, token)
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
        strop_host::fs::batch::verify_recovered(&self.context, receipt, token)
    }
}
