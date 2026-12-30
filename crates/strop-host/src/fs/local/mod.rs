//! Native checked preparation, publication, copy and read-only reconciliation.
mod baseline;
mod copy;
mod execute;
mod outcome;
mod prepare;
mod publish;
mod store;
mod verify;
use crate::fs::guard::{self, NameLock, Parent};
use crate::fs::{failure, io_failure, observation, stage};
pub use execute::execute;
use outcome::{committed, uncertain};
pub use prepare::prepare;
use std::fs::File;
use std::os::unix::fs::MetadataExt;
#[cfg(test)]
pub(crate) use store::test_support;
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::*;
use strop_core::workspace::{EntryKind, Observation, ResourceLocation};
pub use verify::{verify, verify_recovered};
pub(super) fn rename_error(error: rustix::io::Errno) -> FsFailure {
    if error == rustix::io::Errno::XDEV {
        return failure(
            FsFailureKind::Unsupported,
            "cross-filesystem move refused; choose Copy explicitly",
        );
    }
    if matches!(
        error,
        rustix::io::Errno::NOSYS | rustix::io::Errno::INVAL | rustix::io::Errno::OPNOTSUPP
    ) {
        return failure(
            FsFailureKind::Unsupported,
            format!("native no-replace rename is unavailable: {error}"),
        );
    }
    io_failure(error.into())
}
pub(super) fn witness(
    file: &File,
    content: Option<[u8; 32]>,
) -> Result<PublicationWitness, FsFailure> {
    let metadata = file.metadata().map_err(io_failure)?;
    Ok(PublicationWitness {
        identity: strop_core::workspace::ObjectId {
            device: metadata.dev(),
            inode: metadata.ino(),
        },
        changed: observation::metadata(&metadata).changed,
        content,
    })
}
/// Refuse with `detail` once the worker's owner has cancelled it.
fn not_cancelled(token: &CancelToken, detail: &'static str) -> Result<(), FsFailure> {
    if token.is_cancelled() {
        return Err(failure(FsFailureKind::Cancelled, detail));
    }
    Ok(())
}
