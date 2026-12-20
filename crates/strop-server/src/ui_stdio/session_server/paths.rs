//! Where a session lives: a directory only its user can enter, and a name that cannot
//! leave it (docs/specs/bridge.md, "Detach and reattach").
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

/// The directory of sockets: `$XDG_RUNTIME_DIR/strop/sessions`, or `/tmp/strop-$UID/sessions`
/// without a runtime directory. Mode `0700`, owned by the user.
#[derive(Clone, Debug)]
pub struct SessionDir(PathBuf);

fn denied(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// `path` is a real directory (not a link) that the user owns and nobody else can enter.
fn check_private(path: &Path, uid: u32) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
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
    pub fn for_current_user(runtime_dir: Option<&Path>) -> io::Result<Self> {
        // The kernel's own answer to "who am I", without a libc call.
        let uid = fs::metadata("/proc/self")?.uid();
        match runtime_dir.filter(|dir| dir.is_absolute()) {
            Some(dir) => Self::create(&dir.join("strop/sessions"), &[dir.join("strop")], uid),
            None => {
                let base = PathBuf::from(format!("/tmp/strop-{uid}"));
                Self::create(&base.join("sessions"), std::slice::from_ref(&base), uid)
            }
        }
    }

    /// A directory at `path` (made with mode `0700` when missing), for callers that choose
    /// their own place, such as a test.
    pub fn at(path: &Path) -> io::Result<Self> {
        let uid = fs::metadata("/proc/self")?.uid();
        Self::create(path, &[], uid)
    }

    fn create(path: &Path, parents: &[PathBuf], uid: u32) -> io::Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        for parent in parents {
            check_private(parent, uid)?;
        }
        check_private(path, uid)?;
        Ok(Self(path.to_path_buf()))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The bridge socket of session `name`.
    pub fn socket(&self, name: &str) -> io::Result<PathBuf> {
        Ok(self.0.join(format!("{}.sock", checked(name)?)))
    }

    /// The control socket of session `name`: `status` and `stop` (a line protocol).
    pub fn control(&self, name: &str) -> io::Result<PathBuf> {
        Ok(self.0.join(format!("{}.ctl", checked(name)?)))
    }

    /// The names that have a socket here, sorted.
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.0)? {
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
        let dir = SessionDir::for_current_user(Some(root.path())).unwrap();
        let mode = fs::metadata(dir.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert_eq!(
            dir.socket("work").unwrap(),
            root.path().join("strop/sessions/work.sock")
        );
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let error = SessionDir::for_current_user(Some(root.path())).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn names_lists_each_session_once() {
        let root = tempfile::tempdir().unwrap();
        let dir = SessionDir::at(&root.path().join("s")).unwrap();
        for file in ["b.sock", "b.ctl", "a.ctl", "stray.txt", ".x.sock"] {
            fs::write(dir.path().join(file), "").unwrap();
        }
        assert_eq!(dir.names().unwrap(), ["a", "b"]);
    }
}
