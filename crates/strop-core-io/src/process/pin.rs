//! A directory a child must start in, pinned by file descriptor. The pin is data: the engine
//! resolves and opens the directories, and this module carries them across the exec, so the
//! `unsafe` between fork and exec lives here and nowhere else.

use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::unix::{ffi::OsStrExt, process::CommandExt};
use std::path::Path;
use std::process::Command;

/// The project directory a server starts in, and the target file it was resolved for. Neither
/// may be swapped between the check and the exec: the child starts in the directory the pin
/// holds open, whatever its path names by then.
pub struct PinnedDirectory {
    root: CString,
    cwd: File,
    target_path: CString,
    target: File,
}

impl PinnedDirectory {
    /// `root` is the logical path of `cwd`; `target_path` names `target`.
    pub fn new(root: &Path, cwd: File, target_path: &Path, target: File) -> io::Result<Self> {
        Ok(Self {
            root: CString::new(root.as_os_str().as_bytes())?,
            cwd,
            target_path: CString::new(target_path.as_os_str().as_bytes())?,
            target,
        })
    }

    /// The path still names the file the pin holds open.
    pub fn target_unchanged(&self) -> io::Result<()> {
        same_file(&self.target_path, &self.target)
    }

    /// A path through the pinned directory's descriptor, valid while the pin lives.
    pub fn probe_root(&self) -> std::path::PathBuf {
        use std::os::fd::AsRawFd;
        format!("/proc/self/fd/{}", self.cwd.as_raw_fd()).into()
    }

    pub(super) fn apply(self, command: &mut Command) {
        // SAFETY: only raw filesystem syscalls and atomics after fork. All
        // C strings and file handles are prepared before entering the child.
        // fchdir uses the retained fd even if the logical path changes after
        // the comparison: exec never traverses a substituted cwd symlink.
        unsafe {
            command.pre_exec(move || {
                same_file(&self.root, &self.cwd)?;
                same_file(&self.target_path, &self.target)?;
                rustix::process::fchdir(&self.cwd)?;
                Ok(())
            });
        }
    }
}

fn same_file(path: &CString, expected: &File) -> io::Result<()> {
    let fd = openat2(
        CWD,
        path.as_c_str(),
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    let a = rustix::fs::fstat(fd)?;
    let b = rustix::fs::fstat(expected)?;
    if a.st_dev == b.st_dev && a.st_ino == b.st_ino {
        Ok(())
    } else {
        Err(rustix::io::Errno::STALE.into())
    }
}
