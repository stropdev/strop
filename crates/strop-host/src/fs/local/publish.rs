//! A staged publication's progress, and the outcome it amounts to: shared by the file copy and
//! the document save, which differ only in what they check before they publish.
use super::*;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::io::Write;

#[derive(Default)]
pub(super) struct Attempt {
    /// Set before the publishing system call: a failure after it must never
    /// be misclassified as a proven pre-commit refusal.
    pub(super) attempted: bool,
    pub(super) published: bool,
    pub(super) publication: Option<PublicationWitness>,
    /// The published object, once its public name was seen to name it.
    public_file: Option<File>,
}

impl Attempt {
    /// Pin the object now at `name` and check that it is the one published.
    ///
    /// A public-path O_PATH handle needs no read permission and keeps the
    /// inode alive while the private NFS dentry is closed and unlinked.
    pub(super) fn acknowledge(
        &mut self,
        parent: &Parent,
        name: &OsStr,
        replaced: &'static str,
    ) -> Result<(), FsFailure> {
        use rustix::fs::{Mode, OFlags};
        let file = parent
            .files
            .open_at(
                &parent.file,
                name,
                OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map(File::from)
            .map_err(|error| io_failure(error.into()))?;
        let observed = witness(&file, self.content())?;
        if self
            .publication
            .is_none_or(|owned| owned.identity != observed.identity)
        {
            return Err(failure(FsFailureKind::Conflict, replaced));
        }
        self.publication = Some(observed);
        self.public_file = Some(file);
        Ok(())
    }

    /// What `work` achieved. `sound` inspects a published file before its
    /// stage is removed; its failure leaves the outcome unconfirmed.
    pub(super) fn settle(
        mut self,
        operation: &PreparedOperation,
        work: Result<(), FsFailure>,
        stage: stage::Stage<'_>,
        sound: impl FnOnce(&File) -> Result<(), FsFailure>,
    ) -> Result<StepOutcome, FsFailure> {
        let files = stage.parent.files;
        if let Err(error) = &work {
            if self.may_be_public(error) {
                return Ok(self.retained(operation, error, stage));
            }
        }
        let sound = if self.published {
            sound(&stage.file)
        } else {
            Ok(())
        };
        let cleanup = stage.cleanup();
        if let Some(file) = &self.public_file {
            self.publication = match witness(file, self.content()) {
                Ok(value) => Some(value),
                Err(error) => {
                    return Ok(uncertain(
                        files,
                        operation,
                        format!("{error}; cleanup: {cleanup:?}"),
                        None,
                    ))
                }
            };
        }
        if let Err(error) = sound {
            return Ok(uncertain(
                files,
                operation,
                error.to_string(),
                self.publication,
            ));
        }
        let leftover = |error: FsFailure| error.to_string();
        match work {
            Ok(()) => committed(
                files,
                operation,
                cleanup.err().map(leftover).into_iter().collect(),
                self.publication,
            ),
            Err(error) if self.published => Ok(uncertain(
                files,
                operation,
                format!("{error}; cleanup: {cleanup:?}"),
                self.publication,
            )),
            Err(error) => Err(failure(
                error.kind,
                format!(
                    "{}{}",
                    error.detail,
                    cleanup
                        .err()
                        .map(|error| format!("; {error}"))
                        .unwrap_or_default()
                ),
            )),
        }
    }

    fn content(&self) -> Option<[u8; 32]> {
        self.publication.and_then(|owned| owned.content)
    }

    /// The new name may exist without having been acknowledged.
    fn may_be_public(&self, error: &FsFailure) -> bool {
        self.public_file.is_none()
            && (self.published || (self.attempted && error.kind == FsFailureKind::Io))
    }

    /// Leave the private stage in place as the evidence of an uncertain publication.
    fn retained(
        mut self,
        operation: &PreparedOperation,
        error: &FsFailure,
        stage: stage::Stage<'_>,
    ) -> StepOutcome {
        if let Some(owned) = self.publication {
            self.publication = witness(&stage.file, owned.content).ok();
        }
        let files = stage.parent.files;
        let path = ResourceLocation::local(stage.parent.path.join(&stage.name)).label();
        stage.retain();
        uncertain(
            files,
            operation,
            format!("{error}; private bookkeeping retained at {path}"),
            self.publication,
        )
    }
}

/// Write the frozen text, chunk by chunk, and return its digest.
pub(super) fn write_text(
    file: &mut File,
    text: &ropey::Rope,
    token: &CancelToken,
    cancelled: &'static str,
) -> Result<[u8; 32], FsFailure> {
    let mut digest = Sha256::new();
    for chunk in text.chunks() {
        not_cancelled(token, cancelled)?;
        file.write_all(chunk.as_bytes()).map_err(io_failure)?;
        digest.update(chunk.as_bytes());
    }
    Ok(digest.finalize().into())
}
