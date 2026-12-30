//! Where a session lives: a directory only its user can enter, and a name that cannot
//! leave it (docs/specs/bridge.md, "Detach and reattach").
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use strop_host::cap::LocalFs;

/// The directory of sockets: `$XDG_RUNTIME_DIR/strop/sessions`, or `/tmp/strop-$UID/sessions`
/// without a runtime directory. Mode `0700`, owned by the user.
#[derive(Clone, Debug)]
pub struct SessionDir {
    path: PathBuf,
    files: LocalFs,
}

fn denied(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// `path` is a real directory (not a link) that the user owns and nobody else can enter.
fn check_private(files: LocalFs, path: &Path, uid: u32) -> io::Result<()> {
    let meta = files.symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(denied(format!("{} is not a directory", path.display())));
    }
    if meta.uid() != uid {
        return Err(denied(format!(
            "{} is owned by another user (uid {})",
            path.display(),
            meta.uid()
        )));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(denied(format!(
            "{} is accessible to others (mode {:o}); expected 0700",
            path.display(),
            meta.mode() & 0o777
        )));
    }
    Ok(())
}

impl SessionDir {
    /// The directory of the current user: under `runtime_dir` (`$XDG_RUNTIME_DIR`) when it is
    /// set, else under `/tmp/strop-$UID`.
    pub fn for_current_user(runtime_dir: Option<&Path>, files: LocalFs) -> io::Result<Self> {
        // The kernel's own answer to "who am I", without a libc call.
        let uid = files.metadata("/proc/self")?.uid();
        match runtime_dir.filter(|dir| dir.is_absolute()) {
            Some(dir) => Self::create(
                files,
                &dir.join("strop/sessions"),
                &[dir.join("strop")],
                uid,
            ),
            None => {
                let base = PathBuf::from(format!("/tmp/strop-{uid}"));
                Self::create(
                    files,
                    &base.join("sessions"),
                    std::slice::from_ref(&base),
                    uid,
                )
            }
        }
    }

    /// A directory at `path` (made with mode `0700` when missing), for callers that choose
    /// their own place, such as a test.
    pub fn at(path: &Path, files: LocalFs) -> io::Result<Self> {
        let uid = files.metadata("/proc/self")?.uid();
        Self::create(files, path, &[], uid)
    }

    fn create(files: LocalFs, path: &Path, parents: &[PathBuf], uid: u32) -> io::Result<Self> {
        files.create_dir_with(fs::DirBuilder::new().recursive(true).mode(0o700), path)?;
        for parent in parents {
            check_private(files, parent, uid)?;
        }
        check_private(files, path, uid)?;
        Ok(Self {
            path: path.to_path_buf(),
            files,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn files(&self) -> LocalFs {
        self.files
    }

    /// The bridge socket of session `name`.
    pub fn socket(&self, name: &str) -> io::Result<PathBuf> {
        Ok(self.path.join(format!("{}.sock", checked(name)?)))
    }

    /// The control socket of session `name`: `status` and `stop` (a line protocol).
    pub fn control(&self, name: &str) -> io::Result<PathBuf> {
        Ok(self.path.join(format!("{}.ctl", checked(name)?)))
    }

    /// The names that have a socket here, sorted.
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in self.files.read_dir(&self.path)? {
            let file = entry?.file_name();
            let file = file.to_string_lossy();
            if let Some(name) = file
                .strip_suffix(".sock")
                .or_else(|| file.strip_suffix(".ctl"))
            {
                if checked(name).is_ok() && !names.iter().any(|known| known == name) {
                    names.push(name.to_owned());
                }
            }
        }
        names.sort();
        Ok(names)
    }
}

/// A session name is one path component of letters, digits, `.`, `_` and `-`, at most 64
/// characters, not starting with a dot.
fn checked(name: &str) -> io::Result<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if name.is_empty() || name.len() > 64 || name.starts_with('.') || !name.chars().all(plain) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "invalid session name {name:?}: use up to 64 letters, digits, '.', '_' or '-', \
                 not starting with '.'"
            ),
        ));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use strop_host::cap::mint_host_caps;

    #[test]
    fn a_name_cannot_leave_the_directory() {
        for bad in ["", ".hidden", "a/b", "..", "a b", "x\0y", &"n".repeat(65)] {
            assert!(checked(bad).is_err(), "{bad:?}");
        }
        for good in ["default", "work-1", "a.b_c", &"n".repeat(64)] {
            assert_eq!(checked(good).unwrap(), good);
        }
    }

    #[test]
    fn the_directory_is_private_and_a_loose_one_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let dir = SessionDir::for_current_user(Some(root.path()), mint_host_caps().files).unwrap();
        let mode = fs::metadata(dir.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert_eq!(
            dir.socket("work").unwrap(),
            root.path().join("strop/sessions/work.sock")
        );
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let error =
            SessionDir::for_current_user(Some(root.path()), mint_host_caps().files).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn names_lists_each_session_once() {
        let root = tempfile::tempdir().unwrap();
        let dir = SessionDir::at(&root.path().join("s"), mint_host_caps().files).unwrap();
        for file in ["b.sock", "b.ctl", "a.ctl", "stray.txt", ".x.sock"] {
            fs::write(dir.path().join(file), "").unwrap();
        }
        assert_eq!(dir.names().unwrap(), ["a", "b"]);
    }
}
