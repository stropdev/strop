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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_protocol_prefix_is_recognised() {
        for name in [".strop-lock-x", ".strop-save-x", ".strop-fs-x"] {
            assert!(is_protocol_path(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn a_protocol_component_anywhere_in_the_path_counts() {
        assert!(is_protocol_path(Path::new("/a/.strop-save-1/b")));
        assert!(is_protocol_path(Path::new("/a/b/.strop-lock-9")));
    }

    #[test]
    fn spelling_variants_are_protocol_files_too() {
        assert!(is_protocol_path(Path::new(".STROP-LOCK-x")));
        // a fullwidth hyphen normalizes (NFKC) to the ASCII one
        assert!(is_protocol_path(Path::new(".strop\u{ff0d}save\u{ff0d}x")));
    }

    #[test]
    fn the_users_files_are_not() {
        for path in [
            "/",
            "",
            "/a/b.txt",
            ".strop-other-x",
            "strop-lock-x",
            ".strop-lock",
            "/a/.strop",
        ] {
            assert!(!is_protocol_path(Path::new(path)), "{path}");
        }
    }
}
