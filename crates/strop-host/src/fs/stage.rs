//! Private stages never expose half-written final parent.files. Cleanup uses the pinned
//! parent and validates each owned name before removal; descriptors close first.
use crate::fs::guard::Parent;
use crate::fs::{failure, io_failure, observation};
use std::fs::File;
use strop_core::workspace::operation::{FsFailure, FsFailureKind};
use strop_core::workspace::ObjectId;

pub(crate) use crate::fs::context::nonce;
#[tauten::must_finish]
pub(crate) struct Stage<'a> {
    pub parent: &'a Parent,
    pub directory: File,
    pub file: File,
    pub name: String,
    directory_identity: ObjectId,
    file_identity: ObjectId,
}
impl<'a> Stage<'a> {
    pub(crate) fn create(parent: &'a Parent) -> Result<Self, FsFailure> {
        use rustix::fs::{AtFlags, Mode, OFlags};
        parent.revalidate()?;
        let name = format!(".strop-fs-{}", nonce(parent.files)?);
        parent
            .files
            .create_dir_at(&parent.file, name.as_str(), Mode::from_raw_mode(0o700))
            .map_err(|error| io_failure(error.into()))?;
        let directory = match parent.files.open_at(
            &parent.file,
            name.as_str(),
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(directory) => File::from(directory),
            Err(error) => {
                return Err(failure(
                    FsFailureKind::Io,
                    format!(
                        "private stage could not open ({error}); retained {}",
                        parent.path.join(&name).display()
                    ),
                ))
            }
        };
        let directory_info = observation::metadata(&directory.metadata().map_err(io_failure)?);
        if directory_info.uid != Some(parent.files.effective_user())
            || directory_info
                .permissions
                .is_none_or(|permissions| permissions.bits() & 0o777 != 0o700)
        {
            return Err(failure(
                FsFailureKind::Permission,
                "stage is not a private owned directory",
            ));
        }
        let directory_identity = directory_info.identity.ok_or_else(|| {
            failure(
                FsFailureKind::Unsupported,
                "stage directory identity unavailable",
            )
        })?;
        // The private 0700 directory keeps the contents unreachable while
        // staged; the file itself takes 0666 under the umask, so a new
        // file publishes with the mode any program would give it. An
        // existing destination's mode is restored over it before
        // publication.
        let file = match parent.files.open_at(
            &directory,
            "contents",
            OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o666),
        ) {
            Ok(file) => File::from(file),
            Err(error) => {
                drop(directory);
                let cleanup =
                    parent
                        .files
                        .unlink_at(&parent.file, name.as_str(), AtFlags::REMOVEDIR);
                return Err(failure(
                    FsFailureKind::Io,
                    format!("stage creation failed: {error}; cleanup: {cleanup:?}"),
                ));
            }
        };
        let file_identity = observation::metadata(&file.metadata().map_err(io_failure)?)
            .identity
            .ok_or_else(|| {
                failure(
                    FsFailureKind::Unsupported,
                    "stage file identity unavailable",
                )
            })?;
        Ok(Self {
            parent,
            directory,
            file,
            name,
            directory_identity,
            file_identity,
        })
    }

    /// Explicitly retain the private staging directory on disk after an
    /// uncertain publication outcome so its bookkeeping is never silently dropped.
    pub(crate) fn retain(self) {
        let Self {
            parent: _,
            directory,
            file,
            name,
            directory_identity: _,
            file_identity: _,
        } = self;
        drop(file);
        drop(directory);
        drop(name);
    }

    pub(crate) fn cleanup(self) -> Result<(), FsFailure> {
        use rustix::fs::AtFlags;
        let Self {
            parent,
            directory,
            file,
            name,
            directory_identity,
            file_identity,
        } = self;
        parent.revalidate()?;
        let stage_path = parent.path.join(&name);
        let current = observation::metadata(
            &parent
                .files
                .symlink_metadata(&stage_path)
                .map_err(io_failure)?,
        );
        if current.identity != Some(directory_identity) {
            return Err(failure(
                FsFailureKind::Conflict,
                "private stage changed identity; cleanup refused",
            ));
        }
        // NFS must see the file handle close before unlink/rmdir (0040).
        drop(file);
        match parent.files.symlink_metadata(stage_path.join("contents")) {
            Ok(metadata) if observation::metadata(&metadata).identity == Some(file_identity) => {
                parent
                    .files
                    .unlink_at(&directory, "contents", AtFlags::empty())
                    .map_err(|error| io_failure(error.into()))?;
            }
            Ok(_) => {
                return Err(failure(
                    FsFailureKind::Conflict,
                    "private stage contents changed identity; cleanup refused",
                ))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_failure(error)),
        }
        drop(directory);
        for attempt in 0..20 {
            parent.revalidate()?;
            if observation::metadata(
                &parent
                    .files
                    .symlink_metadata(&stage_path)
                    .map_err(io_failure)?,
            )
            .identity
                != Some(directory_identity)
            {
                return Err(failure(
                    FsFailureKind::Conflict,
                    "private stage changed identity during cleanup",
                ));
            }
            match parent
                .files
                .unlink_at(&parent.file, name.as_str(), AtFlags::REMOVEDIR)
            {
                Ok(()) => return Ok(()),
                Err(error)
                    if matches!(
                        error,
                        rustix::io::Errno::NOTEMPTY | rustix::io::Errno::EXIST
                    ) && attempt < 19 =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => {
                    return Err(failure(
                        FsFailureKind::Io,
                        format!("cleanup retained {}: {error}", stage_path.display()),
                    ))
                }
            }
        }
        Err(failure(
            FsFailureKind::Io,
            "private stage cleanup did not finish",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn names(directory: &std::path::Path) -> Vec<String> {
        let mut found: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_stage_is_a_private_directory_holding_one_new_empty_file_and_cleanup_removes_both() {
        let root = tempfile::tempdir().unwrap();
        let parent = Parent::open(crate::cap::mint_host_caps().files, root.path()).unwrap();
        let stage = Stage::create(&parent).unwrap();
        assert!(stage.name.starts_with(".strop-fs-"));
        let directory = root.path().join(&stage.name);
        let metadata = std::fs::metadata(&directory).unwrap();
        assert!(metadata.is_dir());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
        assert_eq!(metadata.uid(), rustix::process::geteuid().as_raw());
        let contents = std::fs::metadata(directory.join("contents")).unwrap();
        assert!(contents.is_file());
        assert_eq!(contents.len(), 0);
        // Created with 0666 under the umask: readable and writable by its owner.
        assert_eq!(contents.permissions().mode() & 0o600, 0o600);
        stage.cleanup().unwrap();
        assert!(names(root.path()).is_empty(), "{:?}", names(root.path()));
    }

    #[test]
    fn two_stages_in_one_directory_never_share_a_name() {
        let root = tempfile::tempdir().unwrap();
        let parent = Parent::open(crate::cap::mint_host_caps().files, root.path()).unwrap();
        let first = Stage::create(&parent).unwrap();
        let second = Stage::create(&parent).unwrap();
        assert_ne!(first.name, second.name);
        first.cleanup().unwrap();
        second.cleanup().unwrap();
    }

    #[test]
    fn cleanup_accepts_a_stage_whose_contents_were_published_away() {
        let root = tempfile::tempdir().unwrap();
        let parent = Parent::open(crate::cap::mint_host_caps().files, root.path()).unwrap();
        let stage = Stage::create(&parent).unwrap();
        std::fs::rename(
            root.path().join(&stage.name).join("contents"),
            root.path().join("published"),
        )
        .unwrap();
        stage.cleanup().unwrap();
        assert_eq!(names(root.path()), ["published"]);
    }

    #[test]
    fn cleanup_refuses_a_stage_directory_that_was_swapped_and_removes_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let parent = Parent::open(crate::cap::mint_host_caps().files, root.path()).unwrap();
        let stage = Stage::create(&parent).unwrap();
        let path = root.path().join(&stage.name);
        std::fs::rename(&path, root.path().join("moved")).unwrap();
        std::fs::create_dir(&path).unwrap();
        let error = stage.cleanup().unwrap_err();
        assert_eq!(error.kind, FsFailureKind::Conflict);
        assert!(error.detail.contains("changed identity"), "{error}");
        assert!(root.path().join("moved").join("contents").exists());
    }

    #[test]
    fn cleanup_refuses_contents_that_are_no_longer_the_staged_file() {
        let root = tempfile::tempdir().unwrap();
        let parent = Parent::open(crate::cap::mint_host_caps().files, root.path()).unwrap();
        let stage = Stage::create(&parent).unwrap();
        let contents = root.path().join(&stage.name).join("contents");
        std::fs::remove_file(&contents).unwrap();
        std::fs::write(&contents, "someone else's\n").unwrap();
        let error = stage.cleanup().unwrap_err();
        assert_eq!(error.kind, FsFailureKind::Conflict);
        assert!(
            error.detail.contains("contents changed identity"),
            "{error}"
        );
        assert_eq!(std::fs::read(&contents).unwrap(), b"someone else's\n");
    }

    #[test]
    fn cleanup_retries_while_something_else_empties_the_stage_and_gives_up_if_nothing_does() {
        let root = tempfile::tempdir().unwrap();
        let parent = Parent::open(crate::cap::mint_host_caps().files, root.path()).unwrap();
        let stage = Stage::create(&parent).unwrap();
        let extra = root.path().join(&stage.name).join("extra");
        std::fs::write(&extra, "x").unwrap();
        let remover = {
            let extra = extra.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(40));
                std::fs::remove_file(extra).unwrap();
            })
        };
        stage.cleanup().expect("the retry outlasts a short delay");
        remover.join().unwrap();
        assert!(names(root.path()).is_empty());

        let stage = Stage::create(&parent).unwrap();
        let path = root.path().join(&stage.name);
        std::fs::write(path.join("extra"), "x").unwrap();
        let error = stage.cleanup().unwrap_err();
        assert_eq!(error.kind, FsFailureKind::Io);
        assert!(error.detail.contains("cleanup retained"), "{error}");
        assert!(path.join("extra").exists(), "nothing foreign is deleted");
    }
}
