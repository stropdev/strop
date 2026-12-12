//! What the query model asks of the I/O half's evidence (0063 §2, §4): the
//! project catalog for `repo:` atoms and the symbol index for `kind:` atoms.
//! The model names the questions; strop-picker-io builds the answers from
//! the file system.
use crate::DiskShard;
use std::path::Path;
use std::sync::Arc;
use strop_core::symbol_kind::SymbolKind;

/// The project boundaries one scope's scan observed.
pub trait ProjectFacts: Send + Sync {
    /// Whether the project owning `path` is named `name`. `None` is Unknown
    /// (the scan did not observe an owner), which admits.
    fn repo_matches(&self, path: &Path, name: &str) -> Option<bool>;
    /// The root of the deepest observed project that owns `path`.
    fn project_root(&self, path: &Path) -> Option<&Path>;
}

/// The declarations extracted from a scope's files.
pub trait SymbolEvidence: Send + Sync {
    /// Whether `line` (1-based) lies inside a declaration of one of `kinds`.
    /// `None` is Unknown: no entry, incomplete extraction, no line number.
    fn kind_decides(&self, path: &Path, line: Option<usize>, kinds: &[SymbolKind]) -> Option<bool>;
    /// One immutable disk shard by native path, without pinning the index.
    fn disk_shard(&self, relative: &Path) -> Option<&Arc<DiskShard>>;
}
