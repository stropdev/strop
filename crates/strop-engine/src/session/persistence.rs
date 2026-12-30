//! Private exclusive staging; updates replace the directory entry atomically.
//! Shared by session state and draft-recovery checkpoints (0056 AR04).
//! Physical file I/O runs through [`strop_core::fs::LocalFsPort`] (#500).
use super::{io, SessionError};
use serde::Serialize;
use std::path::Path;
use strop_core::fs::{LocalFsPort, PublishError};

/// This is retention, not redaction. Oversize snapshots fail visibly.
pub(crate) const MAX_BYTES: u64 = 16 * 1024 * 1024;

fn map_error(error: PublishError) -> SessionError {
    match error {
        PublishError::Invalid(message) => SessionError::Invalid(message),
        PublishError::Io { path, source } => io(&path, source),
        PublishError::Cleanup {
            path,
            original,
            cleanup_path,
            cleanup,
        } => SessionError::Cleanup {
            original: Box::new(io(&path, original)),
            cleanup: Box::new(io(&cleanup_path, cleanup)),
        },
    }
}

pub(crate) fn read(fs: &dyn LocalFsPort, path: &Path) -> Result<Vec<u8>, SessionError> {
    fs.read_state(path, MAX_BYTES).map_err(map_error)
}

/// How many bytes at the front of a file the version is looked for in.
const VERSION_WINDOW: usize = 64;

/// The version a stored file declares, from its first bytes. Every file
/// strop persists is a JSON object whose first key is `"version"`, so a
/// newer strop can be recognised without parsing what it wrote. A file
/// without one was written before versions existed: version 0.
fn declared_version(front: &[u8]) -> u32 {
    let Some(rest) = front.strip_prefix(b"{\"version\":") else {
        return 0;
    };
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    rest.get(..digits)
        .and_then(|digits| std::str::from_utf8(digits).ok())
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(0)
}

/// Refuse a file that a newer strop wrote; return the version found
/// (0: before versions existed). The file is left as it is.
pub(crate) fn check_version(
    path: &Path,
    bytes: &[u8],
    supported: u32,
) -> Result<u32, SessionError> {
    let found = declared_version(bytes.get(..VERSION_WINDOW).unwrap_or(bytes));
    if found > supported {
        return Err(SessionError::Newer {
            path: path.to_owned(),
            found,
            supported,
        });
    }
    Ok(found)
}

/// Refuse to replace a file that a newer strop wrote with this one's shape.
fn refuse_newer(fs: &dyn LocalFsPort, path: &Path, supported: u32) -> Result<(), SessionError> {
    let front = match read(fs, path) {
        Ok(bytes) => bytes,
        Err(SessionError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(())
        }
        Err(error) => return Err(error),
    };
    check_version(path, &front, supported).map(drop)
}

/// Publish `value`, a format whose current version is `supported`.
pub(crate) fn write(
    fs: &dyn LocalFsPort,
    path: &Path,
    value: &impl Serialize,
    supported: u32,
) -> Result<(), SessionError> {
    refuse_newer(fs, path, supported)?;
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SessionError::Invalid(
            "state exceeds the 16 MiB capture limit".into(),
        ));
    }
    publish_bytes(fs, path, &bytes)
}

/// Publish raw framed bytes atomically through the host port.
pub(crate) fn publish_bytes(
    fs: &dyn LocalFsPort,
    path: &Path,
    bytes: &[u8],
) -> Result<(), SessionError> {
    fs.publish_state(path, bytes).map_err(map_error)
}

/// No snapshot remains. As with publication, make the directory update durable.
pub(super) fn remove(fs: &dyn LocalFsPort, path: &Path) -> Result<(), SessionError> {
    fs.remove_state(path).map_err(map_error)
}

/// Test-only fault-injection seam delegating directly to `strop_host::fs::publish_state_with`.
#[cfg(test)]
pub(crate) fn publish(
    path: &Path,
    store: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<(), SessionError> {
    strop_host::fs::publish_state_with(strop_host::cap::mint_host_caps().files, path, store)
        .map_err(map_error)
}
