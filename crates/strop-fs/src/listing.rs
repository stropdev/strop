//! A listed directory and its decoded entries, as data.
use std::path::Path;
use strop_workspace::{DirectorySnapshot, EntryKind, Permissions, ResourceLocation};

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
