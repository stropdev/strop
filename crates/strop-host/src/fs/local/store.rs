//! Protected document save (0058 WK09): frozen content atomically
//! replaces (or creates) a checked destination, preserving metadata.
//! The stage is private and descriptor-pinned; syncs bracket publication
//! and uncertain outcomes retain the attempt's verification evidence.

use super::publish::{write_text, Attempt};
use super::*;
use std::ffi::OsStr;

const CANCELLED: &str = "save cancelled before publication";

pub(super) fn store(
    operation: &PreparedOperation,
    contents: Option<&ropey::Rope>,
    destination: &LocatedObservation,
    parent: &Parent,
    token: &CancelToken,
) -> Result<StepOutcome, FsFailure> {
    let policy = operation.intent.store.ok_or_else(|| {
        failure(
            FsFailureKind::Protocol,
            "store step carries no conditional policy",
        )
    })?;
    let intended = operation.intent.expected_content.ok_or_else(|| {
        failure(
            FsFailureKind::Protocol,
            "store step carries no intended content digest",
        )
    })?;
    let contents = contents.ok_or_else(|| {
        failure(
            FsFailureKind::Protocol,
            "store requires its frozen content stream",
        )
    })?;
    let name = basename(destination)?;
    let current = Current::admit(operation, &policy, parent, name, token)?;
    let mut stage = stage::Stage::create(parent)?;
    let mut attempt = Attempt::default();
    let saving = Saving {
        policy: &policy,
        destination,
        intended,
        token,
    };
    let work = saving
        .fill(&current, contents, &mut stage)
        .and_then(|()| current.still_admitted(&policy))
        .and_then(|()| saving.publish(&stage, &mut attempt));
    let mut result = attempt.settle(operation, work, stage, |published| {
        current.attributes_published(published)
    });
    if let Ok(StepOutcome::Committed {
        destination_after: Some(after),
        ..
    }) = &mut result
    {
        after.attributes = current.attributes_digest;
    }
    result
}

fn basename(destination: &LocatedObservation) -> Result<&OsStr, FsFailure> {
    destination.location.path.file_name().ok_or_else(|| {
        failure(
            FsFailureKind::InvalidPath,
            "store destination has no basename",
        )
    })
}

/// The destination as it is now, pinned by descriptor when present: the
/// baseline check and the preserved metadata come from this open,
/// never from a second path walk.
struct Current {
    file: Option<File>,
    metadata: Option<std::fs::Metadata>,
    observed: Option<Observation>,
    attributes: Option<Vec<(std::ffi::OsString, Vec<u8>)>>,
    attributes_digest: Option<[u8; 32]>,
}

impl Current {
    /// Open the destination and hold it to everything the save was prepared on.
    fn admit(
        operation: &PreparedOperation,
        policy: &StorePolicy,
        parent: &Parent,
        name: &OsStr,
        token: &CancelToken,
    ) -> Result<Self, FsFailure> {
        let prepared = operation
            .destination
            .as_ref()
            .and_then(|destination| destination.value.as_ref());
        let mut file = open(parent, name)?;
        let metadata = file
            .as_ref()
            .map(|file| file.metadata().map_err(io_failure))
            .transpose()?;
        let observed = metadata.as_ref().map(observation::metadata);
        if let Some(expected) = prepared {
            if observed
                .as_ref()
                .is_none_or(|actual| !expected.same_metadata(actual))
            {
                return Err(failure(
                    FsFailureKind::Conflict,
                    "stored destination changed after preparation",
                ));
            }
        }
        baseline::same_object(policy, observed.as_ref())?;
        baseline::replaceable(observed.as_ref())?;
        baseline::unmoved(policy, observed.as_ref())?;
        if let Some(content) = baseline::expected_bytes(policy) {
            if observation::digest_descriptor(present(&mut file)?, token)? != content {
                return Err(failure(
                    FsFailureKind::Conflict,
                    "file changed on disk — :w! to force",
                ));
            }
        }
        if let Some(displayed) = policy.displayed {
            let file = present(&mut file)?;
            let actual = observation::digest_descriptor(file, token)?;
            let now = observation::metadata(&file.metadata().map_err(io_failure)?);
            if actual != displayed || observed.as_ref() != Some(&now) {
                return Err(failure(
                    FsFailureKind::Conflict,
                    "stored baseline content or metadata changed before save",
                ));
            }
        }
        let attributes = file.as_ref().map(crate::fs::attributes::read).transpose()?;
        let attributes_digest = attributes
            .as_ref()
            .map(|attributes| crate::fs::attributes::fingerprint(attributes));
        let expected = prepared.and_then(|value| value.attributes);
        if expected.is_some() && attributes_digest != expected {
            return Err(failure(
                FsFailureKind::Conflict,
                "destination extended attributes changed before save",
            ));
        }
        if policy.baseline_attributes.is_some() && attributes_digest != policy.baseline_attributes {
            return Err(failure(
                FsFailureKind::Conflict,
                "stored file attributes changed since edit admission",
            ));
        }
        Ok(Self {
            file,
            metadata,
            observed,
            attributes,
            attributes_digest,
        })
    }

    /// The pinned destination must still be the checked object. An
    /// absent baseline is guarded atomically by the publication itself
    /// (no-replace create) or by the overwrite's local `:w` parity.
    fn still_admitted(&self, policy: &StorePolicy) -> Result<(), FsFailure> {
        if policy.force || self.observed.is_none() {
            return Ok(());
        }
        let now = self
            .file
            .as_ref()
            .map(|file| file.metadata().map_err(io_failure))
            .transpose()?;
        if now.as_ref().map(observation::metadata) != self.observed {
            return Err(failure(
                FsFailureKind::Conflict,
                "destination changed during stage preparation",
            ));
        }
        Ok(())
    }

    /// The published file carries the attributes the old one had.
    fn attributes_published(&self, published: &File) -> Result<(), FsFailure> {
        let Some(expected) = self.attributes_digest else {
            return Ok(());
        };
        if crate::fs::attributes::digest(published)? == expected {
            return Ok(());
        }
        Err(failure(
            FsFailureKind::Conflict,
            "published extended attributes changed before acknowledgment",
        ))
    }
}

fn open(parent: &Parent, name: &OsStr) -> Result<Option<File>, FsFailure> {
    use rustix::fs::{Mode, OFlags};
    match parent.files.open_at(
        &parent.file,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(file) => Ok(Some(File::from(file))),
        Err(error) if error == rustix::io::Errno::NOENT => Ok(None),
        Err(error) => Err(io_failure(error.into())),
    }
}

fn present(file: &mut Option<File>) -> Result<&mut File, FsFailure> {
    file.as_mut()
        .ok_or_else(|| failure(FsFailureKind::Conflict, "stored baseline file disappeared"))
}

/// One save, admitted and not yet published.
struct Saving<'a> {
    policy: &'a StorePolicy,
    destination: &'a LocatedObservation,
    intended: [u8; 32],
    token: &'a CancelToken,
}

impl Saving<'_> {
    /// Write the frozen content into the stage, under the old file's metadata.
    fn fill(
        &self,
        current: &Current,
        contents: &ropey::Rope,
        stage: &mut stage::Stage<'_>,
    ) -> Result<(), FsFailure> {
        if write_text(&mut stage.file, contents, self.token, CANCELLED)? != self.intended {
            return Err(failure(
                FsFailureKind::Protocol,
                "stored content digest differs from the admitted digest",
            ));
        }
        #[cfg(test)]
        test_support::check(
            test_support::Fault::Metadata,
            &self.destination.location.path,
        )?;
        if let (Some(metadata), Some(attributes)) = (&current.metadata, &current.attributes) {
            crate::fs::attributes::restore(&stage.file, metadata, attributes)?;
        }
        stage.file.sync_all().map_err(io_failure)?;
        stage.directory.sync_all().map_err(io_failure)?;
        #[cfg(test)]
        test_support::check(
            test_support::Fault::ExternalWrite,
            &self.destination.location.path,
        )?;
        Ok(())
    }

    fn publish(&self, stage: &stage::Stage<'_>, attempt: &mut Attempt) -> Result<(), FsFailure> {
        let parent = stage.parent;
        let name = basename(self.destination)?;
        parent.revalidate()?;
        not_cancelled(self.token, CANCELLED)?;
        attempt.publication = Some(witness(&stage.file, Some(self.intended))?);
        attempt.attempted = true;
        #[cfg(test)]
        test_support::check(
            test_support::Fault::BeforeRename,
            &self.destination.location.path,
        )?;
        if self.policy.force || !self.policy.expect_absent {
            parent.files.rename_at(
                &stage.directory,
                "contents",
                &parent.file,
                name,
                rustix::fs::RenameFlags::empty(),
            )
        } else {
            parent
                .files
                .link_at(&stage.directory, "contents", &parent.file, name)
        }
        .map_err(|error| io_failure(error.into()))?;
        attempt.published = true;
        attempt.acknowledge(
            parent,
            name,
            "store destination was replaced before acknowledgement",
        )?;
        #[cfg(test)]
        test_support::check(
            test_support::Fault::BeforeDirectorySync,
            &self.destination.location.path,
        )?;
        parent.file.sync_all().map_err(io_failure)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::{failure, FsFailure, FsFailureKind};
    use std::cell::Cell;
    use std::path::Path;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Fault {
        Metadata,
        ExternalWrite,
        BeforeRename,
        BeforeDirectorySync,
        /// A refusal (not an I/O failure) at the moment of publication.
        ConflictAtPublication,
    }

    thread_local! {
        static ACTIVE: Cell<Option<Fault>> = const { Cell::new(None) };
    }

    struct Restore(Option<Fault>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.with(|active| active.set(self.0));
        }
    }

    /// Scoped to this test thread, including panic paths; no production
    /// build includes the injector or a fake syscall implementation.
    pub(crate) fn with_fault<T>(point: Fault, work: impl FnOnce() -> T) -> T {
        let old = ACTIVE.with(|active| active.replace(Some(point)));
        let _restore = Restore(old);
        work()
    }

    pub(in crate::fs::local) fn check(point: Fault, path: &Path) -> Result<(), FsFailure> {
        let active = ACTIVE.with(|active| {
            if active.get() == Some(point) {
                active.set(None);
                true
            } else {
                false
            }
        });
        if !active {
            return Ok(());
        }
        if point == Fault::ExternalWrite {
            std::fs::write(path, b"third-party\n").map_err(super::super::io_failure)
        } else if point == Fault::ConflictAtPublication {
            Err(failure(
                FsFailureKind::Conflict,
                "injected conflict at publication",
            ))
        } else {
            Err(failure(
                FsFailureKind::Io,
                "injected native Store syscall failure",
            ))
        }
    }
}
