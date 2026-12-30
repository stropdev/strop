//! Rewrite one existing regular file from its own bytes: the read records
//! the file's mtime, the write is the same Store step as `:w` (staged
//! beside the target, synced, renamed over it, mode and attributes kept)
//! conditional on that mtime. A crash or a full disk leaves the original.
use crate::cap::HostCaps;
use crate::fs::ExecutionContext;
use std::io::Read;
use std::path::Path;
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{
    CopyVersion, FsFailure, FsFailureKind, OperationIntent, OperationKind, StepOutcome, StorePolicy,
};
use strop_core::workspace::ResourceLocation;

/// Replace the bytes of the regular file at `path` with what `edit` makes
/// of its current bytes. The path must be absolute. A file that changes
/// between the read and the write is refused, never overwritten.
pub fn rewrite<E: From<FsFailure>>(
    path: &Path,
    caps: &HostCaps,
    edit: impl FnOnce(&[u8]) -> Result<Vec<u8>, E>,
) -> Result<(), E> {
    let descriptor = caps
        .files
        .open_flags(
            path,
            rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC,
        )
        .map_err(|error| crate::fs::io_failure(error.into()))?;
    let mut file = std::fs::File::from(descriptor);
    let observed =
        crate::fs::observation::metadata(&file.metadata().map_err(crate::fs::io_failure)?);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(crate::fs::io_failure)?;
    drop(file);
    let rewritten = edit(&bytes)?;
    let text = String::from_utf8(rewritten).map_err(|error| {
        FsFailure::new(
            FsFailureKind::Unsupported,
            format!("the result is not valid UTF-8 (the store writes text only): {error}"),
        )
    })?;
    store(path, observed.modified, text, caps).map_err(E::from)
}

fn store(
    path: &Path,
    baseline: Option<strop_core::workspace::FileTime>,
    text: String,
    caps: &HostCaps,
) -> Result<(), FsFailure> {
    use sha2::Digest;
    let intent = OperationIntent {
        kind: OperationKind::Store,
        source: None,
        destination: Some(ResourceLocation::local(path.to_path_buf())),
        copy_version: CopyVersion::Stored,
        expected_content: Some(sha2::Sha256::digest(text.as_bytes()).into()),
        store: Some(StorePolicy {
            baseline,
            baseline_object: None,
            baseline_content: None,
            baseline_attributes: None,
            force: false,
            expect_absent: false,
            displayed: None,
        }),
    };
    let text = ropey::Rope::from_str(&text);
    let context = ExecutionContext::native(caps);
    let (token, _owner) = CancelToken::standalone();
    let mut plan = crate::fs::batch::prepare(&context, &[intent], &caps.env.trash(), &token)?;
    if let Some(refusal) = plan.refused.pop() {
        return Err(refusal.failure);
    }
    if plan.steps.len() != 1 {
        return Err(FsFailure::new(
            FsFailureKind::Protocol,
            "a file store prepares exactly one step",
        ));
    }
    let operation = plan.steps.remove(0);
    let plan = crate::fs::batch::PreparedBatch {
        steps: vec![operation],
        refused: Vec::new(),
    };
    let contents = std::collections::HashMap::from([(0, text)]);
    let mut receipts = crate::fs::batch::execute(&context, &plan, &contents, &token);
    match receipts.pop().map(|receipt| receipt.outcome) {
        Some(StepOutcome::Committed { .. }) if receipts.is_empty() => Ok(()),
        Some(StepOutcome::Refused(failure)) => Err(failure),
        Some(StepOutcome::Cancelled { detail }) => {
            Err(FsFailure::new(FsFailureKind::Cancelled, detail))
        }
        Some(StepOutcome::Unconfirmed { detail, .. }) => Err(FsFailure::new(
            FsFailureKind::Io,
            format!("the write could not be confirmed: {detail}"),
        )),
        _ => Err(FsFailure::new(
            FsFailureKind::Protocol,
            "a file store produced the wrong receipt count",
        )),
    }
}
