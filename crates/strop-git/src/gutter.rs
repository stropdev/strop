//! The gutter's two bases (0014 wave 4, #315): the blob HEAD and the index hold for
//! a path, named by object id so a caller can keep their texts across refreshes, and
//! the index read whole only when its file changed. What may be served from a kept
//! copy is the caller's to decide (the engine asks the proved cache); the I/O crate
//! only reads.

use std::collections::HashSet;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::diff::Hunk;

/// Both gutter edges of one buffer: HEAD↔index (staged) and
/// index↔live text (unstaged), keyed by the native index path.
pub struct Gutter {
    pub rel: PathBuf,
    pub unstaged: Vec<Hunk>,
    pub staged: Vec<Hunk>,
    pub untracked: bool,
}

/// A blob's object id: its content, for as long as the id names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlobId([u8; BlobId::LEN]);

impl BlobId {
    /// The length of an object id in bytes (SHA-1).
    pub const LEN: usize = 20;

    /// The id named by `bytes`; `None` unless they are exactly [`BlobId::LEN`] long.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        <[u8; Self::LEN]>::try_from(bytes).ok().map(Self)
    }

    pub fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

/// The index file's stat signature. git and libgit2 both write the index
/// to a lock file and rename it over the old one, so every write gives a
/// new inode, and its time stamps carry nanoseconds: an unchanged stamp
/// is an unchanged file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexStamp {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime: (i64, i64),
    pub ctime: (i64, i64),
}

/// One whole read of the index: each stage-0 path and its blob, plus
/// paths with both conflict sides. No libgit2 handle crosses threads.
pub struct IndexSnapshot {
    /// Every path, back to back.
    paths: Vec<u8>,
    /// `(start, end)` of the path in `paths`, and its blob.
    entries: Vec<(usize, usize, BlobId)>,
    unmerged: HashSet<PathBuf>,
}

impl IndexSnapshot {
    /// A snapshot of `entries` (stage-0 paths as native bytes, with their blobs), in
    /// any order: libgit2 sorts case-folded under `core.ignorecase`, and the lookup is
    /// by exact bytes.
    pub fn new<'a>(
        entries: impl IntoIterator<Item = (&'a [u8], BlobId)>,
        unmerged: HashSet<PathBuf>,
    ) -> Self {
        let mut snapshot = Self {
            paths: Vec::new(),
            entries: Vec::new(),
            unmerged,
        };
        for (path, id) in entries {
            let start = snapshot.paths.len();
            snapshot.paths.extend_from_slice(path);
            snapshot.entries.push((start, snapshot.paths.len(), id));
        }
        let paths = std::mem::take(&mut snapshot.paths);
        let key = |entry: &(usize, usize, BlobId)| paths.get(entry.0..entry.1).unwrap_or_default();
        if !snapshot.entries.is_sorted_by(|a, b| key(a) <= key(b)) {
            snapshot.entries.sort_unstable_by(|a, b| key(a).cmp(key(b)));
        }
        snapshot.paths = paths;
        snapshot
    }

    fn path(&self, entry: &(usize, usize, BlobId)) -> &[u8] {
        self.paths.get(entry.0..entry.1).unwrap_or_default()
    }

    /// Both stage 2 and stage 3 exist: a live file can have Git markers.
    pub fn unmerged(&self, rel: &Path) -> bool {
        self.unmerged.contains(rel)
    }

    /// The blob staged for `rel` (stage 0: a conflicted path has none).
    pub fn blob(&self, rel: &Path) -> Option<BlobId> {
        let wanted = rel.as_os_str().as_bytes();
        let at = self
            .entries
            .binary_search_by(|entry| self.path(entry).cmp(wanted))
            .ok()?;
        self.entries.get(at).map(|entry| entry.2)
    }
}
