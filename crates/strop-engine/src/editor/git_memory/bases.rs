//! The gutter's kept bases (#315): what a refresh after an edit may reuse
//! from the last one, so it is one in-memory diff, not a fresh read of a
//! 100,000-entry index.
//!
//! Two kinds of entry, both in [`Cache`], so whether a kept entry may be
//! served is the proved `cache::find` (0099), never a check made here:
//!
//! - **the index**, per repository: subject = the repository's serial,
//!   version = the generation of the index file's stat signature. The
//!   stamp is read on every refresh, before the index is; a changed stamp
//!   is a new generation and the next lookup misses. A write between the
//!   stamp and the read leaves a newer index under the older stamp, which
//!   the following refresh sees as changed: never older than its key.
//! - **blob texts**: subject = the serial of the blob's object id. An id
//!   names one content, so a text found for it is that content.
//!
//! HEAD is resolved on every refresh (a ref read and a tree walk, cheap):
//! a commit or checkout moves the blob id, and the id is the key.
//!
//! Serials are handed out once and never reused, so a dropped intern table
//! can only cause misses. Owned by the gutter's worker (`gutter.rs`); the
//! event loop never touches them.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use strop_core::worker::Failure;
use strop_git::port::{Git, Repository};
use strop_git::GitError;
use strop_git::{BlobId, IndexSnapshot, IndexStamp};

use super::{git_failure, repo_or_unavailable, HunkData, Unmerged};
use crate::editor::cache::{Cache, Key};

const INDEX: u64 = 1;
const BLOB: u64 = 2;
/// Index reads kept: one per repository in use.
const INDEXES: usize = 4;
/// Blob texts kept: both bases of a few buffers.
const TEXTS: usize = 16;
/// A base larger than this is read on every refresh, not kept.
const TEXT_LIMIT: usize = 64 << 20;
/// Interned ids before the table starts over (every kept text then misses
/// once and is read again).
const INTERNED: usize = 4096;
/// Open repositories before the table starts over.
const REPOS: usize = 8;

struct Held {
    repo: Box<dyn Repository>,
    serial: u64,
    stamp: Option<IndexStamp>,
    generation: u64,
}

/// Blob texts by object id. Each id gets a serial, the cache subject.
struct Texts {
    cache: Cache<Arc<str>>,
    ids: HashMap<BlobId, u64>,
    next: u64,
    /// Texts read from the object store, not served from the cache.
    read: usize,
}

impl Texts {
    /// The text of blob `id`: kept, or read and kept.
    fn get(&mut self, repo: &dyn Repository, id: BlobId, edge: &str) -> Result<Arc<str>, GitError> {
        if !self.ids.contains_key(&id) && self.ids.len() >= INTERNED {
            self.ids.clear();
            self.cache.retire_producer(BLOB);
        }
        let next = &mut self.next;
        let serial = *self.ids.entry(id).or_insert_with(|| {
            *next += 1;
            *next
        });
        let key = Key {
            subject: serial,
            producer: BLOB,
            version: 0,
        };
        if let Some(text) = self.cache.get(key) {
            return Ok(text.clone());
        }
        let text: Arc<str> = repo.blob_text(id, edge)?.into();
        self.read += 1;
        self.cache.put(key, text.len(), text.clone());
        Ok(text)
    }
}

/// The kept index reads and blob texts.
struct Tables {
    indexes: Cache<IndexSnapshot>,
    /// Index files read, not served from the cache.
    index_reads: usize,
    texts: Texts,
}

impl Tables {
    fn gutter(
        &mut self,
        git: &dyn Git,
        held: &mut Held,
        path: &Path,
        text: &str,
        rows: usize,
    ) -> Result<HunkData, GitError> {
        let rel = held.repo.rel_path(path)?;
        let stamp = held.repo.index_stamp()?;
        if held.generation == 0 || stamp != held.stamp {
            held.stamp = stamp;
            held.generation += 1;
        }
        let key = Key {
            subject: held.serial,
            producer: INDEX,
            version: held.generation,
        };
        let lookup = |index: &IndexSnapshot| (index.blob(&rel), index.unmerged(&rel));
        let (staged, unmerged) = match self.indexes.get(key) {
            Some(index) => lookup(index),
            None => {
                let index = held.repo.read_index()?;
                self.index_reads += 1;
                let result = lookup(&index);
                self.indexes.put(key, 1, index);
                result
            }
        };
        let head = match held.repo.head_blob(&rel)? {
            Some(id) => Some(self.texts.get(held.repo.as_ref(), id, "HEAD")?),
            None => None,
        };
        let index = match staged {
            Some(id) => Some(self.texts.get(held.repo.as_ref(), id, "index")?),
            None => None,
        };
        let gutter = git.gutter(rel, head.as_deref(), index.as_deref(), text)?;
        let mut data = HunkData::new(
            gutter.rel,
            gutter.unstaged,
            gutter.staged,
            rows,
            gutter.untracked,
        );
        if unmerged && !text.as_bytes().iter().take(8000).any(|byte| *byte == 0) {
            data.unmerged = Some(Arc::new(Unmerged::new(
                text,
                &held.repo.context(),
                &data.unstaged,
            )));
        }
        Ok(data)
    }
}

pub(crate) struct GutterBases {
    git: Arc<dyn Git>,
    repos: HashMap<PathBuf, Held>,
    next_repo: u64,
    tables: Tables,
}

/// What the cache did not answer: whole index reads and blob reads.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reads {
    pub index: usize,
    pub blobs: usize,
}

impl GutterBases {
    /// Empty bases reading through `git`.
    pub(crate) fn new(git: Arc<dyn Git>) -> Self {
        Self {
            git,
            repos: HashMap::new(),
            next_repo: 0,
            tables: Tables {
                indexes: Cache::new(INDEXES, 1),
                index_reads: 0,
                texts: Texts {
                    cache: Cache::new(TEXTS, TEXT_LIMIT),
                    ids: HashMap::new(),
                    next: 0,
                    read: 0,
                },
            },
        }
    }

    /// Start over empty: what a panic mid-update leaves is not served from.
    pub(crate) fn reset(&mut self) {
        *self = Self::new(self.git.clone());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reads(&self) -> Reads {
        Reads {
            index: self.tables.index_reads,
            blobs: self.tables.texts.read,
        }
    }

    /// Both gutter edges of `text`, the buffer at `path` in the repository
    /// at `workdir`.
    pub(crate) fn gutter(
        &mut self,
        workdir: &Path,
        path: &Path,
        text: &str,
        rows: usize,
    ) -> Result<HunkData, Failure> {
        if !self.repos.contains_key(workdir) && self.repos.len() >= REPOS {
            self.repos.clear();
        }
        let held = match self.repos.entry(workdir.to_path_buf()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let repo = repo_or_unavailable(self.git.as_ref(), workdir)?;
                self.next_repo += 1;
                entry.insert(Held {
                    repo,
                    serial: self.next_repo,
                    stamp: None,
                    generation: 0,
                })
            }
        };
        self.tables
            .gutter(self.git.as_ref(), held, path, text, rows)
            .map_err(|error| git_failure("read gutter", error))
    }
}
