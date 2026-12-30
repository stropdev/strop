//! Stable native observations and bounded streaming digests, on workers only.
use crate::cap::LocalFs;
use crate::fs::{failure, io_failure};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{FsFailure, FsFailureKind};
use strop_core::workspace::{FileTime, Observation};

pub(crate) fn metadata(value: &std::fs::Metadata) -> Observation {
    let mut observation = Observation::unknown(crate::fs::listing::file_kind(value.file_type()));
    observation.size = Some(value.len());
    use std::os::unix::fs::MetadataExt;
    observation.identity = Some(strop_core::workspace::ObjectId {
        device: value.dev(),
        inode: value.ino(),
    });
    observation.modified = time(value.mtime(), value.mtime_nsec());
    observation.changed = time(value.ctime(), value.ctime_nsec());
    observation.permissions = Some(strop_core::workspace::Permissions::from_mode(value.mode()));
    observation.uid = Some(value.uid());
    observation.gid = Some(value.gid());
    observation.links = Some(value.nlink());
    observation
}

fn time(seconds: i64, nanos: i64) -> Option<FileTime> {
    u32::try_from(nanos)
        .ok()
        .filter(|nanos| *nanos < 1_000_000_000)
        .map(|nanos| FileTime { seconds, nanos })
}

/// Post-publication stat must run even if cancellation arrived after the syscall.
pub(crate) fn stat(files: LocalFs, path: &Path) -> Result<Option<Observation>, FsFailure> {
    match files.symlink_metadata(path) {
        Ok(value) => Ok(Some(metadata(&value))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_failure(error)),
    }
}

pub fn observe(
    files: LocalFs,
    path: &Path,
    digest: bool,
    attributes: bool,
    token: &CancelToken,
) -> Result<Option<Observation>, FsFailure> {
    if token.is_cancelled() {
        return Err(failure(FsFailureKind::Cancelled, "inspection cancelled"));
    }
    let before = match files.symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_failure(error)),
    };
    let mut result = metadata(&before);
    if (digest || attributes) && before.is_file() {
        let mut file = open_read(files, path)?;
        let descriptor_before = metadata(&file.metadata().map_err(io_failure)?);
        if descriptor_before != result {
            return Err(failure(
                FsFailureKind::Conflict,
                "source changed before inspection",
            ));
        }
        if digest {
            result.digest = Some(digest_descriptor(&mut file, token)?);
        }
        if attributes {
            result.attributes = Some(crate::fs::attributes::digest(&file)?);
        }
        if metadata(&file.metadata().map_err(io_failure)?) != descriptor_before {
            return Err(failure(
                FsFailureKind::Conflict,
                "source changed during inspection",
            ));
        }
    }
    Ok(Some(result))
}

/// Hash one newly opened descriptor from offset zero. Its owner must
/// compare metadata before and after; this function never reopens a
/// path and therefore cannot retarget a validated destination.
pub(crate) fn digest_descriptor(
    file: &mut std::fs::File,
    token: &CancelToken,
) -> Result<[u8; 32], FsFailure> {
    let mut hash = Sha256::new();
    let mut chunk = [0_u8; 64 * 1024];
    loop {
        if token.is_cancelled() {
            return Err(failure(FsFailureKind::Cancelled, "inspection cancelled"));
        }
        let count = file.read(&mut chunk).map_err(io_failure)?;
        if count == 0 {
            break;
        }
        hash.update(&chunk[..count]);
    }
    Ok(hash.finalize().into())
}

/// Opened without blocking, so a pipe is observed (and refused as not a
/// regular file) instead of waiting for a writer.
pub(crate) fn open_read(files: LocalFs, path: &Path) -> Result<std::fs::File, FsFailure> {
    use rustix::fs::OFlags;
    files
        .open_flags(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        )
        .map(std::fs::File::from)
        .map_err(|error| io_failure(error.into()))
}
