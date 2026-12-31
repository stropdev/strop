//! The local file system as a capability (#1198).
//!
//! tauten's `ReadDir` and `WriteDir` are confined to one root and resolve
//! symlinks. An editor opens any path its user names, and its save, trash and
//! folder operations must see a link as a link, so strop has its own handle.
//! The calls that name an entry of a held directory, and the Unix sockets, which
//! are files too, are here as well. This module is the one place that makes them; `tauten.toml`
//! exempts it and nothing else from `strict_ambient`.

use std::ffi::OsStr;
use std::fs::{DirBuilder, File, Metadata, OpenOptions, Permissions, ReadDir};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags, ResolveFlags, Stat, CWD};
use rustix::io::Result;
use rustix::path::Arg;
use tauten::cap::Entropy;

/// The right to reach files by path. Only startup acquires it (TAU-S050); the
/// rest of the program is handed a copy. It carries the randomness that names
/// private files.
#[derive(Debug, Clone, Copy)]
pub struct Authority(Entropy);

impl Authority {
    pub(super) const fn acquire(entropy: Entropy) -> Self {
        Self(entropy)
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

    /// Whose files the process may own, asked anew: a change of privilege shows.
    pub fn effective_user(self) -> u32 {
        rustix::process::geteuid().as_raw()
    }

    /// Fills `bytes` from the system's random source, for a name no other file has.
    pub fn random(self, bytes: &mut [u8]) -> io::Result<()> {
        self.0
            .fill(bytes)
            .map_err(|refused| io::Error::other(refused.to_string()))
    }

    /// `open(2)`, for the flags `OpenOptions` cannot say.
    pub fn open_flags(self, path: &Path, flags: OFlags) -> Result<OwnedFd> {
        rustix::fs::open(path, flags, Mode::empty())
    }

    /// Opens `name` in the held directory `dir`.
    pub fn open_at(
        self,
        dir: impl AsFd,
        name: impl Arg,
        flags: OFlags,
        mode: Mode,
    ) -> Result<OwnedFd> {
        rustix::fs::openat(dir, name, flags, mode)
    }

    /// `openat2(2)`: `resolve` says which links and parents may be crossed.
    pub fn open_resolved(
        self,
        dir: impl AsFd,
        path: impl Arg,
        flags: OFlags,
        resolve: ResolveFlags,
    ) -> Result<OwnedFd> {
        rustix::fs::openat2(dir, path, flags, Mode::empty(), resolve)
    }

    /// `open_resolved` for a path a caller names whole. One system call, so a
    /// child may use it between fork and exec.
    pub fn open_path_resolved(
        self,
        path: impl Arg,
        flags: OFlags,
        resolve: ResolveFlags,
    ) -> Result<OwnedFd> {
        self.open_resolved(CWD, path, flags, resolve)
    }

    pub fn stat_at(self, dir: impl AsFd, name: impl Arg, flags: AtFlags) -> Result<Stat> {
        rustix::fs::statat(dir, name, flags)
    }

    pub fn create_dir_at(self, dir: impl AsFd, name: impl Arg, mode: Mode) -> Result<()> {
        rustix::fs::mkdirat(dir, name, mode)
    }

    pub fn unlink_at(self, dir: impl AsFd, name: impl Arg, flags: AtFlags) -> Result<()> {
        rustix::fs::unlinkat(dir, name, flags)
    }

    /// Fails when `to` exists.
    pub fn link_at(
        self,
        from: impl AsFd,
        name: impl Arg,
        into: impl AsFd,
        to: impl Arg,
    ) -> Result<()> {
        rustix::fs::linkat(from, name, into, to, AtFlags::empty())
    }

    pub fn rename_at(
        self,
        from: impl AsFd,
        name: impl Arg,
        into: impl AsFd,
        to: impl Arg,
        flags: RenameFlags,
    ) -> Result<()> {
        rustix::fs::renameat_with(from, name, into, to, flags)
    }

    /// Makes the held directory `dir` the working directory. One system call,
    /// so a child may use it between fork and exec.
    pub fn enter(self, dir: impl AsFd) -> Result<()> {
        rustix::process::fchdir(dir)
    }

    /// Connects to the Unix socket at `path`.
    pub fn connect_socket(self, path: impl AsRef<Path>) -> io::Result<UnixStream> {
        UnixStream::connect(path)
    }

    /// Listens on a new Unix socket at `path`.
    pub fn bind_socket(self, path: impl AsRef<Path>) -> io::Result<UnixListener> {
        UnixListener::bind(path)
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
