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

/// Hand-stated evidence for the query model's own tests: the model asks the
/// two traits, so its tests answer them from the fixture's ground truth.
#[cfg(test)]
pub(crate) mod fakes {
    use super::{ProjectFacts, SymbolEvidence};
    use crate::DiskShard;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use strop_core::symbol_kind::SymbolKind;

    /// Projects by root; the deepest root enclosing a path owns it, and the
    /// empty root is the scope itself.
    pub(crate) struct FakeProjects(Vec<(PathBuf, String)>);

    impl FakeProjects {
        pub(crate) fn new(projects: &[(&str, &str)]) -> Self {
            Self(
                projects
                    .iter()
                    .map(|(root, name)| (PathBuf::from(root), (*name).to_owned()))
                    .collect(),
            )
        }

        fn owner(&self, path: &Path) -> Option<&(PathBuf, String)> {
            self.0
                .iter()
                .filter(|(root, _)| path.starts_with(root))
                .max_by_key(|(root, _)| root.components().count())
        }
    }

    impl ProjectFacts for FakeProjects {
        fn repo_matches(&self, path: &Path, name: &str) -> Option<bool> {
            Some(self.owner(path)?.1 == name)
        }
        fn project_root(&self, path: &Path) -> Option<&Path> {
            Some(self.owner(path)?.0.as_path())
        }
    }

    /// Declarations by path: `(kind, first line, last line)`, 1-based.
    type Declared = (SymbolKind, usize, usize);

    pub(crate) struct FakeSymbols(HashMap<PathBuf, Vec<Declared>>);

    impl FakeSymbols {
        pub(crate) fn new(files: &[(&str, &[Declared])]) -> Self {
            Self(
                files
                    .iter()
                    .map(|(path, rows)| (PathBuf::from(path), rows.to_vec()))
                    .collect(),
            )
        }
    }

    impl SymbolEvidence for FakeSymbols {
        fn kind_decides(
            &self,
            path: &Path,
            line: Option<usize>,
            kinds: &[SymbolKind],
        ) -> Option<bool> {
            let rows = self.0.get(path)?;
            let line = line?;
            Some(
                rows.iter().any(|(kind, first, last)| {
                    kinds.contains(kind) && *first <= line && line <= *last
                }),
            )
        }
        fn disk_shard(&self, _relative: &Path) -> Option<&Arc<DiskShard>> {
            None
        }
    }
}
