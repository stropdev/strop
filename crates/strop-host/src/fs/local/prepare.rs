use super::*;
use crate::cap::LocalFs;

fn require_owner(owner: Option<u32>, principal: Option<u32>) -> Result<(), FsFailure> {
    match (owner, principal) {
        (Some(uid), Some(caller)) if uid == caller => Ok(()),
        _ => Err(failure(
            FsFailureKind::Permission,
            "saving requires a file owned by the authenticated user",
        )),
    }
}

/// The operation's two names as they are now, each absent when the operation has none.
struct Ends {
    source: Option<LocatedObservation>,
    destination: Option<LocatedObservation>,
}

impl Ends {
    fn at_source(&self) -> Option<&Observation> {
        self.source.as_ref().and_then(|end| end.value.as_ref())
    }

    fn at_destination(&self) -> Option<&Observation> {
        self.destination.as_ref().and_then(|end| end.value.as_ref())
    }
}

pub fn prepare(
    intent: &OperationIntent,
    allow_occupied: bool,
    environment: &crate::fs::Environment,
    context: &crate::fs::ExecutionContext,
    token: &CancelToken,
) -> Result<PreparedOperation, FsFailure> {
    let files = context.files();
    let ends = observe(files, intent, token)?;
    intended_source(intent, &ends)?;
    match intent.kind {
        OperationKind::Store => admit_store(files, intent, &ends, token)?,
        OperationKind::CreateFile | OperationKind::CreateDirectory => {
            if ends.source.is_some() || ends.destination.is_none() {
                return Err(failure(
                    FsFailureKind::InvalidPath,
                    "creation requires one destination",
                ));
            }
        }
        _ => admit_source(intent, &ends)?,
    }
    admit_destination(intent, &ends, allow_occupied)?;
    let managed_source = managed_trash(files, intent, &ends, environment)?;
    let mut parents = observe_parents(files, intent, &ends, token)?;
    if let Some(root) = &managed_source {
        crate::fs::trash::validate_private_directory(files, &root.path)?;
        if !parents.iter().any(|parent| parent.location == *root) {
            parents.push(LocatedObservation {
                location: root.clone(),
                value: observation::observe(files, &root.path, false, false, token)?,
            });
        }
    }
    if intent.kind == OperationKind::Store {
        store_place(intent, &ends, &parents, context)?;
    }
    let mut capability = context.capability()?;
    capability.trash_root = if intent.kind == OperationKind::Trash {
        let source = ends
            .source
            .as_ref()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "Trash requires a source"))?;
        Some(crate::fs::trash::root_for(
            files,
            &source.location.path,
            environment,
        )?)
    } else {
        managed_source
    };
    Ok(PreparedOperation {
        intent: intent.clone(),
        source: ends.source,
        destination: ends.destination,
        parents,
        dependencies: Vec::new(),
        capability,
    })
}

/// Copying the buffer's text needs no file at the source name.
fn copies_buffer(intent: &OperationIntent) -> bool {
    intent.kind == OperationKind::Copy && intent.copy_version == CopyVersion::Buffer
}

fn observe(
    files: LocalFs,
    intent: &OperationIntent,
    token: &CancelToken,
) -> Result<Ends, FsFailure> {
    let resolve = |location: &ResourceLocation| -> Result<ResourceLocation, FsFailure> {
        Ok(ResourceLocation::local(guard::resolve(
            files,
            guard::local_path(location)?,
        )?))
    };
    let source = intent.source.as_ref().map(resolve).transpose()?;
    let destination = intent.destination.as_ref().map(resolve).transpose()?;
    if source.is_some() && source == destination {
        return Err(failure(
            FsFailureKind::Conflict,
            "source and destination are the same resource",
        ));
    }
    let digest = intent.expected_content.is_some()
        || (intent.kind == OperationKind::Copy && !copies_buffer(intent));
    let stores = intent.kind == OperationKind::Store;
    // Edit admission (Store with a displayed-snapshot condition) digests
    // the destination: admission must prove the edited bytes ARE the
    // stored ones, never trust a name.
    let destination_digest = stores && displays(intent);
    let look = |location: ResourceLocation, digest, attributes| {
        observation::observe(files, &location.path, digest, attributes, token)
            .map(|value| LocatedObservation { location, value })
    };
    Ok(Ends {
        source: source
            .map(|location| look(location, digest, false))
            .transpose()?,
        destination: destination
            .map(|location| look(location, destination_digest, stores))
            .transpose()?,
    })
}

/// The save is conditional on the snapshot a reader was shown.
fn displays(intent: &OperationIntent) -> bool {
    intent
        .store
        .as_ref()
        .is_some_and(|policy| policy.displayed.is_some())
}

/// Store's expected_content names the intended DESTINATION bytes (the
/// frozen save content), verified at effect time — it has no source.
fn intended_source(intent: &OperationIntent, ends: &Ends) -> Result<(), FsFailure> {
    if intent.kind == OperationKind::Store || intent.expected_content.is_none() {
        return Ok(());
    }
    if ends.at_source().and_then(|value| value.digest) != intent.expected_content {
        return Err(failure(
            FsFailureKind::Conflict,
            "source content no longer matches the receipt's intended bytes",
        ));
    }
    Ok(())
}

fn admit_store(
    files: LocalFs,
    intent: &OperationIntent,
    ends: &Ends,
    token: &CancelToken,
) -> Result<(), FsFailure> {
    let policy = intent.store.ok_or_else(|| {
        failure(
            FsFailureKind::Protocol,
            "store intent carries no conditional policy",
        )
    })?;
    if policy.displayed.is_none() && intent.expected_content.is_none() {
        return Err(failure(
            FsFailureKind::Protocol,
            "store requires a displayed baseline or intended content",
        ));
    }
    let (None, Some(destination)) = (&ends.source, &ends.destination) else {
        return Err(failure(
            FsFailureKind::InvalidPath,
            "store requires exactly one destination and no source",
        ));
    };
    let observed = destination.value.as_ref();
    baseline::replaceable(observed)?;
    baseline::same_object(&policy, observed)?;
    if policy.baseline_attributes.is_some()
        && observed.and_then(|value| value.attributes) != policy.baseline_attributes
    {
        return Err(failure(
            FsFailureKind::Conflict,
            "stored file attributes changed since edit admission",
        ));
    }
    if policy.displayed.is_some() && observed.and_then(|value| value.digest) != policy.displayed {
        return Err(failure(
            FsFailureKind::Conflict,
            "displayed snapshot differs from the stored content; refresh before editing",
        ));
    }
    // Admission checks only the displayed bytes; an actual save
    // also retains the prior mtime, even when its content digest
    // is checked independently.
    if intent.expected_content.is_none() {
        return Ok(());
    }
    baseline::unmoved(&policy, observed)?;
    if let Some(content) = baseline::expected_bytes(&policy) {
        // The bytes are read here, for this check only: the prepared
        // observation stays as verification will see it.
        let actual = observation::observe(files, &destination.location.path, true, false, token)?
            .and_then(|value| value.digest);
        if actual != Some(content) {
            return Err(failure(
                FsFailureKind::Conflict,
                "file changed on disk — :w! to force",
            ));
        }
    }
    Ok(())
}

/// A move, a copy or a removal: what may be taken from its name.
fn admit_source(intent: &OperationIntent, ends: &Ends) -> Result<(), FsFailure> {
    let before = ends
        .source
        .as_ref()
        .ok_or_else(|| failure(FsFailureKind::InvalidPath, "operation requires a source"))?;
    let Some(observation) = &before.value else {
        if copies_buffer(intent) {
            return Ok(());
        }
        return Err(failure(FsFailureKind::Conflict, "source no longer exists"));
    };
    if !matches!(observation.kind, EntryKind::File | EntryKind::Directory) {
        return Err(failure(
            FsFailureKind::Unsupported,
            "link and special-file mutations are unsupported",
        ));
    }
    let copies = intent.kind == OperationKind::Copy;
    if !copies && observation.kind == EntryKind::File && observation.links != Some(1) {
        return Err(failure(
            FsFailureKind::Unsupported,
            "hard-linked file mutation requires explicit alias handling",
        ));
    }
    if copies && observation.kind != EntryKind::File {
        return Err(failure(
            FsFailureKind::Unsupported,
            "copy supports regular files, not recursive directories",
        ));
    }
    if observation.kind == EntryKind::Directory
        && ends
            .destination
            .as_ref()
            .is_some_and(|after| after.location.path.starts_with(&before.location.path))
    {
        return Err(failure(
            FsFailureKind::InvalidPath,
            "a directory cannot move into itself",
        ));
    }
    Ok(())
}

/// Whether the operation takes a destination, and that it is vacant.
fn admit_destination(
    intent: &OperationIntent,
    ends: &Ends,
    allow_occupied: bool,
) -> Result<(), FsFailure> {
    match intent.kind {
        OperationKind::Rename | OperationKind::Copy | OperationKind::Restore
            if ends.destination.is_none() =>
        {
            return Err(failure(
                FsFailureKind::InvalidPath,
                "operation requires a destination",
            ))
        }
        OperationKind::Trash | OperationKind::Remove if ends.destination.is_some() => {
            return Err(failure(
                FsFailureKind::InvalidPath,
                "removal does not accept a destination",
            ))
        }
        _ => {}
    }
    // A Store's occupied destination is its own baseline contract (checked
    // on admission); the vacancy refusal protects the create/rename family.
    if ends.at_destination().is_some() && !allow_occupied && intent.kind != OperationKind::Store {
        return Err(failure(
            FsFailureKind::Conflict,
            "destination already exists; overwrite is not authorized",
        ));
    }
    Ok(())
}

/// The native Trash the source is in, for the operations allowed to read from it. Nothing
/// else touches the Trash, and nothing writes into it by name.
fn managed_trash(
    files: LocalFs,
    intent: &OperationIntent,
    ends: &Ends,
    environment: &crate::fs::Environment,
) -> Result<Option<ResourceLocation>, FsFailure> {
    let root_of = |end: &Option<LocatedObservation>| {
        end.as_ref()
            .map(|end| crate::fs::trash::managed_root(files, &end.location.path, environment))
            .transpose()
            .map(Option::flatten)
    };
    let source = root_of(&ends.source)?;
    if source.is_some() && !matches!(intent.kind, OperationKind::Copy | OperationKind::Restore) {
        return Err(failure(
            FsFailureKind::Unsupported,
            "native Trash storage is protected; use its checked restore action",
        ));
    }
    if intent.kind == OperationKind::Restore && source.is_none() {
        return Err(failure(
            FsFailureKind::Unsupported,
            "restore source is not in the captured native Trash profile",
        ));
    }
    if root_of(&ends.destination)?.is_some() {
        return Err(failure(
            FsFailureKind::Unsupported,
            "native Trash storage is not a generic operation destination",
        ));
    }
    Ok(source)
}

fn observe_parents(
    files: LocalFs,
    intent: &OperationIntent,
    ends: &Ends,
    token: &CancelToken,
) -> Result<Vec<LocatedObservation>, FsFailure> {
    let mut parents: Vec<LocatedObservation> = Vec::new();
    for resource in ends
        .source
        .iter()
        .filter(|source| !copies_buffer(intent) || source.value.is_some())
        .chain(ends.destination.iter())
    {
        let path = resource
            .location
            .path
            .parent()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "resource has no parent"))?;
        if parents.iter().any(|parent| parent.location.path == path) {
            continue;
        }
        let value = observation::observe(files, path, false, false, token)?;
        if value
            .as_ref()
            .is_some_and(|value| value.kind != EntryKind::Directory)
        {
            return Err(failure(
                FsFailureKind::InvalidPath,
                "parent is not a directory",
            ));
        }
        parents.push(LocatedObservation {
            location: ResourceLocation::local(path.to_path_buf()),
            value,
        });
    }
    Ok(parents)
}

/// Where a save may land: an existing directory, and a file the user owns when editing it.
fn store_place(
    intent: &OperationIntent,
    ends: &Ends,
    parents: &[LocatedObservation],
    context: &crate::fs::ExecutionContext,
) -> Result<(), FsFailure> {
    // Document saves never synthesize parents (no silent mkdir -p —
    // the local writer's ENOENT), so batch orchestration never sees a
    // store with a missing parent to synthesize.
    if parents.iter().any(|parent| parent.value.is_none()) {
        return Err(failure(
            FsFailureKind::Io,
            "destination's parent directory does not exist",
        ));
    }
    // Edit admission keeps the helper's ownership posture: the file
    // being armed for editing is owned by the worker's principal.
    if displays(intent) {
        let owned = ends.at_destination().and_then(|value| value.uid);
        require_owner(owned, context.capability()?.principal)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_admission_needs_two_known_equal_principals_even_as_root() {
        let caller = crate::fs::ExecutionContext::native(&crate::cap::mint_host_caps())
            .capability()
            .unwrap()
            .principal;
        assert_eq!(caller, Some(rustix::process::geteuid().as_raw()));
        require_owner(caller, caller).unwrap();
        for (owner, principal) in [
            (None, None),
            (caller, None),
            (None, caller),
            (Some(1), Some(0)),
            (Some(0), Some(1)),
        ] {
            assert_eq!(
                require_owner(owner, principal).unwrap_err().kind,
                FsFailureKind::Permission
            );
        }
    }
}
