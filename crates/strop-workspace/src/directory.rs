//! Pure directory identity and metadata, shared by local and SSH views.
use crate::ResourceLocation;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// One native child component. Display text never becomes path authority.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryName(PathBuf);
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a directory entry must be one nonempty native name, without NUL or a parent component")]
pub struct EntryNameError;
impl EntryName {
    pub fn new(name: PathBuf) -> Result<Self, EntryNameError> {
        let mut components = name.components();
        if !matches!(components.next(), Some(Component::Normal(_)))
            || components.next().is_some()
            || name.file_name() != Some(name.as_os_str())
            || name.as_os_str().as_encoded_bytes().contains(&0)
        {
            return Err(EntryNameError);
        }
        Ok(Self(name))
    }
    pub fn as_path(&self) -> &Path {
        &self.0
    }
    pub fn display(&self) -> String {
        display_path(&self.0)
    }
}
impl serde::Serialize for EntryName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        strop_core::path_serde::serialize(&self.0, serializer)
    }
}
impl<'de> serde::Deserialize<'de> for EntryName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(strop_core::path_serde::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

/// Lossless display: valid Unicode remains readable; controls, backslashes and
/// invalid native bytes have distinct visible spellings. This is not an input URI.
pub fn display_path(path: &Path) -> String {
    let mut out = String::new();
    for chunk in path.as_os_str().as_encoded_bytes().utf8_chunks() {
        for character in chunk.valid().chars() {
            match character {
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                value
                    if value.is_control()
                        || matches!(value, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
                {
                    out.push_str(&format!("\\u{{{:X}}}", u32::from(value)));
                }
                value => out.push(value),
            }
        }
        for byte in chunk.invalid() {
            out.push_str(&format!("\\x{byte:02X}"));
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum EntryKind {
    File,
    Directory,
    SymbolicLink,
    Fifo,
    Socket,
    BlockDevice,
    CharacterDevice,
    Unknown,
}
impl EntryKind {
    pub const fn marker(self) -> char {
        match self {
            Self::File => '-',
            Self::Directory => 'd',
            Self::SymbolicLink => 'l',
            Self::Fifo => 'p',
            Self::Socket => 's',
            Self::BlockDevice => 'b',
            Self::CharacterDevice => 'c',
            Self::Unknown => '?',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Permissions(u16);
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("permission bits exceed POSIX access and special bits")]
pub struct PermissionBitsError;
impl Permissions {
    pub const fn new(bits: u16) -> Result<Self, PermissionBitsError> {
        if bits & !0o7777 != 0 {
            Err(PermissionBitsError)
        } else {
            Ok(Self(bits))
        }
    }
    pub const fn from_mode(mode: u32) -> Self {
        let [low, high, _, _] = (mode & 0o7777).to_le_bytes();
        Self(u16::from_le_bytes([low, high]))
    }
    pub const fn bits(self) -> u16 {
        self.0
    }
}
impl TryFrom<u16> for Permissions {
    type Error = PermissionBitsError;
    fn try_from(bits: u16) -> Result<Self, Self::Error> {
        Self::new(bits)
    }
}
impl From<Permissions> for u16 {
    fn from(value: Permissions) -> Self {
        value.bits()
    }
}
impl std::fmt::Display for Permissions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (read, write, execute, special, lower, upper) in [
            (0o400, 0o200, 0o100, 0o4000, 's', 'S'),
            (0o040, 0o020, 0o010, 0o2000, 's', 'S'),
            (0o004, 0o002, 0o001, 0o1000, 't', 'T'),
        ] {
            let r = if self.0 & read != 0 { 'r' } else { '-' };
            let w = if self.0 & write != 0 { 'w' } else { '-' };
            let x = match (self.0 & execute != 0, self.0 & special != 0) {
                (true, true) => lower,
                (false, true) => upper,
                (true, false) => 'x',
                (false, false) => '-',
            };
            write!(formatter, "{r}{w}{x}")?;
        }
        Ok(())
    }
}

/// Identity and time observations are facts supplied by the backend, never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ObjectId {
    pub device: u64,
    pub inode: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileTime {
    pub seconds: i64,
    pub nanos: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Observation {
    pub kind: EntryKind,
    pub identity: Option<ObjectId>,
    pub size: Option<u64>,
    pub modified: Option<FileTime>,
    pub changed: Option<FileTime>,
    pub permissions: Option<Permissions>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub links: Option<u64>,
    pub digest: Option<[u8; 32]>,
    /// Bounded xattr-set digest, present only for protected Store
    /// preparation and recovery. Ordinary listings never hash xattrs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributes: Option<[u8; 32]>,
}
impl Observation {
    pub fn unknown(kind: EntryKind) -> Self {
        Self {
            kind,
            identity: None,
            size: None,
            modified: None,
            changed: None,
            permissions: None,
            uid: None,
            gid: None,
            links: None,
            digest: None,
            attributes: None,
        }
    }
    pub fn same_object(&self, other: &Self) -> bool {
        self.identity.is_some() && self.identity == other.identity && self.kind == other.kind
    }
    /// Compare metadata facts separately from an optional content observation.
    pub fn same_metadata(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.identity == other.identity
            && self.size == other.size
            && self.modified == other.modified
            && self.changed == other.changed
            && self.permissions == other.permissions
            && self.uid == other.uid
            && self.gid == other.gid
            && self.links == other.links
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DirectoryEntry {
    pub name: EntryName,
    pub observation: Observation,
    pub error: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ListingState {
    Complete,
    Limited { limit: usize },
    Failed { message: String },
}
impl ListingState {
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Complete)
    }
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DirectorySnapshot {
    pub location: ResourceLocation,
    pub entries: Arc<[DirectoryEntry]>,
    pub state: ListingState,
}
impl DirectorySnapshot {
    pub fn location_of(&self, entry: &DirectoryEntry) -> ResourceLocation {
        ResourceLocation {
            filesystem: self.location.filesystem.clone(),
            path: self.location.path.join(entry.name.as_path()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_native_components_not_paths_or_urls() {
        for rejected in ["", ".", "..", "/absolute", "parent/child", "child/", "a\0b"] {
            assert!(EntryName::new(rejected.into()).is_err());
        }
        for accepted in ["ssh:literal", "-dash", "space name", "line\nbreak", "界"] {
            let name = EntryName::new(accepted.into()).unwrap();
            assert_eq!(name.as_path(), Path::new(accepted));
            assert!(!name.display().contains('\n'));
        }
    }

    fn observed(kind: EntryKind) -> Observation {
        Observation {
            identity: Some(ObjectId {
                device: 1,
                inode: 2,
            }),
            size: Some(3),
            modified: Some(FileTime {
                seconds: 4,
                nanos: 5,
            }),
            changed: Some(FileTime {
                seconds: 6,
                nanos: 7,
            }),
            permissions: Some(Permissions::from_mode(0o644)),
            uid: Some(8),
            gid: Some(9),
            links: Some(10),
            ..Observation::unknown(kind)
        }
    }

    #[test]
    fn display_keeps_text_and_spells_everything_else() {
        assert_eq!(display_path(Path::new("plain é 界")), "plain é 界");
        assert_eq!(display_path(Path::new("a\\b")), "a\\\\b");
        assert_eq!(display_path(Path::new("a\nb\rc\td")), "a\\nb\\rc\\td");
        assert_eq!(display_path(Path::new("a\u{1}b")), "a\\u{1}b");
        assert_eq!(display_path(Path::new("a\u{7f}b")), "a\\u{7F}b");
        // bidirectional overrides and isolates are not controls but never print raw
        assert_eq!(display_path(Path::new("a\u{202e}b")), "a\\u{202E}b");
        assert_eq!(display_path(Path::new("a\u{2066}b")), "a\\u{2066}b");
        assert_eq!(display_path(Path::new("a\u{2069}b")), "a\\u{2069}b");
        assert_eq!(
            display_path(Path::new("a\u{202d}\u{2065}")),
            "a\\u{202D}\u{2065}"
        );
        use std::os::unix::ffi::OsStrExt;
        let invalid = Path::new(std::ffi::OsStr::from_bytes(b"a\xffb\xc3"));
        assert_eq!(display_path(invalid), "a\\xFFb\\xC3");
        assert_eq!(EntryName::new("x y".into()).unwrap().display(), "x y");
    }

    #[test]
    fn permissions_keep_the_twelve_mode_bits() {
        assert_eq!(Permissions::new(0o7777).unwrap().bits(), 0o7777);
        assert_eq!(Permissions::new(0).unwrap().bits(), 0);
        assert_eq!(Permissions::new(0o10000), Err(PermissionBitsError));
        assert_eq!(Permissions::new(0x8000), Err(PermissionBitsError));
        assert_eq!(Permissions::from_mode(0o100644).bits(), 0o644);
        assert_eq!(Permissions::from_mode(0o170000 | 0o7777).bits(), 0o7777);
        assert_eq!(Permissions::from_mode(0o10000).bits(), 0);
        assert_eq!(u16::from(Permissions::from_mode(0o640)), 0o640);
        assert_eq!(Permissions::try_from(0o640).unwrap().bits(), 0o640);
    }

    #[test]
    fn permissions_display_as_ls_does() {
        let show = |mode: u32| Permissions::from_mode(mode).to_string();
        assert_eq!(show(0o000), "---------");
        assert_eq!(show(0o755), "rwxr-xr-x");
        assert_eq!(show(0o640), "rw-r-----");
        assert_eq!(show(0o421), "r---w---x");
        assert_eq!(show(0o4755), "rwsr-xr-x");
        assert_eq!(show(0o4644), "rwSr--r--");
        assert_eq!(show(0o2755), "rwxr-sr-x");
        assert_eq!(show(0o2745), "rwxr-Sr-x");
        assert_eq!(show(0o1777), "rwxrwxrwt");
        assert_eq!(show(0o1666), "rw-rw-rwT");
    }

    #[test]
    fn entry_kinds_have_distinct_markers() {
        let kinds = [
            (EntryKind::File, '-'),
            (EntryKind::Directory, 'd'),
            (EntryKind::SymbolicLink, 'l'),
            (EntryKind::Fifo, 'p'),
            (EntryKind::Socket, 's'),
            (EntryKind::BlockDevice, 'b'),
            (EntryKind::CharacterDevice, 'c'),
            (EntryKind::Unknown, '?'),
        ];
        for (kind, marker) in kinds {
            assert_eq!(kind.marker(), marker);
        }
    }

    #[test]
    fn an_object_is_the_same_only_with_a_known_identity_and_kind() {
        let file = observed(EntryKind::File);
        assert!(file.same_object(&file.clone()));
        // a different size or time is still the same object
        let grown = Observation {
            size: Some(99),
            ..file.clone()
        };
        assert!(file.same_object(&grown));
        // an unknown identity is never the same object, even as itself
        let nameless = Observation::unknown(EntryKind::File);
        assert!(!nameless.same_object(&nameless.clone()));
        // another inode, or the same inode as another kind, is another object
        let moved = Observation {
            identity: Some(ObjectId {
                device: 1,
                inode: 3,
            }),
            ..file.clone()
        };
        assert!(!file.same_object(&moved));
        let other_kind = Observation {
            kind: EntryKind::Directory,
            ..file.clone()
        };
        assert!(!file.same_object(&other_kind));
        let unknown_other = Observation {
            identity: None,
            ..file.clone()
        };
        assert!(!file.same_object(&unknown_other));
    }

    #[test]
    fn metadata_is_the_same_only_when_every_fact_is() {
        let file = observed(EntryKind::File);
        assert!(file.same_metadata(&file.clone()));
        let time = |seconds| Some(FileTime { seconds, nanos: 0 });
        let changes: [Observation; 9] = [
            Observation {
                kind: EntryKind::Directory,
                ..file.clone()
            },
            Observation {
                identity: None,
                ..file.clone()
            },
            Observation {
                size: Some(30),
                ..file.clone()
            },
            Observation {
                modified: time(40),
                ..file.clone()
            },
            Observation {
                changed: time(60),
                ..file.clone()
            },
            Observation {
                permissions: Some(Permissions::from_mode(0o600)),
                ..file.clone()
            },
            Observation {
                uid: Some(80),
                ..file.clone()
            },
            Observation {
                gid: Some(90),
                ..file.clone()
            },
            Observation {
                links: Some(100),
                ..file.clone()
            },
        ];
        for changed in &changes {
            assert!(!file.same_metadata(changed), "{changed:?}");
            assert!(!changed.same_metadata(&file), "{changed:?}");
        }
        // a content digest is a separate observation
        let digested = Observation {
            digest: Some([7; 32]),
            ..file.clone()
        };
        assert!(file.same_metadata(&digested));
    }

    #[test]
    fn only_a_complete_listing_is_complete() {
        assert!(ListingState::Complete.is_complete());
        assert!(!ListingState::Limited { limit: 10 }.is_complete());
        assert!(!ListingState::Failed {
            message: "gone".into()
        }
        .is_complete());
    }
}
