//! Native StepKernel binding over `strop_core::fs::batch`'s pure orchestration.
use crate::fs::{Environment, ExecutionContext, NamespaceView};
pub use strop_core::fs::batch::{execute, prepare, verify, PreparedBatch, StepKernel, STEP_LIMIT};
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::*;
use strop_core::workspace::Filesystem;

/// The native executor: one admitted [`ExecutionContext`] running in-process.
/// Detached namespaces are refused here; their clients dispatch through their
/// own transports and never share this kernel's prepared authority.
impl StepKernel for ExecutionContext {
    fn namespace(&self) -> Filesystem {
        self.namespace().filesystem()
    }
    fn prepare_one(
        &self,
        intent: &OperationIntent,
        allow_occupied: bool,
        environment: &Environment,
        token: &CancelToken,
    ) -> Result<PreparedOperation, FsFailure> {
        match self.namespace() {
            NamespaceView::Native => {
                crate::fs::local::prepare(intent, allow_occupied, environment, self, token)
            }
            _ => Err(FsFailure::new(
                FsFailureKind::Unsupported,
                "detached namespaces execute through their admitted transport; this kernel is native",
            )),
        }
    }
    fn execute_one(
        &self,
        operation: &PreparedOperation,
        contents: Option<&ropey::Rope>,
        receipts: &[StepReceipt],
        token: &CancelToken,
    ) -> StepOutcome {
        match self.namespace() {
            NamespaceView::Native => {
                crate::fs::local::execute(operation, contents, receipts, self, token)
            }
            _ => StepOutcome::Refused(FsFailure::new(
                FsFailureKind::Unsupported,
                "namespace has no mutation capability in this kernel",
            )),
        }
    }
    fn verify_one(
        &self,
        receipt: &StepReceipt,
        token: &CancelToken,
    ) -> Result<VerifiedOutcome, FsFailure> {
        match self.namespace() {
            NamespaceView::Native => crate::fs::local::verify(receipt, self, token),
            _ => Err(FsFailure::new(
                FsFailureKind::Unsupported,
                "namespace has no mutation verification capability in this kernel",
            )),
        }
    }
}

/// Reconcile an old session's frozen receipt only after the transport
/// proved the new worker observes the same native boot/mount/principal.
/// This is read-only; it cannot execute the prepared operation again.
pub fn verify_recovered(
    context: &ExecutionContext,
    receipt: &StepReceipt,
    token: &CancelToken,
) -> Result<VerifiedOutcome, FsFailure> {
    match receipt.operation.intent.location() {
        Some(location)
            if location.filesystem == context.namespace().filesystem()
                && matches!(context.namespace(), NamespaceView::Native) =>
        {
            crate::fs::local::verify_recovered(receipt, context, token)
        }
        _ => Err(FsFailure::new(
            FsFailureKind::Unsupported,
            "recovered step is outside the admitted native namespace",
        )),
    }
}
