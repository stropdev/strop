//! Native local Trash storage in the freedesktop layout. Receipts retain the
//! real recovery path; no unlink fallback.
mod restore;
#[cfg(test)]
mod tests;
use crate::cap::LocalFs;
use crate::fs::guard::Parent;
use crate::fs::{failure, io_failure, observation, stage, Environment};
pub(crate) use restore::{managed_root, prepare_restore};
use std::fs::File;
use std::io::Write;
use std::path::Path;
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::*;
use strop_core::workspace::{EntryKind, ObjectId, Observation, ResourceLocation};
use tauten::cap::WallClock;

pub(crate) fn root_for(
    files: LocalFs,
    source: &Path,
    environment: &Environment,
) -> Result<ResourceLocation, FsFailure> {
    let home = environment
        .home
        .as_ref()
        .filter(|path| path.is_absolute())
        .ok_or_else(|| {
            failure(
                FsFailureKind::Unsupported,
                "native Trash needs a captured absolute home directory",
            )
        })?;
    let home_trash = environment
        .data_home
        .as_ref()
        .filter(|path| path.is_absolute())
        .cloned()
        .unwrap_or_else(|| home.join(".local/share"))
        .join("Trash");
    let source_device = device(files, source)?;
    let root = if nearest_device(files, &home_trash)? == source_device {
        home_trash
    } else {
        let mut mount = source
            .parent()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "source has no mount parent"))?
            .to_path_buf();
        while let Some(parent) = mount.parent() {
            if device(files, parent)? != source_device {
                break;
            }
            mount = parent.to_path_buf();
        }
        let root = {
            let shared = mount.join(".Trash");
            if valid_shared(files, &shared)? {
                shared.join(files.effective_user().to_string())
            } else {
                mount.join(format!(".Trash-{}", files.effective_user()))
            }
        };
        root
    };
    Ok(ResourceLocation::local(crate::fs::guard::resolve(
        files, &root,
    )?))
}
fn device(files: LocalFs, path: &Path) -> Result<u64, FsFailure> {
    use std::os::unix::fs::MetadataExt;
    Ok(files.metadata(path).map_err(io_failure)?.dev())
}
fn nearest_device(files: LocalFs, path: &Path) -> Result<u64, FsFailure> {
    use std::os::unix::fs::MetadataExt;
    let mut at = path;
    loop {
        match files.metadata(at) {
            Ok(metadata) => return Ok(metadata.dev()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                at = at.parent().ok_or_else(|| io_failure(error))?;
            }
            Err(error) => return Err(io_failure(error)),
        }
    }
}
fn valid_shared(files: LocalFs, path: &Path) -> Result<bool, FsFailure> {
    Ok(observation::stat(files, path)?.is_some_and(|value| {
        value.kind == EntryKind::Directory
            && value
                .permissions
                .is_some_and(|mode| mode.bits() & 0o1000 != 0)
    }))
}
fn private_directory(files: LocalFs, path: &Path) -> Result<(), FsFailure> {
    use rustix::fs::Mode;
    if observation::stat(files, path)?.is_none() {
        let parent = path
            .parent()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "Trash directory has no parent"))?;
        if observation::stat(files, parent)?.is_none() {
            private_directory(files, parent)?;
        }
        let held = Parent::open(files, parent)?;
        let name = path
            .file_name()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "Trash directory has no name"))?;
        match files.create_dir_at(&held.file, name, Mode::from_raw_mode(0o700)) {
            Ok(()) => {
                held.file.sync_all().map_err(io_failure)?;
            }
            Err(error) if error == rustix::io::Errno::EXIST => {}
            Err(error) => return Err(io_failure(error.into())),
        }
    }
    validate_private_directory(files, path)
}
pub(crate) fn validate_private_directory(files: LocalFs, path: &Path) -> Result<(), FsFailure> {
    let current = observation::stat(files, path)?
        .ok_or_else(|| failure(FsFailureKind::Conflict, "Trash directory disappeared"))?;
    if current.kind != EntryKind::Directory
        || current.uid != Some(files.effective_user())
        || current
            .permissions
            .is_none_or(|mode| mode.bits() & 0o077 != 0)
    {
        return Err(failure(
            FsFailureKind::Permission,
            "Trash directory is not private and owned; no permanent-delete fallback",
        ));
    }
    Ok(())
}

pub(crate) struct Info {
    parent: Parent,
    name: String,
    file: File,
    identity: ObjectId,
    expected: Option<Observation>,
}
impl Info {
    fn create(files: LocalFs, root: &Path, name: &str) -> Result<Self, FsFailure> {
        use rustix::fs::{Mode, OFlags};
        let directory = root.join("info");
        private_directory(files, &directory)?;
        let parent = Parent::open(files, &directory)?;
        let name = format!("{name}.trashinfo");
        let file = files
            .open_at(
                &parent.file,
                name.as_str(),
                OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )
            .map(File::from)
            .map_err(|error| io_failure(error.into()))?;
        let identity = observation::metadata(&file.metadata().map_err(io_failure)?)
            .identity
            .ok_or_else(|| {
                failure(
                    FsFailureKind::Unsupported,
                    "Trash information-file identity unavailable",
                )
            })?;
        Ok(Self {
            parent,
            name,
            file,
            identity,
            expected: None,
        })
    }
    pub(crate) fn remove(self) -> Result<(), FsFailure> {
        self.parent.revalidate()?;
        let current = observation::stat(self.parent.files, &self.parent.path.join(&self.name))?;
        if current.as_ref().and_then(|value| value.identity) != Some(self.identity) {
            return Err(failure(
                FsFailureKind::Conflict,
                "Trash information file changed identity; cleanup refused",
            ));
        }
        if self
            .expected
            .as_ref()
            .is_some_and(|expected| current.as_ref() != Some(expected))
        {
            return Err(failure(
                FsFailureKind::Conflict,
                "Trash information file changed; cleanup refused",
            ));
        }
        drop(self.file);
        self.parent
            .files
            .unlink_at(
                &self.parent.file,
                self.name.as_str(),
                rustix::fs::AtFlags::empty(),
            )
            .map_err(|error| io_failure(error.into()))?;
        self.parent.file.sync_all().map_err(io_failure)
    }
}

pub(crate) fn execute(
    files: LocalFs,
    operation: &PreparedOperation,
    wall: WallClock,
    token: &CancelToken,
) -> Result<StepOutcome, FsFailure> {
    execute_with(
        files,
        operation,
        wall,
        token,
        |source_parent, source_name, destination_parent, destination_name| {
            files
                .rename_at(
                    source_parent,
                    source_name,
                    destination_parent,
                    destination_name,
                    rustix::fs::RenameFlags::NOREPLACE,
                )
                .map_err(crate::fs::local::rename_error)
        },
    )
}

fn execute_with(
    files: LocalFs,
    operation: &PreparedOperation,
    wall: WallClock,
    token: &CancelToken,
    rename: impl FnOnce(&File, &std::ffi::OsStr, &File, &std::ffi::OsStr) -> Result<(), FsFailure>,
) -> Result<StepOutcome, FsFailure> {
    let source = operation
        .source
        .as_ref()
        .ok_or_else(|| failure(FsFailureKind::InvalidPath, "Trash has no source"))?;
    let root = operation
        .capability
        .trash_root
        .clone()
        .ok_or_else(|| failure(FsFailureKind::Unsupported, "native Trash is unavailable"))?;
    let (root, warnings) = {
        let mut root = root;
        let mut warnings = Vec::new();
        if let Some(shared) = root
            .path
            .parent()
            .filter(|parent| parent.file_name().is_some_and(|name| name == ".Trash"))
        {
            if !valid_shared(files, shared)? || private_directory(files, &root.path).is_err() {
                let mount = shared.parent().ok_or_else(|| {
                    failure(FsFailureKind::InvalidPath, "shared Trash has no mount root")
                })?;
                root.path = mount.join(format!(".Trash-{}", files.effective_user()));
                warnings.push("shared Trash unavailable; used the private per-volume Trash".into());
            }
        }
        (root, warnings)
    };
    private_directory(files, &root.path)?;
    let entries = root.path.join("files");
    private_directory(files, &entries)?;
    let destination_parent = Parent::open(files, &entries)?;
    let source_parent = Parent::open(
        files,
        source
            .location
            .path
            .parent()
            .ok_or_else(|| failure(FsFailureKind::InvalidPath, "Trash source has no parent"))?,
    )?;
    let source_name = source
        .location
        .path
        .file_name()
        .ok_or_else(|| failure(FsFailureKind::InvalidPath, "Trash source has no basename"))?;
    let approved = source
        .value
        .as_ref()
        .ok_or_else(|| failure(FsFailureKind::Conflict, "Trash source is absent"))?;
    let pinned_source = crate::fs::guard::pin_identity(&source_parent, source_name, approved)?;
    let name = format!("strop-{}", stage::nonce(files)?);
    let recovery = ResourceLocation::local(entries.join(&name));
    let mut info = Some(Info::create(files, &root.path, &name)?);
    let mut attempted = false;
    let movement = (|| -> Result<(), FsFailure> {
        if let Some(info) = info.as_mut() {
            let mount = if root
                .path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b".Trash-"))
            {
                root.path.parent()
            } else {
                root.path
                    .parent()
                    .filter(|path| path.file_name().is_some_and(|name| name == ".Trash"))
                    .and_then(Path::parent)
            };
            let original = mount
                .and_then(|mount| source.location.path.strip_prefix(mount).ok())
                .unwrap_or(&source.location.path);
            let encoded = strop_core::workspace::addr::uri::encode_path(original);
            write!(
                info.file,
                "[Trash Info]\nPath={encoded}\nDeletionDate={}\n",
                deletion_date(wall)?
            )
            .map_err(io_failure)?;
            info.file.sync_all().map_err(io_failure)?;
            info.parent.file.sync_all().map_err(io_failure)?;
        }
        if observation::observe(
            files,
            &source.location.path,
            approved.digest.is_some(),
            false,
            token,
        )? != source.value
        {
            return Err(failure(
                FsFailureKind::Conflict,
                "Trash source changed before publication",
            ));
        }
        source_parent.revalidate()?;
        destination_parent.revalidate()?;
        if token.is_cancelled() {
            return Err(failure(
                FsFailureKind::Cancelled,
                "Trash cancelled before publication",
            ));
        }
        attempted = true;
        rename(
            &source_parent.file,
            source_name,
            &destination_parent.file,
            std::ffi::OsStr::new(&name),
        )?;
        Ok(())
    })();
    let publication = if movement.is_ok()
        || (attempted
            && movement
                .as_ref()
                .err()
                .is_some_and(|error| error.kind == FsFailureKind::Io))
    {
        match crate::fs::local::witness(&pinned_source, approved.digest) {
            Ok(owned) => Some(owned),
            Err(error) => {
                return Ok(StepOutcome::Unconfirmed {
                    detail: format!("Trash publication version unavailable: {error}"),
                    observed_destination: None,
                    recovery: Some(recovery.clone()),
                    publication: None,
                })
            }
        }
    } else {
        None
    };
    let uncertain = |detail: String, observed_destination| StepOutcome::Unconfirmed {
        detail,
        observed_destination,
        recovery: Some(recovery.clone()),
        publication,
    };
    if let Err(error) = movement {
        if attempted && error.kind == FsFailureKind::Io {
            return Ok(uncertain(
                format!("Trash publication acknowledgment is uncertain: {error}"),
                None,
            ));
        }
        let cleanup = info.map(Info::remove).transpose();
        return Err(failure(
            error.kind,
            format!(
                "{}{}",
                error.detail,
                cleanup
                    .err()
                    .map(|error| format!("; {error}"))
                    .unwrap_or_default()
            ),
        ));
    }
    if let Err(error) = source_parent
        .file
        .sync_all()
        .and_then(|_| destination_parent.file.sync_all())
    {
        return Ok(uncertain(
            format!("Trash published; synchronization failed: {error}"),
            None,
        ));
    }
    let after = match observation::stat(files, &recovery.path) {
        Ok(after) => after,
        Err(error) => return Ok(uncertain(error.to_string(), None)),
    };
    if !source
        .value
        .as_ref()
        .zip(after.as_ref())
        .is_some_and(|(before, after)| {
            before.same_object(after)
                && publication.is_some_and(|owned| owned.matches_metadata(after))
        })
    {
        return Ok(uncertain(
            "Trash outcome requires identity verification".into(),
            after,
        ));
    }
    let source_after = match observation::stat(files, &source.location.path) {
        Ok(after) => after,
        Err(error) => return Ok(uncertain(error.to_string(), after)),
    };
    Ok(StepOutcome::Committed {
        source_after,
        destination_after: after,
        recovery: Some(recovery),
        warnings,
        publication,
    })
}

fn deletion_date(wall: WallClock) -> Result<String, FsFailure> {
    let seconds = wall
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| failure(FsFailureKind::Io, error.to_string()))?
        .as_secs();
    let seconds = seconds
        .try_into()
        .map_err(|error: std::num::TryFromIntError| {
            failure(
                FsFailureKind::Io,
                format!("Trash timestamp is out of range: {error}"),
            )
        })?;
    let mut output = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r receives live, correctly sized pointers and initializes
    // `tm` on non-null success. Rust std has no local calendar/timezone API.
    let converted = unsafe { libc::localtime_r(&seconds, output.as_mut_ptr()) };
    if converted.is_null() {
        return Err(failure(
            FsFailureKind::Io,
            "local Trash timestamp conversion failed",
        ));
    }
    // SAFETY: the successful localtime_r call initialized every tm field.
    let date = unsafe { output.assume_init() };
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        date.tm_year + 1900,
        date.tm_mon + 1,
        date.tm_mday,
        date.tm_hour,
        date.tm_min,
        date.tm_sec
    ))
}
