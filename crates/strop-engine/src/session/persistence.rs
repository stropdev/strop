//! Private exclusive staging; updates replace the directory entry atomically.
//! Shared by session state and draft-recovery checkpoints (0056 AR04).
use super::{io, SessionError};
use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

/// This is retention, not redaction. Oversize snapshots fail visibly.
pub(crate) const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn read(path: &Path) -> Result<Vec<u8>, SessionError> {
    let file = File::open(path).map_err(|e| io(path, e))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| io(path, e))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SessionError::Invalid(
            "state exceeds the 16 MiB capture limit".into(),
        ));
    }
    Ok(bytes)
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
fn refuse_newer(path: &Path, supported: u32) -> Result<(), SessionError> {
    let front = match read(path) {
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
    path: &Path,
    value: &impl Serialize,
    supported: u32,
) -> Result<(), SessionError> {
    refuse_newer(path, supported)?;
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(SessionError::Invalid(
            "state exceeds the 16 MiB capture limit".into(),
        ));
    }
    publish(path, |file| {
        file.write_all(&bytes).and_then(|()| file.sync_all())
    })
}

/// No snapshot remains. As with publication, make the directory update durable.
pub(super) fn remove(path: &Path) -> Result<(), SessionError> {
    match fs::remove_file(path) {
        Ok(()) => sync_directory(parent_directory(path)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io(path, error)),
    }
}

fn parent_directory(path: &Path) -> Result<&Path, SessionError> {
    path.parent()
        .ok_or_else(|| SessionError::Invalid("state path has no parent".into()))
}

fn sync_directory(parent: &Path) -> Result<(), SessionError> {
    File::open(parent)
        .and_then(|file| file.sync_all())
        .map_err(|e| io(parent, e))
}

/// The store callback is the fault-injection seam; privacy and publication
/// ordering are identical for successful writes and real write/sync failures.
pub(crate) fn publish(
    path: &Path,
    store: impl FnOnce(&mut File) -> std::io::Result<()>,
) -> Result<(), SessionError> {
    let parent = parent_directory(path)?;
    let mut directory = fs::DirBuilder::new();
    directory.recursive(true);
    use std::os::unix::fs::DirBuilderExt;
    directory.mode(0o700);
    directory.create(parent).map_err(|e| io(parent, e))?;
    // NamedTempFile creates with 0600 before any sensitive bytes are written.
    let mut staged = tempfile::Builder::new()
        .prefix(".strop-state-")
        .tempfile_in(parent)
        .map_err(|e| io(parent, e))?;
    if let Err(error) = store(staged.as_file_mut()) {
        let original = io(path, error);
        return match staged.close() {
            Ok(()) => Err(original),
            Err(error) => Err(SessionError::Cleanup {
                original: Box::new(original),
                cleanup: Box::new(io(parent, error)),
            }),
        };
    }
    if let Err(error) = staged.persist(path) {
        let original = io(path, error.error);
        return match error.file.close() {
            Ok(()) => Err(original),
            Err(error) => Err(SessionError::Cleanup {
                original: Box::new(original),
                cleanup: Box::new(io(parent, error)),
            }),
        };
    }
    sync_directory(parent)
}
