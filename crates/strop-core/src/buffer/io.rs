//! Save admission: preparing and accepting are pure; the write is the worker's store.
use super::Buffer;
use super::DiskStamp;
use crate::id::BufferRevision;
use ropey::Rope;
use std::io;
use std::path::PathBuf;

pub struct SaveRequest {
    text: Rope,
    origin: Option<PathBuf>,
    target: PathBuf,
    revision: BufferRevision,
    baseline: Option<DiskStamp>,
    new_name: bool,
    force: bool,
}

/// The frozen save plan (0058 WK09): admission evidence decomposed so the
/// engine can route the write through the worker's Store intent. Carries
/// the evidence the `strop-fs` store checks.
pub struct SavePlan {
    pub text: Rope,
    pub origin: Option<PathBuf>,
    pub target: PathBuf,
    pub revision: BufferRevision,
    pub baseline: Option<DiskStamp>,
    pub new_name: bool,
    pub force: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SaveReceipt {
    #[serde(with = "crate::path_serde::option")]
    origin: Option<PathBuf>,
    #[serde(with = "crate::path_serde")]
    target: PathBuf,
    #[serde(with = "crate::path_serde")]
    canonical: PathBuf,
    revision: BufferRevision,
    stamp: Option<DiskStamp>,
}

impl SaveReceipt {
    /// A worker-served store's receipt (0058 WK09): the retirement
    /// evidence [`Buffer::accept_save`] consumes.
    pub fn from_store(
        origin: Option<PathBuf>,
        target: PathBuf,
        canonical: PathBuf,
        revision: BufferRevision,
        stamp: Option<DiskStamp>,
    ) -> Self {
        Self {
            origin,
            target,
            canonical,
            revision,
            stamp,
        }
    }
}

impl Buffer {
    /// Pure adoption of an owned reload's observed binding and on-disk baseline.
    /// The caller validates resource/request identity and publishes text separately.
    pub fn adopt_file_binding(&mut self, observed: &Self) {
        self.path = observed.path.clone();
        self.file_identity = observed.file_identity.clone();
        self.disk_stamp = observed.disk_stamp;
    }

    /// Adopt a confirmed native relocation without changing text, revision or undo.
    /// `canonical` and `stamp` come from the owned filesystem operation receipt.
    /// Descendants of a moved directory retain their unchanged baseline when no
    /// separate file observation was needed.
    pub fn relocate_file_binding(&mut self, canonical: PathBuf, stamp: Option<DiskStamp>) {
        self.path = Some(canonical.clone());
        self.file_identity = Some(canonical);
        self.disk_stamp = stamp.or(self.disk_stamp);
    }

    /// Detach a removed resource. A later unnamed write must not recreate it.
    pub fn detach_file_binding(&mut self) {
        self.path = None;
        self.file_identity = None;
        self.disk_stamp = None;
    }

    pub fn prepare_save(&self, target: Option<PathBuf>, force: bool) -> io::Result<SaveRequest> {
        // The verified save-authority decision (0057 VF18, crate::mutguard).
        if !crate::mutguard::save_admitted(self.readonly, force) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "readonly buffer — :w! to force",
            ));
        }
        let new_name = target.is_some();
        let target = target.or_else(|| self.path.clone()).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no file name — :w {path} to name it",
            )
        })?;
        Ok(SaveRequest {
            text: self.snapshot(),
            origin: self.path.clone(),
            target,
            revision: self.revision(),
            baseline: self.disk_stamp,
            new_name,
            force,
        })
    }

    /// A write of an older snapshot may update the on-disk baseline, never clear
    /// dirty text or rename an edited document. Caller also checks request identity.
    pub fn accept_save(&mut self, receipt: SaveReceipt) -> bool {
        if self.path != receipt.origin {
            return false;
        }
        let current = self.acknowledge_saved_revision(receipt.revision);
        if current {
            self.path = Some(receipt.target);
            self.disk_stamp = receipt.stamp;
            self.file_identity = Some(receipt.canonical);
        } else if self.path.as_ref() == Some(&receipt.target) {
            self.disk_stamp = receipt.stamp;
        }
        current
    }

    /// Pure acknowledgment for an externally owned save. The caller validates
    /// document/request identity; no local filesystem path is created or changed.
    pub fn acknowledge_saved_revision(&mut self, revision: BufferRevision) -> bool {
        // The verified retirement rule: only the live revision retires.
        let current = crate::mutguard::save_ack_is_current(revision.get(), self.revision().get());
        if current {
            self.mark_clean();
        }
        current
    }
}

impl SaveRequest {
    /// Decompose into the frozen plan for the worker-routed store (0058
    /// WK09), the one save path.
    pub fn into_plan(self) -> SavePlan {
        SavePlan {
            text: self.text,
            origin: self.origin,
            target: self.target,
            revision: self.revision,
            baseline: self.baseline,
            new_name: self.new_name,
            force: self.force,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Range, ReadonlyReason};
    use std::time::{Duration, UNIX_EPOCH};

    fn stamp(seconds: u64) -> DiskStamp {
        DiskStamp {
            modified: UNIX_EPOCH + Duration::from_secs(seconds),
            object: Some((1, seconds)),
            content: None,
        }
    }

    fn named(text: &str, path: &str) -> Buffer {
        let mut buffer = Buffer::from_text(text);
        buffer.path = Some(path.into());
        buffer.file_identity = Some(path.into());
        buffer.disk_stamp = Some(stamp(1));
        buffer
    }

    fn receipt(buffer: &Buffer, target: &str, stamp: Option<DiskStamp>) -> SaveReceipt {
        SaveReceipt::from_store(
            buffer.path.clone(),
            target.into(),
            PathBuf::from(format!("/canon{target}")),
            buffer.revision(),
            stamp,
        )
    }

    #[test]
    fn a_file_binding_is_adopted_relocated_and_detached() {
        let observed = named("x", "/seen");
        let mut buffer = Buffer::from_text("abc");
        buffer.adopt_file_binding(&observed);
        assert_eq!(buffer.path, Some("/seen".into()));
        assert_eq!(buffer.file_identity, Some("/seen".into()));
        assert_eq!(buffer.disk_stamp, Some(stamp(1)));
        assert_eq!(buffer.text().to_string(), "abc");
        // a relocation without a new stamp keeps the old one, with one replaces it
        buffer.relocate_file_binding("/moved".into(), None);
        assert_eq!(buffer.path, Some("/moved".into()));
        assert_eq!(buffer.file_identity, Some("/moved".into()));
        assert_eq!(buffer.disk_stamp, Some(stamp(1)));
        buffer.relocate_file_binding("/moved2".into(), Some(stamp(2)));
        assert_eq!(buffer.disk_stamp, Some(stamp(2)));
        buffer.detach_file_binding();
        assert_eq!(
            (buffer.path.clone(), buffer.file_identity.clone()),
            (None, None)
        );
        assert_eq!(buffer.disk_stamp, None);
    }

    #[test]
    fn a_save_is_prepared_from_the_snapshot_and_its_binding() {
        let mut buffer = named("hello", "/a");
        let plan = buffer.prepare_save(None, false).unwrap().into_plan();
        assert_eq!(plan.text.to_string(), "hello");
        assert_eq!(
            (plan.origin.clone(), plan.target.clone()),
            (Some("/a".into()), "/a".into())
        );
        assert_eq!(plan.revision, buffer.revision());
        assert_eq!(plan.baseline, Some(stamp(1)));
        assert!(!plan.new_name && !plan.force);
        let plan = buffer
            .prepare_save(Some("/b".into()), true)
            .unwrap()
            .into_plan();
        assert_eq!(plan.target, PathBuf::from("/b"));
        assert_eq!(plan.origin, Some("/a".into()));
        assert!(plan.new_name && plan.force);
        // no name anywhere
        buffer.detach_file_binding();
        let error = buffer.prepare_save(None, false).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(buffer.prepare_save(Some("/c".into()), false).is_ok());
        // readonly refuses unless forced
        buffer.set_readonly(ReadonlyReason::Command);
        let error = buffer.prepare_save(Some("/c".into()), false).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(buffer.prepare_save(Some("/c".into()), true).is_ok());
    }

    #[test]
    fn only_a_receipt_for_the_live_revision_cleans_and_renames() {
        let mut buffer = named("abc", "/a");
        buffer
            .edit()
            .replace(Range::charwise(0usize, 1usize), "X")
            .unwrap();
        assert!(buffer.is_dirty());
        let live = receipt(&buffer, "/b", Some(stamp(5)));
        assert!(buffer.accept_save(live));
        assert!(!buffer.is_dirty());
        assert_eq!(buffer.path, Some("/b".into()));
        assert_eq!(buffer.disk_stamp, Some(stamp(5)));
        assert_eq!(buffer.file_identity, Some("/canon/b".into()));
    }

    #[test]
    fn an_older_receipt_updates_the_baseline_only_for_the_same_target() {
        let mut buffer = named("abc", "/a");
        let old = receipt(&buffer, "/a", Some(stamp(7)));
        buffer
            .edit()
            .replace(Range::charwise(0usize, 1usize), "X")
            .unwrap();
        assert!(!buffer.accept_save(old));
        assert!(buffer.is_dirty());
        assert_eq!(buffer.disk_stamp, Some(stamp(7)));
        assert_eq!(buffer.path, Some("/a".into()));
        // an older write to another name does not touch the baseline or the name
        let mut buffer = named("abc", "/a");
        let other = receipt(&buffer, "/elsewhere", Some(stamp(9)));
        buffer
            .edit()
            .replace(Range::charwise(0usize, 1usize), "X")
            .unwrap();
        assert!(!buffer.accept_save(other));
        assert_eq!(buffer.disk_stamp, Some(stamp(1)));
        assert_eq!(buffer.path, Some("/a".into()));
        assert_eq!(buffer.file_identity, Some("/a".into()));
        // a receipt for a different origin is ignored altogether
        let mut buffer = named("abc", "/a");
        let mut foreign = receipt(&buffer, "/a", Some(stamp(4)));
        foreign.origin = Some("/not-a".into());
        assert!(!buffer.accept_save(foreign));
        assert_eq!(buffer.disk_stamp, Some(stamp(1)));
        assert_eq!(buffer.revision(), buffer.revision());
    }

    #[test]
    fn acknowledging_a_revision_cleans_only_the_live_one() {
        let mut buffer = Buffer::from_text("abc");
        let first = buffer.revision();
        buffer
            .edit()
            .replace(Range::charwise(0usize, 1usize), "X")
            .unwrap();
        assert!(!buffer.acknowledge_saved_revision(first));
        assert!(buffer.is_dirty());
        assert!(buffer.acknowledge_saved_revision(buffer.revision()));
        assert!(!buffer.is_dirty());
    }
}
