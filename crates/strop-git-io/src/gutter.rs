//! The gutter's two bases (0014 wave 4, #315): the blob HEAD and the
//! index hold for a path, named by object id so a caller can keep their
//! texts across refreshes, and the index read whole only when its file
//! changed. What may be served from a kept copy is the caller's to
//! decide (the engine asks the proved cache); this module only reads.

use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::repo::{gutter_from_contents, Repo};
use strop_git::GitError;
use strop_git::Hunk;

/// Both gutter edges of one buffer: HEAD↔index (staged) and
/// index↔live text (unstaged), keyed by the native index path.
pub struct Gutter {
    pub rel: PathBuf,
    pub unstaged: Vec<Hunk>,
    pub staged: Vec<Hunk>,
    pub untracked: bool,
}

impl Gutter {
    /// The gutter of `text` against the two bases' contents; `None` is
    /// a base that does not hold the path.
    pub fn from_bases(
        rel: PathBuf,
        head: Option<&str>,
        index: Option<&str>,
        text: &str,
    ) -> Result<Self, GitError> {
        let (unstaged, staged, untracked) = gutter_from_contents(head, index, text, &rel)?;
        Ok(Self {
            rel,
            unstaged,
            staged,
            untracked,
        })
    }
}

/// A blob's object id: its content, for as long as the id names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlobId(git2::Oid);

/// The index file's stat signature. git and libgit2 both write the index
/// to a lock file and rename it over the old one, so every write gives a
/// new inode, and its time stamps carry nanoseconds: an unchanged stamp
/// is an unchanged file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexStamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

/// One whole read of the index: each stage-0 path and its blob, owned
/// (libgit2's index handle may not cross threads), sorted by path bytes.
pub struct IndexSnapshot {
    /// Every path, back to back.
    paths: Vec<u8>,
    /// `(start, end)` of the path in `paths`, and its blob.
    entries: Vec<(usize, usize, git2::Oid)>,
}

impl IndexSnapshot {
    fn path(&self, entry: &(usize, usize, git2::Oid)) -> &[u8] {
        &self.paths[entry.0..entry.1]
    }

    /// The blob staged for `rel` (stage 0: a conflicted path has none).
    pub fn blob(&self, rel: &Path) -> Option<BlobId> {
        let wanted = rel.as_os_str().as_bytes();
        let at = self
            .entries
            .binary_search_by(|entry| self.path(entry).cmp(wanted))
            .ok()?;
        Some(BlobId(self.entries[at].2))
    }

    /// How many stage-0 entries the index holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Where an index entry's flags keep its merge stage (`GIT_INDEX_ENTRY_STAGESHIFT`).
const STAGE_SHIFT: u16 = 12;
const STAGE_MASK: u16 = 0x3;

fn native(op: &str, error: impl std::fmt::Display) -> GitError {
    GitError::Native(format!("{op}: {error}"))
}

impl Repo {
    /// The index file's signature now; `None` when there is no index file
    /// (a repository nothing was ever added to). Take it before
    /// [`Repo::read_index`]: a write between the two then reads newer than
    /// its stamp, and the next stamp differs.
    pub fn index_stamp(&self) -> Result<Option<IndexStamp>, GitError> {
        let path = self.git_dir().join("index");
        match std::fs::metadata(&path) {
            Ok(meta) => Ok(Some(IndexStamp {
                dev: meta.dev(),
                ino: meta.ino(),
                size: meta.size(),
                mtime: (meta.mtime(), meta.mtime_nsec()),
                ctime: (meta.ctime(), meta.ctime_nsec()),
            })),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(native("stat index", error)),
        }
    }

    /// Read the whole index from disk, never a copy libgit2 kept.
    pub fn read_index(&self) -> Result<IndexSnapshot, GitError> {
        let mut index = self.inner.index().map_err(|e| native("open index", e))?;
        index.read(true).map_err(|e| native("reload index", e))?;
        let mut snapshot = IndexSnapshot {
            paths: Vec::new(),
            entries: Vec::with_capacity(index.len()),
        };
        for entry in index.iter() {
            if (entry.flags >> STAGE_SHIFT) & STAGE_MASK != 0 {
                continue; // a conflict's sides: no staged blob
            }
            let start = snapshot.paths.len();
            snapshot.paths.extend_from_slice(&entry.path);
            snapshot
                .entries
                .push((start, snapshot.paths.len(), entry.id));
        }
        // libgit2 sorts case-folded under core.ignorecase; the lookup is
        // by exact bytes
        let paths = &snapshot.paths;
        let key = |entry: &(usize, usize, git2::Oid)| &paths[entry.0..entry.1];
        if !snapshot.entries.is_sorted_by(|a, b| key(a) <= key(b)) {
            snapshot.entries.sort_unstable_by(|a, b| key(a).cmp(key(b)));
        }
        Ok(snapshot)
    }

    /// The blob HEAD's tree holds for `rel`; `None` when HEAD is unborn or
    /// does not hold the path.
    pub fn head_blob(&self, rel: &Path) -> Result<Option<BlobId>, GitError> {
        let head = match self.inner.head() {
            Ok(reference) => reference
                .peel_to_tree()
                .map_err(|e| native("read HEAD", e))?,
            Err(error) if error.code() == git2::ErrorCode::UnbornBranch => return Ok(None),
            Err(error) => return Err(native("read HEAD", error)),
        };
        Ok(head.get_path(rel).ok().map(|entry| BlobId(entry.id())))
    }

    /// A blob's content as UTF-8; `edge` names it in the error.
    pub fn blob_text(&self, id: BlobId, edge: &str) -> Result<String, GitError> {
        let blob = self
            .inner
            .find_blob(id.0)
            .map_err(|e| native(&format!("{edge} blob"), e))?;
        String::from_utf8(blob.content().to_vec())
            .map_err(|error| GitError::Native(format!("{edge} blob is not UTF-8: {error}")))
    }
}
