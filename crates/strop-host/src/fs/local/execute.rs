use super::*;
use crate::cap::LocalFs;
use outcome::publication_error;
use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
fn parent_expected<'a>(
    operation: &'a PreparedOperation,
    parent: &'a LocatedObservation,
    receipts: &'a [StepReceipt],
) -> Option<&'a Observation> {
    if let Some(value) = &parent.value {
        return Some(value);
    }
    operation.dependencies.iter().find_map(|step| {
        receipts
            .iter()
            .find(|receipt| receipt.step == *step)
            .and_then(|receipt| {
                if receipt.operation.destination.as_ref()?.location != parent.location {
                    return None;
                }
                match &receipt.outcome {
                    StepOutcome::Committed {
                        destination_after, ..
                    } => destination_after.as_ref(),
                    _ => None,
                }
            })
    })
}
pub fn execute(
    operation: &PreparedOperation,
    contents: Option<&ropey::Rope>,
    receipts: &[StepReceipt],
    context: &crate::fs::ExecutionContext,
    token: &CancelToken,
) -> StepOutcome {
    let mut locks = Vec::new();
    let mut outcome =
        match execute_checked(operation, contents, receipts, context, token, &mut locks) {
            Ok(outcome) => outcome,
            Err(error) if error.kind == FsFailureKind::Cancelled => StepOutcome::Cancelled {
                detail: error.detail,
            },
            Err(error) => StepOutcome::Refused(error),
        };
    for lock in locks {
        if let Err(error) = lock.release() {
            let warning = format!("operation lock release failed: {error}");
            match &mut outcome {
                StepOutcome::Committed { warnings, .. } => warnings.push(warning),
                StepOutcome::Refused(error) => error.detail.push_str(&format!("; {warning}")),
                StepOutcome::Cancelled { detail } | StepOutcome::Unconfirmed { detail, .. } => {
                    detail.push_str(&format!("; {warning}"));
                }
            }
        }
    }
    outcome
}
fn execute_checked(
    operation: &PreparedOperation,
    contents: Option<&ropey::Rope>,
    receipts: &[StepReceipt],
    context: &crate::fs::ExecutionContext,
    token: &CancelToken,
    locks: &mut Vec<NameLock>,
) -> Result<StepOutcome, FsFailure> {
    let files = context.files();
    not_cancelled(token, CANCELLED)?;
    if (copies_buffer(operation) || operation.intent.kind == OperationKind::Store)
        != contents.is_some()
    {
        return Err(failure(
            FsFailureKind::Protocol,
            "snapshot does not match the approved content version",
        ));
    }
    let current = context.capability()?;
    if operation.capability.principal != current.principal
        || operation.capability.incarnation != current.incarnation
    {
        return Err(failure(
            FsFailureKind::Conflict,
            "prepared process/principal capability changed",
        ));
    }
    same_names(files, operation)?;
    let step = Step {
        files,
        operation,
        parents: hold_parents(files, operation, receipts)?,
    };
    step.lock_names(locks)?;
    step.same_source(token)?;
    step.vacant_destination(receipts)?;
    let restore_info = if operation.intent.kind == OperationKind::Restore {
        crate::fs::trash::prepare_restore(files, operation)?
    } else {
        None
    };
    for lock in locks.iter() {
        lock.revalidate()?;
    }
    for parent in &step.parents {
        parent.revalidate()?;
    }
    not_cancelled(token, CANCELLED)?;
    let effect = match operation.intent.kind {
        OperationKind::CreateFile => step.create_file()?,
        OperationKind::CreateDirectory => step.create_directory()?,
        OperationKind::Rename | OperationKind::Restore => step.rename()?,
        OperationKind::Remove => step.remove(token)?,
        OperationKind::Copy => return step.copy(contents, token),
        OperationKind::Trash => {
            return crate::fs::trash::execute(files, operation, context.wall(), token)
        }
        OperationKind::Store => {
            let destination = step.destination("missing store destination")?;
            return store::store(
                operation,
                contents,
                destination,
                step.parent_of(destination)?,
                token,
            );
        }
    };
    match effect {
        Effect::Settled(outcome) => Ok(*outcome),
        Effect::Applied(applied) => step.commit(applied, restore_info),
    }
}

const CANCELLED: &str = "cancelled before publication";

/// Copying the buffer's text needs no file at the source name.
fn copies_buffer(operation: &PreparedOperation) -> bool {
    operation.intent.kind == OperationKind::Copy
        && operation.intent.copy_version == CopyVersion::Buffer
}

/// Both names still resolve to the places they did when the operation was prepared.
fn same_names(files: LocalFs, operation: &PreparedOperation) -> Result<(), FsFailure> {
    let intent = &operation.intent;
    for (input, observed) in [
        (intent.source.as_ref(), operation.source.as_ref()),
        (intent.destination.as_ref(), operation.destination.as_ref()),
    ] {
        let (Some(input), Some(observed)) = (input, observed) else {
            continue;
        };
        if input.filesystem != observed.location.filesystem
            || guard::resolve(files, guard::local_path(input)?)? != observed.location.path
        {
            return Err(failure(
                FsFailureKind::Conflict,
                "a logical path alias or namespace changed since preparation",
            ));
        }
    }
    Ok(())
}

fn hold_parents(
    files: LocalFs,
    operation: &PreparedOperation,
    receipts: &[StepReceipt],
) -> Result<Vec<Parent>, FsFailure> {
    let mut parents = Vec::new();
    for expected in &operation.parents {
        let held = Parent::open(files, guard::local_path(&expected.location)?)?;
        let expected = parent_expected(operation, expected, receipts).ok_or_else(|| {
            failure(
                FsFailureKind::Conflict,
                "a required parent creation did not commit",
            )
        })?;
        if expected.identity != Some(held.identity) {
            return Err(failure(
                FsFailureKind::Conflict,
                "parent changed since preparation",
            ));
        }
        parents.push(held);
    }
    Ok(parents)
}

fn name(resource: &LocatedObservation) -> Result<&OsStr, FsFailure> {
    resource
        .location
        .path
        .file_name()
        .ok_or_else(|| failure(FsFailureKind::InvalidPath, "resource has no basename"))
}

/// What the system call left behind.
enum Effect {
    /// The outcome is known: refused, or possibly done.
    Settled(Box<StepOutcome>),
    Applied(Applied),
}

#[derive(Default)]
struct Applied {
    publication: Option<PublicationWitness>,
    /// Hold created and removed objects until their final pathname observation, so unlink and
    /// inode reuse cannot substitute a different object before acknowledgement.
    _held: Option<File>,
    /// Protocol locks retired from a directory before it was removed.
    retired_locks: usize,
}

/// An operation whose parent directories are open and checked.
struct Step<'a> {
    files: LocalFs,
    operation: &'a PreparedOperation,
    parents: Vec<Parent>,
}

impl Step<'_> {
    fn source(&self, missing: &'static str) -> Result<&LocatedObservation, FsFailure> {
        self.operation
            .source
            .as_ref()
            .ok_or_else(|| failure(FsFailureKind::Protocol, missing))
    }

    fn destination(&self, missing: &'static str) -> Result<&LocatedObservation, FsFailure> {
        self.operation
            .destination
            .as_ref()
            .ok_or_else(|| failure(FsFailureKind::Protocol, missing))
    }

    fn parent_of(&self, resource: &LocatedObservation) -> Result<&Parent, FsFailure> {
        self.parents
            .iter()
            .find(|parent| Some(parent.path.as_path()) == resource.location.path.parent())
            .ok_or_else(|| failure(FsFailureKind::Protocol, "prepared parent is missing"))
    }

    fn uncertain(
        &self,
        detail: impl std::fmt::Display,
        publication: Option<PublicationWitness>,
    ) -> Effect {
        Effect::Settled(Box::new(uncertain(
            self.files,
            self.operation,
            detail.to_string(),
            publication,
        )))
    }

    /// Lock every name the operation touches, in path order.
    fn lock_names(&self, locks: &mut Vec<NameLock>) -> Result<(), FsFailure> {
        let mut resources: Vec<_> = self
            .operation
            .source
            .iter()
            .filter(|source| !copies_buffer(self.operation) || source.value.is_some())
            .chain(self.operation.destination.iter())
            .collect();
        resources.sort_by(|a, b| a.location.path.cmp(&b.location.path));
        resources.dedup_by(|a, b| a.location == b.location);
        for resource in resources {
            locks.push(match self.trash_of(resource) {
                Some(root) => {
                    let parent = self
                        .parents
                        .iter()
                        .find(|parent| parent.path == root.path)
                        .ok_or_else(|| {
                            failure(
                                FsFailureKind::Protocol,
                                "native Trash coordination parent is missing",
                            )
                        })?;
                    NameLock::acquire(parent, resource.location.path.as_os_str())?
                }
                None => {
                    let name = name(resource)?;
                    NameLock::acquire(self.parent_of(resource)?, name)?
                }
            });
        }
        Ok(())
    }

    /// The native Trash a source is read from, which coordinates its own names.
    fn trash_of(&self, resource: &LocatedObservation) -> Option<&ResourceLocation> {
        let reads_trash = matches!(
            self.operation.intent.kind,
            OperationKind::Copy | OperationKind::Restore
        ) && self
            .operation
            .source
            .as_ref()
            .is_some_and(|source| source.location == resource.location);
        self.operation
            .capability
            .trash_root
            .as_ref()
            .filter(|_| reads_trash)
    }

    fn same_source(&self, token: &CancelToken) -> Result<(), FsFailure> {
        let Some(source) = &self.operation.source else {
            return Ok(());
        };
        let before = source.value.as_ref();
        let actual = observation::observe(
            self.files,
            &source.location.path,
            before.is_some_and(|value| value.digest.is_some()),
            before.is_some_and(|value| value.attributes.is_some()),
            token,
        )?;
        if actual != source.value {
            return Err(failure(
                FsFailureKind::Conflict,
                "source changed since preparation",
            ));
        }
        if source.value.is_some() {
            let parent = self.parent_of(source)?;
            parent.exact_existing_name(
                source
                    .location
                    .path
                    .file_name()
                    .ok_or_else(|| failure(FsFailureKind::InvalidPath, "source has no basename"))?,
            )?;
        }
        Ok(())
    }

    /// A Store's occupation/baseline contract is its own (the document
    /// save semantics); the review batch's vacancy rule is for the
    /// create/rename family it protects.
    fn vacant_destination(&self, receipts: &[StepReceipt]) -> Result<(), FsFailure> {
        let Some(destination) = self
            .operation
            .destination
            .as_ref()
            .filter(|_| self.operation.intent.kind != OperationKind::Store)
        else {
            return Ok(());
        };
        if observation::stat(self.files, &destination.location.path)?.is_some() {
            return Err(failure(
                FsFailureKind::Conflict,
                "destination is occupied; no overwrite",
            ));
        }
        let Some(expected) = &destination.value else {
            return Ok(());
        };
        let moved_away = |receipt: &StepReceipt| {
            receipt.outcome.is_committed()
                && receipt.operation.source.as_ref().is_some_and(|source| {
                    source.location == destination.location
                        && source
                            .value
                            .as_ref()
                            .is_some_and(|source| source.same_object(expected))
                })
        };
        if self.operation.dependencies.iter().any(|step| {
            receipts
                .iter()
                .any(|receipt| receipt.step == *step && moved_away(receipt))
        }) {
            return Ok(());
        }
        Err(failure(
            FsFailureKind::Conflict,
            "destination vacancy was not established by this plan",
        ))
    }

    fn create_file(&self) -> Result<Effect, FsFailure> {
        let destination = self.destination("missing creation destination")?;
        let parent = self.parent_of(destination)?;
        let file = match parent.files.open_at(
            &parent.file,
            name(destination)?,
            OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o666),
        ) {
            Ok(file) => File::from(file),
            Err(error) => return Ok(self.not_published(io_failure(error.into()), None)),
        };
        Ok(self.created(file, Some(Sha256::digest([]).into())))
    }

    fn create_directory(&self) -> Result<Effect, FsFailure> {
        let destination = self.destination("missing creation destination")?;
        let parent = self.parent_of(destination)?;
        if let Err(error) =
            parent
                .files
                .create_dir_at(&parent.file, name(destination)?, Mode::from_raw_mode(0o777))
        {
            return Ok(self.not_published(io_failure(error.into()), None));
        }
        let file = match parent.files.open_at(
            &parent.file,
            name(destination)?,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(file) => File::from(file),
            Err(error) => return Ok(self.uncertain(error, None)),
        };
        Ok(self.created(file, None))
    }

    /// Witness and synchronize the object just created.
    fn created(&self, file: File, content: Option<[u8; 32]>) -> Effect {
        let publication = match witness(&file, content) {
            Ok(value) => Some(value),
            Err(error) => return self.uncertain(error, None),
        };
        if let Err(error) = file.sync_all() {
            return self.uncertain(error, publication);
        }
        Effect::Applied(Applied {
            publication,
            _held: Some(file),
            retired_locks: 0,
        })
    }

    fn rename(&self) -> Result<Effect, FsFailure> {
        let source = self.source("missing rename source")?;
        let destination = self.destination("missing rename destination")?;
        let source_parent = self.parent_of(source)?;
        let source_name = name(source)?;
        let approved = source
            .value
            .as_ref()
            .ok_or_else(|| failure(FsFailureKind::Conflict, "rename source is absent"))?;
        let file = guard::pin_identity(source_parent, source_name, approved)?;
        let movement_error = match source_parent
            .files
            .rename_at(
                &source_parent.file,
                source_name,
                &self.parent_of(destination)?.file,
                name(destination)?,
                RenameFlags::NOREPLACE,
            )
            .map_err(rename_error)
        {
            Ok(()) => None,
            Err(error) if error.kind != FsFailureKind::Io => {
                return Ok(Effect::Settled(Box::new(StepOutcome::Refused(error))))
            }
            Err(error) => Some(error),
        };
        let publication = match witness(&file, approved.digest) {
            Ok(owned) => Some(owned),
            Err(error) => {
                return Ok(self.uncertain(
                    format!("move publication version unavailable: {error}"),
                    None,
                ))
            }
        };
        Ok(match movement_error {
            Some(error) => self.not_published(error, publication),
            None => Effect::Applied(Applied {
                publication,
                _held: Some(file),
                retired_locks: 0,
            }),
        })
    }

    fn copy(
        &self,
        contents: Option<&ropey::Rope>,
        token: &CancelToken,
    ) -> Result<StepOutcome, FsFailure> {
        let source = self.source("missing copy source")?;
        let destination = self.destination("missing copy destination")?;
        let source_parent = match &source.value {
            Some(_) => Some(self.parent_of(source)?),
            None => None,
        };
        copy::copy(
            self.operation,
            source,
            destination,
            source_parent,
            self.parent_of(destination)?,
            contents,
            token,
        )
    }

    fn remove(&self, token: &CancelToken) -> Result<Effect, FsFailure> {
        let source = self.source("missing removal source")?;
        let parent = self.parent_of(source)?;
        let source_name = name(source)?;
        let directory = source
            .value
            .as_ref()
            .filter(|source| source.kind == EntryKind::Directory);
        let (applied, flags) = match directory {
            Some(approved) => {
                let (directory, retired_locks) =
                    guard::prune_directory_locks(parent, source_name, approved, token)?;
                let applied = Applied {
                    publication: None,
                    _held: Some(directory),
                    retired_locks,
                };
                (applied, AtFlags::REMOVEDIR)
            }
            None => (Applied::default(), AtFlags::empty()),
        };
        let retired = applied.retired_locks;
        if token.is_cancelled() {
            return Err(failure(FsFailureKind::Cancelled, format!("removal cancelled before publication; {retired} protocol lock removals confirmed")));
        }
        let Err(error) = parent.files.unlink_at(&parent.file, source_name, flags) else {
            return Ok(Effect::Applied(applied));
        };
        let mut failure = if error == rustix::io::Errno::NOTEMPTY {
            failure(
                FsFailureKind::Unsupported,
                "non-empty directory removal is not authorized",
            )
        } else {
            io_failure(error.into())
        };
        if retired > 0 {
            failure
                .detail
                .push_str(&format!("; {retired} captured protocol locks retired"));
        }
        Ok(self.not_published(failure, None))
    }

    fn not_published(&self, error: FsFailure, publication: Option<PublicationWitness>) -> Effect {
        Effect::Settled(Box::new(publication_error(
            self.files,
            self.operation,
            error,
            publication,
        )))
    }

    /// Synchronize the directories, then report what is at the names.
    fn commit(
        &self,
        applied: Applied,
        restore_info: Option<crate::fs::trash::Info>,
    ) -> Result<StepOutcome, FsFailure> {
        for parent in &self.parents {
            if let Err(error) = parent
                .file
                .sync_all()
                .map_err(io_failure)
                .and_then(|_| parent.revalidate())
            {
                return Ok(uncertain(
                    self.files,
                    self.operation,
                    error.to_string(),
                    applied.publication,
                ));
            }
        }
        let mut warnings: Vec<_> = restore_info
            .and_then(|info| info.remove().err())
            .map(|error| format!("restored data; Trash metadata cleanup failed: {error}"))
            .into_iter()
            .collect();
        if applied.retired_locks > 0 {
            warnings.push(format!(
                "retired {} quiescent protocol locks before empty-directory removal",
                applied.retired_locks
            ));
        }
        committed(self.files, self.operation, warnings, applied.publication)
    }
}
