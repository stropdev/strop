//! The editor's own protocol files, which are never the user's content.
use std::path::{Component, Path};
use unicode_normalization::UnicodeNormalization;

/// The path names one of the editor's own protocol files — a lock, a
/// save stage or a filesystem-operation stage — in any component.
/// They live beside the user's files and are never the user's content.
pub fn is_protocol_path(path: &Path) -> bool {
    path.components().any(|part| {
        let Component::Normal(name) = part else {
            return false;
        };
        let normalized: String = name
            .to_string_lossy()
            .nfkc()
            .flat_map(char::to_lowercase)
            .collect();
        normalized.starts_with(".strop-lock-")
            || normalized.starts_with(".strop-save-")
            || normalized.starts_with(".strop-fs-")
    })
}
