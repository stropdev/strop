//! The gutter's two bases (0014 wave 4, #315): the blob HEAD and the
//! index hold for a path, named by object id so a caller can keep their
//! texts across refreshes, and the index read whole only when its file
//! changed. What may be served from a kept copy is the caller's to
//! decide (the engine asks the proved cache); this module only reads.

use std::collections::HashSet;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::git::repo::Repo;
use strop_git::{BlobId, GitError, IndexSnapshot, IndexStamp};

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
        match self.caps.files.metadata(&path) {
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
        let mut entries = Vec::with_capacity(index.len());
        let mut unmerged = HashSet::new();
        for entry in index.iter() {
            match (entry.flags >> STAGE_SHIFT) & STAGE_MASK {
                0 => entries.push((entry.path, blob_id(entry.id)?)),
                2 => {
                    // A modify/delete has only one side, even when the
                    // surviving file happens to contain example markers.
                    let rel = Path::new(std::ffi::OsStr::from_bytes(&entry.path));
                    if index.get_path(rel, 3).is_some() {
                        unmerged.insert(rel.to_owned());
                    }
                }
                _ => {}
            }
        }
        Ok(IndexSnapshot::new(
            entries.iter().map(|(path, id)| (path.as_slice(), *id)),
            unmerged,
        ))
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
        head.get_path(rel)
            .ok()
            .map(|entry| blob_id(entry.id()))
            .transpose()
    }

    /// A blob's content as UTF-8; `edge` names it in the error.
    pub fn blob_text(&self, id: BlobId, edge: &str) -> Result<String, GitError> {
        let oid =
            git2::Oid::from_bytes(id.as_bytes()).map_err(|e| native(&format!("{edge} blob"), e))?;
        let blob = self
            .inner
            .find_blob(oid)
            .map_err(|e| native(&format!("{edge} blob"), e))?;
        String::from_utf8(blob.content().to_vec())
            .map_err(|error| GitError::Native(format!("{edge} blob is not UTF-8: {error}")))
    }
}

/// The model's name for a libgit2 object id.
fn blob_id(oid: git2::Oid) -> Result<BlobId, GitError> {
    BlobId::from_bytes(oid.as_bytes())
        .ok_or_else(|| GitError::Native(format!("object id {oid} is not a SHA-1")))
}
