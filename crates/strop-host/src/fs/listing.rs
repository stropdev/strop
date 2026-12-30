//! Worker-only listing. The native kernel lists its admitted namespace;
//! detached namespaces arrive as decoded entry data for validation and
//! normalization. Only native entry names become child locations.
use crate::cap::LocalFs;
use crate::fs::{failure, io_failure, ExecutionContext, NamespaceView};
use std::path::Path;
pub use strop_core::fs::assemble;
use strop_core::fs::listing::{sort_entries, ENTRY_LIMIT, NAME_BYTES_LIMIT};
use strop_core::fs::ListedDirectory;
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{FsFailure, FsFailureKind};
use strop_core::workspace::{
    DirectoryEntry, DirectorySnapshot, EntryKind, EntryName, ListingState, Observation,
    ResourceLocation,
};

/// List the admitted native namespace. Detached namespaces are identity-only
/// data to this kernel: their listings arrive through the client's transport
/// and are validated by [`assemble`].
pub fn list(
    context: &ExecutionContext,
    location: &ResourceLocation,
    token: &CancelToken,
) -> Result<ListedDirectory, FsFailure> {
    let files = context.files();
    context.admit(location)?;
    if !location.path.is_absolute() {
        return Err(failure(
            FsFailureKind::InvalidPath,
            "directory scope must be absolute",
        ));
    }
    match context.namespace() {
        NamespaceView::Native => list_local(files, location, token),
        namespace => Err(failure(
            FsFailureKind::Unsupported,
            format!(
                "namespace {} is detached from this kernel; list it through its admitted transport",
                namespace.filesystem().label()
            ),
        )),
    }
}

fn list_local(
    files: LocalFs,
    location: &ResourceLocation,
    token: &CancelToken,
) -> Result<ListedDirectory, FsFailure> {
    let reader = files.read_dir(&location.path).map_err(io_failure)?;
    let mut entries = Vec::new();
    let mut state = ListingState::Complete;
    let mut bytes = 0;
    for entry in reader {
        if token.is_cancelled() {
            return Err(failure(
                FsFailureKind::Cancelled,
                "directory read cancelled",
            ));
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                state = ListingState::Failed {
                    message: error.to_string(),
                };
                break;
            }
        };
        let native_name = entry.file_name();
        if crate::fs::guard::reserved(Path::new(&native_name)) {
            continue;
        }
        bytes += native_name.as_encoded_bytes().len();
        if entries.len() == ENTRY_LIMIT || bytes > NAME_BYTES_LIMIT {
            state = ListingState::Limited {
                limit: entries.len(),
            };
            break;
        }
        let name = EntryName::new(native_name.into())
            .map_err(|error| failure(FsFailureKind::Protocol, error.to_string()))?;
        let (observation, error) = match files.symlink_metadata(entry.path()) {
            Ok(metadata) => (crate::fs::observation::metadata(&metadata), None),
            Err(error) => (
                Observation::unknown(entry.file_type().map_or(EntryKind::Unknown, file_kind)),
                Some(error.to_string()),
            ),
        };
        entries.push(DirectoryEntry {
            name,
            observation,
            error,
        });
    }
    sort_entries(&mut entries)?;
    Ok(ListedDirectory {
        snapshot: DirectorySnapshot {
            location: location.clone(),
            entries: entries.into(),
            state,
        },
    })
}

pub(crate) fn file_kind(kind: std::fs::FileType) -> EntryKind {
    if kind.is_dir() {
        return EntryKind::Directory;
    }
    if kind.is_file() {
        return EntryKind::File;
    }
    if kind.is_symlink() {
        return EntryKind::SymbolicLink;
    }
    use std::os::unix::fs::FileTypeExt;
    if kind.is_fifo() {
        return EntryKind::Fifo;
    }
    if kind.is_socket() {
        return EntryKind::Socket;
    }
    if kind.is_block_device() {
        return EntryKind::BlockDevice;
    }
    if kind.is_char_device() {
        return EntryKind::CharacterDevice;
    }
    EntryKind::Unknown
}
