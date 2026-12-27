//! Deterministic buffer seeds (R11 forensic replay): whole text, revision,
//! undo history and the disk baseline — a replayed buffer keeps its exact
//! live identity without reading the filesystem. `disk_stamp` is seed DATA
//! for overwrite protection, never a request to stat anything.
use serde::{Deserialize, Serialize};

use super::Buffer;
use crate::history::History;
use crate::id::BufferRevision;

/// A pure, serializable image of a buffer at the startup seed boundary.
/// The buffer's diagnostic trace identity is deliberately absent: it names
/// a process-local incarnation, not document semantics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BufferSeed {
    pub text: String,
    pub revision: BufferRevision,
    pub history: History,
    #[serde(with = "crate::path_serde::option")]
    pub path: Option<std::path::PathBuf>,
    pub name: Option<String>,
    pub dirty: bool,
    /// The history node holding the saved text (see `Buffer::mark_clean`);
    /// absent in seeds written before the save point was tracked.
    #[serde(default)]
    pub saved_at: Option<usize>,
    pub readonly: bool,
    /// Typed owner of the readonly policy (0056 AR14); absent in seeds
    /// written before reasons existed.
    #[serde(default)]
    pub readonly_reason: Option<super::ReadonlyReason>,
    pub disk_stamp: Option<super::DiskStamp>,
    #[serde(with = "crate::path_serde::option")]
    pub file_identity: Option<std::path::PathBuf>,
}

impl Buffer {
    pub fn seed(&self) -> BufferSeed {
        BufferSeed {
            text: self.rope.to_string(),
            revision: self.revision(),
            history: self.history.clone(),
            path: self.path.clone(),
            name: self.name.clone(),
            dirty: self.dirty,
            saved_at: self.saved_at,
            readonly: self.readonly,
            readonly_reason: self.readonly_reason,
            disk_stamp: self.disk_stamp,
            file_identity: self.file_identity.clone(),
        }
    }
}

/// The per-action observation twin of [`BufferSeed`]: every field identical
/// except the text is witnessed by digest and byte length and the history
/// by its size and position, so an action's
/// check proves equality without shipping a terminal snapshot's megabytes.
/// Keep the field lists in lockstep — observation equality is the contract.
#[derive(Serialize)]
pub struct BufferWitness {
    pub text_digest: String,
    pub text_bytes: usize,
    pub revision: BufferRevision,
    pub history: crate::history::HistoryWitness,
    #[serde(with = "crate::path_serde::option")]
    pub path: Option<std::path::PathBuf>,
    pub name: Option<String>,
    pub dirty: bool,
    pub saved_at: Option<usize>,
    pub readonly: bool,
    pub readonly_reason: Option<super::ReadonlyReason>,
    pub disk_stamp: Option<super::DiskStamp>,
    #[serde(with = "crate::path_serde::option")]
    pub file_identity: Option<std::path::PathBuf>,
}

impl Buffer {
    /// The per-action observation: full field parity with [`Buffer::seed`],
    /// text witnessed by digest.
    pub fn witness(&self) -> BufferWitness {
        BufferWitness {
            text_digest: self.text_digest(),
            text_bytes: self.len_bytes(),
            revision: self.revision(),
            history: self.history.witness(),
            path: self.path.clone(),
            name: self.name.clone(),
            dirty: self.dirty,
            saved_at: self.saved_at,
            readonly: self.readonly,
            readonly_reason: self.readonly_reason,
            disk_stamp: self.disk_stamp,
            file_identity: self.file_identity.clone(),
        }
    }

    /// SHA-256 over the buffer text, streamed chunk-wise without a copy.
    pub(crate) fn text_digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        for chunk in self.rope.chunks() {
            hasher.update(chunk.as_bytes());
        }
        let digest: [u8; 32] = hasher.finalize().into();
        let mut text = String::with_capacity(64);
        for byte in digest {
            for nibble in [byte >> 4, byte & 0x0f] {
                // a nibble is below 16, so every one is a hex digit
                text.extend(char::from_digit(u32::from(nibble), 16));
            }
        }
        text
    }
}

impl BufferSeed {
    /// Rebuild the buffer. Restored history is validated against the
    /// seeded text; a seed that disagrees is rejected, not coerced.
    pub fn into_buffer(self) -> Result<Buffer, crate::history::HistoryError> {
        let mut buffer = Buffer::from_text(&self.text);
        buffer.restore_history(self.history)?;
        buffer.epoch = self.revision.get();
        buffer.path = self.path;
        buffer.name = self.name;
        buffer.dirty = self.dirty;
        // Older seeds carry no save point: a clean one is clean at its tip.
        if self.saved_at.is_some() || self.dirty {
            buffer.saved_at = self.saved_at;
        }
        buffer.readonly = self.readonly;
        buffer.readonly_reason = self.readonly_reason;
        buffer.disk_stamp = self.disk_stamp;
        buffer.file_identity = self.file_identity;
        Ok(buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_round_trips_content_history_and_disk_baseline() {
        let mut buffer = Buffer::from_text("line\nline two\n");
        let step = buffer.open_step();
        buffer
            .edit()
            .replace(crate::Range::charwise(5, 8), "XY")
            .unwrap();
        let _ = buffer.close_step(step, None);
        buffer.disk_stamp = Some(crate::DiskStamp {
            modified: std::time::UNIX_EPOCH,
            object: None,
            content: None,
        });
        let seed = buffer.seed();
        let mut restored = seed.into_buffer().unwrap();
        assert_eq!(restored.text().to_string(), "line\nXYe two\n");
        // The undo that survived the seed still runs on the rebuilt buffer.
        assert!(restored.is_dirty());
        restored.undo().unwrap();
        assert_eq!(restored.text().to_string(), "line\nline two\n");
        assert!(!restored.is_dirty(), "the save point survives the seed");
    }

    #[test]
    fn a_clean_buffer_keeps_its_save_point_through_a_seed() {
        let mut buffer = Buffer::from_text("abc\n");
        let step = buffer.open_step();
        buffer
            .edit()
            .replace(crate::Range::charwise(0, 1), "z")
            .unwrap();
        let _ = buffer.close_step(step, None);
        buffer.mark_clean();
        assert_ne!(buffer.saved_at, Some(0));
        let mut restored = buffer.seed().into_buffer().unwrap();
        assert_eq!(restored.saved_at, buffer.saved_at);
        assert!(!restored.is_dirty());
        restored.undo().unwrap();
        assert!(restored.is_dirty(), "the save point is the edited state");
    }

    #[test]
    fn a_dirty_buffer_with_no_save_point_stays_without_one() {
        let mut buffer = Buffer::from_text("abc\n");
        let step = buffer.open_step();
        buffer
            .edit()
            .replace(crate::Range::charwise(0, 1), "z")
            .unwrap();
        let _ = buffer.close_step(step, None);
        buffer.dirty = true;
        buffer.saved_at = None;
        let restored = buffer.seed().into_buffer().unwrap();
        assert_eq!(restored.saved_at, None);
        assert!(restored.is_dirty());
    }

    #[test]
    fn history_that_disagrees_with_text_is_rejected() {
        let mut buffer = Buffer::from_text("abc\n");
        let step = buffer.open_step();
        buffer
            .edit()
            .replace(crate::Range::charwise(0, 1), "z")
            .unwrap();
        let _ = buffer.close_step(step, None);
        let mut seed = buffer.seed();
        seed.text = "different bytes\n".into();
        assert!(seed.into_buffer().is_err());
    }

    #[test]
    fn witness_digest_tracks_text_exactly() {
        let buffer = Buffer::from_text("abc\n");
        let digest = buffer.text_digest();
        // Same text, same digest; any edit changes it.
        assert_eq!(Buffer::from_text("abc\n").text_digest(), digest);
        let mut edited = Buffer::from_text("abc\n");
        edited
            .edit()
            .replace(crate::Range::charwise(0, 1), "z")
            .unwrap();
        assert_ne!(edited.text_digest(), digest);
        // The observation twin carries the true size and a full digest.
        let witness = edited.witness();
        assert_eq!(witness.text_bytes, 4);
        assert_eq!(witness.text_digest.len(), 64);
        assert_eq!(witness.revision, edited.revision());
    }
}
