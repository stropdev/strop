//! A listed directory and its decoded entries, as data.
use crate::workspace::operation::{FsFailure, FsFailureKind};
use crate::workspace::{
    DirectoryEntry, DirectorySnapshot, EntryKind, EntryName, Filesystem, ListingState, Observation,
    Permissions, ResourceLocation,
};
use std::path::Path;

pub const ENTRY_LIMIT: usize = 100_000;
pub const NAME_BYTES_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ListedDirectory {
    pub snapshot: DirectorySnapshot,
}

/// One directory child as decoded transport data — never a transport type.
/// The client decodes its wire format; the kernel validates and normalizes.
pub struct ObservedEntry {
    pub name: std::ffi::OsString,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub permissions: Option<Permissions>,
}

/// Validate, bound and normalize a detached namespace's decoded listing.
/// The native namespace lists itself through the host kernel; assembling one
/// from decoded data would bypass native observation and is refused.
pub fn assemble(
    location: ResourceLocation,
    source: Vec<ObservedEntry>,
) -> Result<ListedDirectory, FsFailure> {
    if matches!(location.filesystem, Filesystem::Local) {
        return Err(FsFailure::new(
            FsFailureKind::Protocol,
            "the native namespace lists through the kernel, not decoded data",
        ));
    }
    let mut entries = Vec::with_capacity(source.len().min(ENTRY_LIMIT));
    let mut state = ListingState::Complete;
    let mut bytes = 0;
    for entry in source {
        if crate::fs::is_protocol_path(Path::new(&entry.name)) {
            continue;
        }
        bytes += entry.name.as_encoded_bytes().len();
        if entries.len() == ENTRY_LIMIT || bytes > NAME_BYTES_LIMIT {
            state = ListingState::Limited {
                limit: entries.len(),
            };
            break;
        }
        let mut observation = Observation::unknown(entry.kind);
        observation.size = entry.size;
        observation.permissions = entry.permissions;
        entries.push(DirectoryEntry {
            name: EntryName::new(entry.name.into())
                .map_err(|error| FsFailure::new(FsFailureKind::Protocol, error.to_string()))?,
            observation,
            error: None,
        });
    }
    sort_entries(&mut entries)?;
    Ok(ListedDirectory {
        snapshot: DirectorySnapshot {
            location,
            entries: entries.into(),
            state,
        },
    })
}

pub fn sort_entries(entries: &mut [DirectoryEntry]) -> Result<(), FsFailure> {
    let mut seen = std::collections::HashSet::with_capacity(entries.len());
    if entries.iter().any(|entry| !seen.insert(&entry.name)) {
        return Err(FsFailure::new(
            FsFailureKind::Protocol,
            "directory listing contains duplicate native names",
        ));
    }
    drop(seen);
    entries.sort_unstable_by(|a, b| {
        let group =
            |entry: &DirectoryEntry| usize::from(entry.observation.kind != EntryKind::Directory);
        group(a).cmp(&group(b)).then_with(|| a.name.cmp(&b.name))
    });
    Ok(())
}

pub fn parent(location: &ResourceLocation) -> Option<ResourceLocation> {
    location
        .path
        .parent()
        .filter(|path| *path != Path::new(""))
        .map(|path| ResourceLocation {
            filesystem: location.filesystem.clone(),
            path: path.to_path_buf(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn at(path: &str) -> ResourceLocation {
        ResourceLocation::local(PathBuf::from(path))
    }

    #[test]
    fn the_parent_of_a_nested_path_is_the_directory_above_on_the_same_filesystem() {
        assert_eq!(parent(&at("/a/b/c")), Some(at("/a/b")));
        assert_eq!(parent(&at("a/b")), Some(at("a")));
    }

    #[test]
    fn a_path_with_no_directory_above_has_no_parent() {
        assert_eq!(parent(&at("/")), None, "the root has no parent");
        assert_eq!(parent(&at("name")), None, "an empty parent is not a place");
    }
}
