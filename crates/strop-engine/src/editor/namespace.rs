//! Namespace dispatch: the local filesystem runs in process
//! ([`LocalFs`]); SSH workspaces list, read and run reviewed file
//! operations over the endpoint's SFTP session ([`remote::RemoteKernel`]).

use strop_core::fs::batch::PreparedBatch;
use strop_core::fs::Environment;
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{
    FsFailure, FsFailureKind, OperationIntent, StepOutcome, StepReceipt, VerifiedOutcome,
};
use strop_core::workspace::{EntryKind, Filesystem, ResourceLocation};

mod local;
mod remote;
pub(crate) use local::LocalFs;
use remote::RemoteKernel;
use strop_core::remote::RemoteClient;

fn failure(kind: FsFailureKind, detail: impl Into<String>) -> FsFailure {
    FsFailure::new(kind, detail)
}

/// The workspace kind of one remote entry kind.
pub(crate) fn entry_kind(kind: strop_core::remote::RemoteEntryKind) -> EntryKind {
    match kind {
        strop_core::remote::RemoteEntryKind::File => EntryKind::File,
        strop_core::remote::RemoteEntryKind::Directory => EntryKind::Directory,
        strop_core::remote::RemoteEntryKind::SymbolicLink => EntryKind::SymbolicLink,
        strop_core::remote::RemoteEntryKind::Fifo => EntryKind::Fifo,
        strop_core::remote::RemoteEntryKind::Socket => EntryKind::Socket,
        strop_core::remote::RemoteEntryKind::BlockDevice => EntryKind::BlockDevice,
        strop_core::remote::RemoteEntryKind::CharacterDevice => EntryKind::CharacterDevice,
        strop_core::remote::RemoteEntryKind::Unknown => EntryKind::Unknown,
    }
}

/// A listed directory plus the connection lease that produced it, when the
/// listing rode an owned remote connection. The lease is client state; the
/// kernel never holds transport handles.
pub(crate) struct Listed {
    pub directory: strop_core::fs::ListedDirectory,
    pub connection: Option<strop_core::remote::ConnectionLease>,
}

/// List one directory in whichever namespace owns it.
pub(crate) fn list(
    local: &LocalFs,
    location: &ResourceLocation,
    client: &strop_core::remote::RemoteClient,
    token: &CancelToken,
) -> Result<Listed, FsFailure> {
    if !location.path.is_absolute() {
        return Err(failure(
            FsFailureKind::InvalidPath,
            "directory scope must be absolute",
        ));
    }
    match &location.filesystem {
        Filesystem::Local => {
            let snapshot = local.list(token, location)?;
            Ok(Listed {
                directory: strop_core::fs::ListedDirectory { snapshot },
                connection: None,
            })
        }
        Filesystem::Remote(endpoint) => {
            let file = strop_core::workspace::RemoteFile::from_path(
                endpoint.clone(),
                location.path.clone(),
            )
            .map_err(|error| failure(FsFailureKind::InvalidPath, error.to_string()))?;
            let listed = client.list(&file.into(), token).map_err(|error| {
                failure(
                    if error.is_cancellation() {
                        FsFailureKind::Cancelled
                    } else {
                        FsFailureKind::Io
                    },
                    error.to_string(),
                )
            })?;
            from_remote(listed)
        }
    }
}

/// Decode one owned remote listing into kernel-validated data. Children that
/// escaped their captured parent are a protocol failure, not a listing.
pub(crate) fn from_remote(
    listed: strop_core::remote::RemoteDirectorySnapshot,
) -> Result<Listed, FsFailure> {
    let location = ResourceLocation::remote(
        listed.directory.endpoint().clone(),
        listed.directory.path().to_path_buf(),
    );
    let mut entries = Vec::with_capacity(listed.entries.len());
    for entry in &listed.entries {
        if entry.file.endpoint() != listed.directory.endpoint()
            || entry.file.path().parent() != Some(listed.directory.path())
        {
            return Err(failure(
                FsFailureKind::Protocol,
                "remote directory child escaped its captured parent",
            ));
        }
        let name =
            entry.file.path().file_name().ok_or_else(|| {
                failure(FsFailureKind::Protocol, "remote child has no native name")
            })?;
        let kind = entry_kind(entry.kind);
        entries.push(strop_core::fs::ObservedEntry {
            name: name.to_owned(),
            kind,
            size: entry.size,
            permissions: entry.permissions.map(|permissions| {
                strop_core::workspace::Permissions::from_mode(u32::from(permissions.bits()))
            }),
        });
    }
    Ok(Listed {
        directory: strop_core::fs::assemble(location, entries)?,
        connection: Some(listed.connection),
    })
}

/// The one namespace a batch covers, or a refusal: one review never mixes
/// namespaces (cross-namespace moves are a separate transfer contract).
fn batch_namespace(locations: impl Iterator<Item = Filesystem>) -> Result<Filesystem, FsFailure> {
    let mut namespaces = locations;
    let Some(first) = namespaces.next() else {
        return Ok(Filesystem::Local);
    };
    if namespaces.any(|namespace| namespace != first) {
        return Err(failure(
            FsFailureKind::Unsupported,
            "one review covers one namespace; split cross-namespace operations",
        ));
    }
    Ok(first)
}

/// Prepare one reviewed batch in its namespace.
pub(crate) fn prepare(
    local: &LocalFs,
    client: &RemoteClient,
    intents: &[OperationIntent],
    environment: &Environment,
    token: &CancelToken,
) -> Result<PreparedBatch, FsFailure> {
    let namespace = batch_namespace(intents.iter().filter_map(|intent| {
        intent
            .location()
            .map(|location| location.filesystem.clone())
    }))?;
    match namespace {
        Filesystem::Local => local.prepare(token, intents, environment),
        Filesystem::Remote(endpoint) => strop_core::fs::batch::prepare(
            &RemoteKernel { client, endpoint },
            intents,
            environment,
            token,
        ),
    }
}

/// Execute one approved batch.
pub(crate) fn execute(
    local: &LocalFs,
    client: &RemoteClient,
    plan: &PreparedBatch,
    contents: &std::collections::HashMap<usize, ropey::Rope>,
    token: &CancelToken,
) -> Vec<StepReceipt> {
    let namespace = batch_namespace(plan.steps.iter().filter_map(|step| {
        step.intent
            .location()
            .map(|location| location.filesystem.clone())
    }));
    match namespace {
        Ok(Filesystem::Local) => local.execute(token, plan, contents),
        Ok(Filesystem::Remote(endpoint)) => strop_core::fs::batch::execute(
            &RemoteKernel { client, endpoint },
            plan,
            contents,
            token,
        ),
        Err(error) => refuse_all(plan, error),
    }
}

fn refuse_all(plan: &PreparedBatch, error: FsFailure) -> Vec<StepReceipt> {
    plan.steps
        .iter()
        .enumerate()
        .map(|(step, operation)| StepReceipt {
            step,
            operation: operation.clone(),
            outcome: StepOutcome::Refused(error.clone()),
        })
        .collect()
}

/// Verify one uncertain step.
pub(crate) fn verify(
    local: &LocalFs,
    client: &RemoteClient,
    receipt: &StepReceipt,
    token: &CancelToken,
) -> Result<VerifiedOutcome, FsFailure> {
    match receipt
        .operation
        .intent
        .location()
        .map(|location| &location.filesystem)
    {
        Some(Filesystem::Local) => local.verify(token, receipt),
        Some(Filesystem::Remote(endpoint)) => strop_core::fs::batch::verify(
            &RemoteKernel {
                client,
                endpoint: endpoint.clone(),
            },
            receipt,
            token,
        ),
        None => Err(failure(
            FsFailureKind::InvalidPath,
            "operation has no resource",
        )),
    }
}
