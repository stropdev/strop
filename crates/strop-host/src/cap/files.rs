//! The local file system as a capability (#1198).
//!
//! tauten's `ReadDir` and `WriteDir` are confined to one root and resolve
//! symlinks. An editor opens any path its user names, and its save, trash and
//! folder operations must see a link as a link, so strop has its own handle.
//! This module is the one place that reaches `std::fs` by path; `tauten.toml`
//! exempts it and nothing else from `strict_ambient`.

use std::ffi::OsStr;
use std::fs::{DirBuilder, File, Metadata, OpenOptions, Permissions, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

/// The right to reach files by path. Only startup acquires it (TAU-S050); the
/// rest of the program is handed a copy.
#[derive(Debug, Clone, Copy)]
pub struct Authority(());

impl Authority {
    pub(super) const fn acquire() -> Self {
        Self(())
    }

    pub fn canonicalize(self, path: impl AsRef<Path>) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    /// Follows a symlink.
    pub fn metadata(self, path: impl AsRef<Path>) -> io::Result<Metadata> {
        std::fs::metadata(path)
    }

    /// Of the link itself.
    pub fn symlink_metadata(self, path: impl AsRef<Path>) -> io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }

    pub fn exists(self, path: impl AsRef<Path>) -> bool {
        self.metadata(path).is_ok()
    }

    pub fn is_file(self, path: impl AsRef<Path>) -> bool {
        self.metadata(path).is_ok_and(|found| found.is_file())
    }

    pub fn is_dir(self, path: impl AsRef<Path>) -> bool {
        self.metadata(path).is_ok_and(|found| found.is_dir())
    }

    pub fn read_dir(self, path: impl AsRef<Path>) -> io::Result<ReadDir> {
        std::fs::read_dir(path)
    }

    pub fn read(self, path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    pub fn read_to_string(self, path: impl AsRef<Path>) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    /// For reading.
    pub fn open(self, path: impl AsRef<Path>) -> io::Result<File> {
        File::open(path)
    }

    pub fn open_with(self, options: &OpenOptions, path: impl AsRef<Path>) -> io::Result<File> {
        options.open(path)
    }

    /// Creates or truncates.
    pub fn create(self, path: impl AsRef<Path>) -> io::Result<File> {
        File::create(path)
    }

    pub fn write(self, path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
        std::fs::write(path, bytes)
    }

    pub fn create_dir_with(self, builder: &DirBuilder, path: impl AsRef<Path>) -> io::Result<()> {
        builder.create(path)
    }

    pub fn create_dir_all(self, path: impl AsRef<Path>) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub fn set_permissions(self, path: impl AsRef<Path>, mode: Permissions) -> io::Result<()> {
        std::fs::set_permissions(path, mode)
    }

    pub fn remove_file(self, path: impl AsRef<Path>) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    pub fn remove_dir_all(self, path: impl AsRef<Path>) -> io::Result<()> {
        std::fs::remove_dir_all(path)
    }
}

/// The right to start programs. An editor runs whatever language server,
/// formatter or `:!` command its user configures, so it names no list.
#[derive(Debug, Clone)]
pub struct Programs(pub(super) tauten::cap::Subprocess);

impl Programs {
    /// A command ready to configure; nothing runs until it is spawned.
    pub fn command(&self, program: impl AsRef<OsStr>) -> io::Result<std::process::Command> {
        self.0
            .command(program)
            .map_err(|refused| io::Error::new(io::ErrorKind::PermissionDenied, refused.to_string()))
    }
}
