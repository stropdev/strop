//! A listed directory and its decoded entries, as data.
use crate::workspace::{DirectorySnapshot, EntryKind, Permissions, ResourceLocation};
use std::path::Path;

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
