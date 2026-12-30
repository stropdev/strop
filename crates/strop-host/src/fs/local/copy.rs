//! File copy: the source, or the buffer's text, streamed into a private stage and published
//! under a name nothing holds.
use super::publish::{write_text, Attempt};
use super::*;
use crate::cap::LocalFs;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const CANCELLED: &str = "copy cancelled before publication";

pub(super) fn copy(
    operation: &PreparedOperation,
    source: &LocatedObservation,
    destination: &LocatedObservation,
    source_parent: Option<&Parent>,
    destination_parent: &Parent,
    contents: Option<&ropey::Rope>,
    token: &CancelToken,
) -> Result<StepOutcome, FsFailure> {
    let files = destination_parent.files;
    let mut stage = stage::Stage::create(destination_parent)?;
    let mut attempt = Attempt::default();
    let work = stream_source(source, source_parent, contents, &mut stage, token)
        .and_then(|digest| {
            unchanged(files, source, source_parent, token)?;
            Ok(digest)
        })
        .and_then(|digest| publish(destination, &stage, digest, &mut attempt, token));
    attempt.settle(operation, work, stage, |_| Ok(()))
}

/// Fill the stage with the copied bytes and their attributes; the digest of what was written.
fn stream_source(
    source: &LocatedObservation,
    parent: Option<&Parent>,
    contents: Option<&ropey::Rope>,
    stage: &mut stage::Stage<'_>,
    token: &CancelToken,
) -> Result<[u8; 32], FsFailure> {
    let mut original = parent.map(|parent| open(source, parent)).transpose()?;
    let metadata = original
        .as_ref()
        .map(|file| file.metadata().map_err(io_failure))
        .transpose()?;
    if let Some(metadata) = &metadata {
        if !source
            .value
            .as_ref()
            .is_some_and(|before| before.same_metadata(&observation::metadata(metadata)))
        {
            return Err(failure(
                FsFailureKind::Conflict,
                "copy source descriptor differs from the prepared version",
            ));
        }
    }
    let attributes = original
        .as_ref()
        .map(crate::fs::attributes::read)
        .transpose()?;
    let digest = if let Some(contents) = contents {
        write_text(&mut stage.file, contents, token, CANCELLED)?
    } else {
        let original = original
            .as_mut()
            .ok_or_else(|| failure(FsFailureKind::Conflict, "stored copy source is missing"))?;
        let digest = write_file(&mut stage.file, original, token)?;
        if source.value.as_ref().and_then(|value| value.digest) != Some(digest) {
            return Err(failure(
                FsFailureKind::Conflict,
                "streamed copy bytes differ from the prepared source digest",
            ));
        }
        digest
    };
    if let (Some(metadata), Some(attributes)) = (&metadata, &attributes) {
        crate::fs::attributes::apply(&stage.file, metadata, attributes, contents.is_none())?;
    }
    stage.file.sync_all().map_err(io_failure)?;
    Ok(digest)
}

fn open(source: &LocatedObservation, parent: &Parent) -> Result<File, FsFailure> {
    use rustix::fs::{Mode, OFlags};
    rustix::fs::openat(
        &parent.file,
        source
            .location
            .path
            .file_name()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "copy source has no basename"))?,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|error| io_failure(error.into()))
}

fn write_file(
    stage: &mut File,
    original: &mut File,
    token: &CancelToken,
) -> Result<[u8; 32], FsFailure> {
    let mut digest = Sha256::new();
    let mut chunk = [0_u8; 64 * 1024];
    loop {
        not_cancelled(token, CANCELLED)?;
        let count = original.read(&mut chunk).map_err(io_failure)?;
        if count == 0 {
            return Ok(digest.finalize().into());
        }
        stage.write_all(&chunk[..count]).map_err(io_failure)?;
        digest.update(&chunk[..count]);
    }
}

/// The source is still the version that was prepared, under the same parent.
fn unchanged(
    files: LocalFs,
    source: &LocatedObservation,
    parent: Option<&Parent>,
    token: &CancelToken,
) -> Result<(), FsFailure> {
    let digested = source
        .value
        .as_ref()
        .is_some_and(|value| value.digest.is_some());
    if observation::observe(files, &source.location.path, digested, false, token)? != source.value {
        return Err(failure(
            FsFailureKind::Conflict,
            "copy source changed during streaming",
        ));
    }
    parent.map_or(Ok(()), Parent::revalidate)
}

fn publish(
    destination: &LocatedObservation,
    stage: &stage::Stage<'_>,
    digest: [u8; 32],
    attempt: &mut Attempt,
    token: &CancelToken,
) -> Result<(), FsFailure> {
    let parent = stage.parent;
    parent.revalidate()?;
    not_cancelled(token, CANCELLED)?;
    attempt.publication = Some(witness(&stage.file, Some(digest))?);
    let name = destination.location.path.file_name().ok_or_else(|| {
        failure(
            FsFailureKind::InvalidPath,
            "copy destination has no basename",
        )
    })?;
    attempt.attempted = true;
    #[cfg(test)]
    store::test_support::check(
        store::test_support::Fault::BeforeRename,
        &destination.location.path,
    )?;
    #[cfg(test)]
    store::test_support::check(
        store::test_support::Fault::ConflictAtPublication,
        &destination.location.path,
    )?;
    rustix::fs::linkat(
        &stage.directory,
        "contents",
        &parent.file,
        name,
        rustix::fs::AtFlags::empty(),
    )
    .map_err(|error| io_failure(error.into()))?;
    attempt.published = true;
    attempt.acknowledge(
        parent,
        name,
        "copy destination was replaced before acknowledgement",
    )?;
    #[cfg(test)]
    store::test_support::check(
        store::test_support::Fault::BeforeDirectorySync,
        &destination.location.path,
    )?;
    parent.file.sync_all().map_err(io_failure)
}
