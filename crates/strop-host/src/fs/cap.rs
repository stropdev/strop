//! Confined filesystem operations backed by startup-minted `tauten::cap`
//! directory capabilities (#1187, TAU-S050).

use std::path::Path;

use strop_core::workspace::operation::{FsFailure, FsFailureKind};
use tauten::cap::{CapError, ReadDir, WriteDir};

/// Narrow directory capabilities passed into `strop-fs-io` from startup.
#[derive(Debug, Clone, Default)]
pub struct FsCaps {
    pub state_dir: Option<WriteDir>,
    pub workspace_dir: Option<ReadDir>,
}

impl FsCaps {
    pub fn new(state_dir: Option<WriteDir>, workspace_dir: Option<ReadDir>) -> Self {
        Self {
            state_dir,
            workspace_dir,
        }
    }
}

/// Read a file confined within a startup-minted [`ReadDir`] capability.
pub fn read_confined(dir: &ReadDir, rel: &Path) -> Result<Vec<u8>, FsFailure> {
    dir.read(rel).map_err(cap_failure)
}

/// Write a file confined within a startup-minted [`WriteDir`] capability.
pub fn write_confined(dir: &WriteDir, rel: &Path, bytes: &[u8]) -> Result<(), FsFailure> {
    dir.write(rel, bytes).map_err(cap_failure)
}

fn cap_failure(error: CapError) -> FsFailure {
    let kind = match error {
        CapError::PathEscape(_) | CapError::PolicyDenied(_) | CapError::ProgramNotAllowed(_) => {
            FsFailureKind::Permission
        }
        CapError::Io(_) => FsFailureKind::Io,
    };
    FsFailure::new(kind, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confined_read_and_write_reject_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let write_cap = WriteDir::open(dir.path()).unwrap();
        write_confined(&write_cap, Path::new("nested/item.txt"), b"payload").unwrap();

        let read_cap = write_cap.as_read_dir();
        assert_eq!(
            read_confined(&read_cap, Path::new("nested/item.txt")).unwrap(),
            b"payload"
        );

        let escape = read_confined(&read_cap, Path::new("../outside.txt")).unwrap_err();
        assert_eq!(escape.kind, FsFailureKind::Permission);

        let escape_write =
            write_confined(&write_cap, Path::new("../outside.txt"), b"bad").unwrap_err();
        assert_eq!(escape_write.kind, FsFailureKind::Permission);
    }
}
