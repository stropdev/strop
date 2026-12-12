use std::path::PathBuf;

/// Multiple marker families can coexist. package.json alone cannot choose
/// between JavaScript and TypeScript; preserve the existing cold status.
pub const FAMILIES: &[(&[&str], Option<&str>)] = &[
    (&["Cargo.toml"], Some("rust")),
    (&["pyproject.toml", "setup.py"], Some("python")),
    (&["CMakeLists.txt"], Some("cpp")),
    (&["go.mod"], Some("go")),
    (&["package.json"], None),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitBoundary {
    Repository,
    Worktree,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WarmHint {
    Language(String),
    AmbiguousPackage,
}

/// A candidate, never a binding. The existing attach route still owns
/// registry resolution, trust, capabilities and server lifetime.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WarmProject {
    #[serde(with = "strop_core::path_serde")]
    pub root: PathBuf,
    pub hint: WarmHint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Native identity relative to the workspace incarnation owning this scan.
    pub root: PathBuf,
    pub git: Option<GitBoundary>,
    markers: u8,
}

impl Project {
    pub fn new(root: PathBuf, git: Option<GitBoundary>, markers: u8) -> Self {
        Self { root, git, markers }
    }

    /// The marker families observed in the project's directory, as a bit set
    /// over [`FAMILIES`].
    pub fn markers(&self) -> u8 {
        self.markers
    }

    /// The pinned scope itself always has a catalog record; it is not a
    /// project marker unless the walk observed actual project evidence.
    pub fn discovered(&self) -> bool {
        self.git.is_some() || self.markers != 0
    }

    pub fn hints(&self) -> impl Iterator<Item = WarmHint> + '_ {
        FAMILIES
            .iter()
            .enumerate()
            .filter(|(index, _)| self.markers & (1 << index) != 0)
            .map(|(_, (_, language))| {
                language.map_or(WarmHint::AmbiguousPackage, |id| {
                    WarmHint::Language(id.into())
                })
            })
    }

    pub fn proposes_language(&self, language: &str) -> bool {
        FAMILIES
            .iter()
            .enumerate()
            .any(|(i, (_, hint))| self.markers & (1 << i) != 0 && *hint == Some(language))
    }
}
