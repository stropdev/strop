//! Pure remote execution host identity, SFTP value types, error taxonomy,
//! SSH host-candidate model, and the [`RemotePort`] boundary
//! (`docs/rfcs/2026-12-28-workspace-consolidation-and-reducer-architecture.md`).
//!
//! Nothing here spawns a process or touches the filesystem: `strop-host` and
//! `strop-remote` turn these pure types into OS processes and SFTP channels.
pub mod error;
pub mod hosts;
pub mod port;

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::workspace::{RemoteEndpoint, RemoteFile};

pub use error::{RemoteError, RemoteFailureKind, RemoteStage};
pub use hosts::{CandidateOrigin, HostCandidate, HostEnumeration, HostSources, RejectedHost};
pub use port::{
    unavailable_client, ConnectionLease, ConnectionLeasePort, RemoteClient,
    RemoteDirectorySnapshot, RemotePort, RemoteResource, RemoteSnapshot, UnavailableRemote,
};

/// In-memory text snapshot ceiling for remote files (256 MiB).
pub const MAX_TEXT: u64 = 256 * 1024 * 1024;

/// `sun_path` is 108 bytes on Linux; OpenSSH appends a 17-byte
/// temporary suffix while it binds.
pub const MAX_SOCKET_PATH: usize = 90;

/// Hex digits in a socket name.
pub const SOCKET_NAME_LEN: usize = 16;

/// What a load observed: the identity a later save compares against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    pub size: u64,
    /// Seconds since the epoch.
    pub mtime: u32,
}

impl std::fmt::Display for Stamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} bytes, mtime {}", self.size, self.mtime)
    }
}

/// What a save expects to find at the destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Expect {
    /// Save-as: refuse to replace an existing file.
    Absent,
    /// The file as it was loaded. A file deleted since is recreated
    /// (vim's `:w` does the same).
    Unchanged(Stamp),
    /// `:w!`: replace whatever is there.
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteEntry {
    pub file: RemoteFile,
    pub kind: RemoteEntryKind,
    pub permissions: Option<RemotePermissions>,
    /// Server-reported bytes, never a recursively computed directory total.
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RemoteEntryKind {
    File,
    Directory,
    SymbolicLink,
    Fifo,
    Socket,
    BlockDevice,
    CharacterDevice,
    Unknown,
}

impl RemoteEntryKind {
    pub const fn marker(self) -> char {
        match self {
            Self::File => '-',
            Self::Directory => 'd',
            Self::SymbolicLink => 'l',
            Self::Fifo => 'p',
            Self::Socket => 's',
            Self::BlockDevice => 'b',
            Self::CharacterDevice => 'c',
            Self::Unknown => '?',
        }
    }
}

/// Only the POSIX access/special bits; file kind is a separate typed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct RemotePermissions(u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("permission bits exceed POSIX access and special bits")]
pub struct PermissionBitsError;

impl RemotePermissions {
    pub const fn new(bits: u16) -> Result<Self, PermissionBitsError> {
        if bits & !0o7777 != 0 {
            Err(PermissionBitsError)
        } else {
            Ok(Self(bits))
        }
    }
    pub const fn from_mode(mode: u32) -> Self {
        Self((mode & 0o7777) as u16)
    }
    pub const fn bits(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for RemotePermissions {
    type Error = PermissionBitsError;
    fn try_from(bits: u16) -> Result<Self, Self::Error> {
        Self::new(bits)
    }
}

impl From<RemotePermissions> for u16 {
    fn from(value: RemotePermissions) -> Self {
        value.bits()
    }
}

impl std::fmt::Display for RemotePermissions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (read, write, execute, special, lower, upper) in [
            (0o400, 0o200, 0o100, 0o4000, 's', 'S'),
            (0o040, 0o020, 0o010, 0o2000, 's', 'S'),
            (0o004, 0o002, 0o001, 0o1000, 't', 'T'),
        ] {
            let r = if self.0 & read != 0 { 'r' } else { '-' };
            let w = if self.0 & write != 0 { 'w' } else { '-' };
            let x = match (self.0 & execute != 0, self.0 & special != 0) {
                (true, true) => lower,
                (false, true) => upper,
                (true, false) => 'x',
                (false, false) => '-',
            };
            write!(formatter, "{r}{w}{x}")?;
        }
        Ok(())
    }
}

/// What an LSTAT of one name observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteAttrs {
    pub kind: RemoteEntryKind,
    pub size: Option<u64>,
    /// Seconds since the epoch.
    pub mtime: Option<u32>,
    /// The full mode word, kind bits included.
    pub permissions: Option<u32>,
}

/// One file-management request. Every variant leaves an existing name
/// untouched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    /// A new regular file holding `bytes`.
    CreateFile {
        path: PathBuf,
        bytes: Vec<u8>,
    },
    CreateDirectory {
        path: PathBuf,
    },
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    /// A new regular file with `from`'s bytes and permission bits.
    Copy {
        from: PathBuf,
        to: PathBuf,
        max: u64,
    },
    /// A file, a symlink (not its target) or an empty directory.
    Remove {
        path: PathBuf,
        directory: bool,
    },
}

/// One invocation's role on a per-endpoint multiplexed connection
/// (plan 0090 §5): the master that authenticates once, or a client that
/// opens one channel on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mux<'a> {
    Master {
        socket: &'a Path,
        persist: &'a str,
        log: &'a Path,
    },
    Client {
        socket: &'a Path,
        log: &'a Path,
        tty: bool,
    },
}

fn policy_argv(endpoint: &RemoteEndpoint, argv: &mut Vec<OsString>) {
    for option in [
        "-a",
        "-x",
        "-o",
        "BatchMode=yes",
        "-o",
        "StrictHostKeyChecking=yes",
        "-o",
        "ClearAllForwardings=yes",
        "-o",
        "RemoteCommand=none",
    ] {
        argv.push(option.into());
    }
    if let Some(user) = endpoint.user() {
        argv.push("-l".into());
        argv.push(user.into());
    }
    if let Some(port) = endpoint.port() {
        argv.push("-p".into());
        argv.push(port.get().to_string().into());
    }
}

/// The option argv for one invocation: the safety policy plus the control socket.
pub fn multiplexed_argv(endpoint: &RemoteEndpoint, mux: &Mux<'_>) -> Vec<OsString> {
    let mut argv = Vec::new();
    let (socket, log) = match mux {
        Mux::Master {
            socket,
            persist,
            log,
        } => {
            argv.extend(
                ["-T", "-M", "-N", "-f", "-o", "ControlMaster=yes", "-o"].map(OsString::from),
            );
            argv.push(format!("ControlPersist={persist}").into());
            (socket, log)
        }
        Mux::Client { socket, log, tty } => {
            argv.push(if *tty { "-tt" } else { "-T" }.into());
            argv.extend(["-o", "ControlMaster=no"].map(OsString::from));
            (socket, log)
        }
    };
    policy_argv(endpoint, &mut argv);
    let mut control = OsString::from("ControlPath=");
    control.push(socket.as_os_str());
    argv.extend([
        OsString::from("-o"),
        control,
        "-E".into(),
        log.as_os_str().into(),
    ]);
    argv
}

fn push_quoted(line: &mut Vec<u8>, word: &[u8]) {
    line.push(b'\'');
    for &byte in word {
        if byte == b'\'' {
            line.extend_from_slice(b"'\\''");
        } else {
            line.push(byte);
        }
    }
    line.push(b'\'');
}

/// `cd '<cwd>' && exec '<argv0>' '<argv1>' …`: `exec` replaces the login
/// shell, so signals and the exit status belong to the program itself.
/// An empty `argv` is a caller bug.
pub fn remote_line(argv: &[&[u8]], cwd: Option<&[u8]>) -> Vec<u8> {
    debug_assert!(!argv.is_empty(), "a remote command needs a program");
    let mut line = Vec::new();
    if let Some(cwd) = cwd {
        line.extend_from_slice(b"cd ");
        push_quoted(&mut line, cwd);
        line.extend_from_slice(b" && ");
    }
    line.extend_from_slice(b"exec");
    for word in argv {
        line.push(b' ');
        push_quoted(&mut line, word);
    }
    line
}

/// Whether a master's socket in `control_dir` fits `sun_path`.
pub fn fits_socket_path(control_dir: &Path) -> bool {
    control_dir.as_os_str().len() + 1 + SOCKET_NAME_LEN <= MAX_SOCKET_PATH
}

/// A stable short socket name per endpoint (FNV-1a over its URI): the
/// same endpoint finds the same master across editor restarts.
pub fn socket_name(endpoint: &RemoteEndpoint) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in endpoint.to_string().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:0width$x}", width = SOCKET_NAME_LEN)
}

/// One endpoint's multiplexed connection: the names of its control
/// socket and log. Cloning never connects; the master is the background
/// `ssh` process those names lead to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecHost {
    endpoint: RemoteEndpoint,
    socket: PathBuf,
    log: PathBuf,
}

impl ExecHost {
    pub fn from_parts(endpoint: RemoteEndpoint, socket: PathBuf, log: PathBuf) -> Self {
        Self {
            endpoint,
            socket,
            log,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn detached(endpoint: &RemoteEndpoint, control_dir: &Path) -> Self {
        let name = socket_name(endpoint);
        Self {
            endpoint: endpoint.clone(),
            log: control_dir.join(format!("{name}.log")),
            socket: control_dir.join(name),
        }
    }

    pub fn endpoint(&self) -> &RemoteEndpoint {
        &self.endpoint
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn log(&self) -> &Path {
        &self.log
    }

    pub fn client_argv(&self, tty: bool) -> Vec<OsString> {
        multiplexed_argv(
            &self.endpoint,
            &Mux::Client {
                socket: &self.socket,
                log: &self.log,
                tty,
            },
        )
    }

    pub fn channel_argv(&self, tty: bool, argv: &[&OsStr], cwd: Option<&Path>) -> Vec<OsString> {
        let words: Vec<&[u8]> = argv.iter().map(|word| word.as_bytes()).collect();
        let line = remote_line(&words, cwd.map(|cwd| cwd.as_os_str().as_bytes()));
        let mut args = self.client_argv(tty);
        args.push("--".into());
        args.push(self.endpoint.host().into());
        args.push(OsStr::from_bytes(&line).to_os_string());
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_names_are_stable_short_and_distinct() {
        let one = RemoteEndpoint::parse("ssh://dev@box:2222").unwrap();
        let other = RemoteEndpoint::parse("ssh://dev@box").unwrap();
        assert_eq!(socket_name(&one), socket_name(&one.clone()));
        assert_ne!(socket_name(&one), socket_name(&other));
        assert_eq!(socket_name(&one).len(), SOCKET_NAME_LEN);
        assert!(fits_socket_path(Path::new("/run/user/1000/strop-ssh")));
        assert!(!fits_socket_path(&Path::new("/").join("x".repeat(80))));
    }

    #[test]
    fn cwd_is_quoted_and_command_replaces_the_shell() {
        assert_eq!(
            remote_line(&[b"git", b"log"], Some(b"/srv/it's here")),
            b"cd '/srv/it'\\''s here' && exec 'git' 'log'".to_vec()
        );
        assert_eq!(remote_line(&[b"rg"], None), b"exec 'rg'".to_vec());
    }
}
