//! Remote work over plain `ssh` exec (plan 0090 §5): one multiplexed
//! OpenSSH connection per endpoint and quoted argv on the host; the
//! pooled SFTP session ([`crate::RemoteClient`]) is one more channel on
//! the same connection. Nothing of strop is installed on the host.
//!
//! Pure host identity and argv/quoting rules live in `strop_core::remote`;
//! this module owns the live SSH master lifecycle and process spawning.

use std::ffi::OsStr;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
pub use strop_core::remote::{fits_socket_path, ExecHost};
use strop_core::remote::{multiplexed_argv, socket_name, Mux, MAX_SOCKET_PATH};
use strop_core::worker::CancelToken;
use strop_core::workspace::RemoteEndpoint;
use strop_host::process::OwnedProcess;

/// How long an idle master outlives its last channel.
const PERSIST: &str = "10m";
/// Bounded tail of ssh's own diagnostics retained for an error.
const DIAGNOSTIC_TAIL: u64 = 4096;

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("ssh control directory {}: {detail}", path.display())]
    ControlDir { path: PathBuf, detail: String },
    #[error("could not run ssh: {0}")]
    Spawn(#[source] io::Error),
    #[error("ssh to {endpoint} failed: {detail}")]
    Connect { endpoint: String, detail: String },
    #[error("connecting to {endpoint} was cancelled")]
    Cancelled { endpoint: String },
}

/// Process-spawning and control-master operations over [`ExecHost`].
pub trait ExecHostExt: Sized {
    /// Reuse the endpoint's live master or authenticate a new one.
    fn connect(
        endpoint: &RemoteEndpoint,
        control_dir: &Path,
        token: &CancelToken,
    ) -> Result<Self, ExecError>;

    /// Whether the master answers on its socket (a local check; no
    /// network round trip).
    fn is_connected(&self) -> bool;

    /// `argv` on the host in `cwd` (the login directory when `None`),
    /// with all three pipes for the caller to own.
    fn command(&self, argv: &[&OsStr], cwd: Option<&Path>) -> Command;

    /// Spawn [`Self::command`].
    fn exec(&self, argv: &[&OsStr], cwd: Option<&Path>) -> Result<Child, ExecError>;

    /// Stop the master (`ssh -O exit`); channels in flight end with it.
    fn disconnect(&self) -> Result<(), ExecError>;
}

impl ExecHostExt for ExecHost {
    fn connect(
        endpoint: &RemoteEndpoint,
        control_dir: &Path,
        token: &CancelToken,
    ) -> Result<Self, ExecError> {
        ensure_private_dir(control_dir)?;
        let name = socket_name(endpoint);
        let socket = control_dir.join(&name);
        if socket.as_os_str().len() > MAX_SOCKET_PATH {
            return Err(ExecError::ControlDir {
                path: control_dir.to_path_buf(),
                detail: format!("too long for a socket path (limit {MAX_SOCKET_PATH} bytes)"),
            });
        }
        let host = ExecHost::from_parts(
            endpoint.clone(),
            socket,
            control_dir.join(format!("{name}.log")),
        );
        if host.is_connected() {
            return Ok(host);
        }
        // A socket left by a master that died would make the new master
        // refuse to bind and silently run unmultiplexed.
        if let Err(error) = std::fs::remove_file(host.socket()) {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(ExecError::ControlDir {
                    path: host.socket().to_path_buf(),
                    detail: format!("stale control socket: {error}"),
                });
            }
        }
        std::fs::File::create(host.log()).map_err(|error| ExecError::ControlDir {
            path: host.log().to_path_buf(),
            detail: error.to_string(),
        })?;
        let master = Mux::Master {
            socket: host.socket(),
            persist: PERSIST,
            log: host.log(),
        };
        let mut command = Command::new("ssh");
        command
            .args(multiplexed_argv(endpoint, &master))
            .arg("--")
            .arg(endpoint.host())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut process = OwnedProcess::spawn(&mut command, token)
            .map_err(|failure| ExecError::Spawn(io::Error::other(failure.message)))?;
        let status = process.wait();
        if token.is_cancelled() {
            return Err(ExecError::Cancelled {
                endpoint: endpoint.to_string(),
            });
        }
        match status {
            Ok(status) if status.success() => Ok(host),
            Ok(status) => Err(failure(&host, &status.to_string())),
            Err(failure_err) => Err(failure(&host, &failure_err.message)),
        }
    }

    fn is_connected(&self) -> bool {
        self.socket().exists()
            && client_command(self, false)
                .args(["-O", "check", "--"])
                .arg(self.endpoint().host())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
    }

    fn command(&self, argv: &[&OsStr], cwd: Option<&Path>) -> Command {
        strop_host::process::ssh_command(self, argv, cwd)
    }

    fn exec(&self, argv: &[&OsStr], cwd: Option<&Path>) -> Result<Child, ExecError> {
        self.command(argv, cwd).spawn().map_err(ExecError::Spawn)
    }

    fn disconnect(&self) -> Result<(), ExecError> {
        let status = client_command(self, false)
            .args(["-O", "exit", "--"])
            .arg(self.endpoint().host())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(ExecError::Spawn)?;
        if status.success() {
            Ok(())
        } else {
            Err(failure(self, &status.to_string()))
        }
    }
}

fn client_command(host: &ExecHost, tty: bool) -> Command {
    let mut command = Command::new("ssh");
    command.args(host.client_argv(tty));
    command
}

/// The SFTP subsystem as one channel on the master, all three pipes
/// for the caller.
pub(crate) fn sftp_command(host: &ExecHost) -> Command {
    let mut command = client_command(host, false);
    command
        .arg("-s")
        .arg("--")
        .arg(host.endpoint().host())
        .arg("sftp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// The tail of ssh's own diagnostics for this endpoint.
pub(crate) fn diagnostics(host: &ExecHost) -> Option<String> {
    let mut file = std::fs::File::open(host.log()).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(DIAGNOSTIC_TAIL)))
        .ok()?;
    let mut tail = String::new();
    file.read_to_string(&mut tail).ok()?;
    let tail = tail.trim();
    (!tail.is_empty()).then(|| tail.to_string())
}

pub(crate) fn failure(host: &ExecHost, fallback: &str) -> ExecError {
    ExecError::Connect {
        endpoint: host.endpoint().to_string(),
        detail: diagnostics(host).unwrap_or_else(|| fallback.to_string()),
    }
}

/// Create `path` 0700 if missing; refuse one that is a symlink, not a
/// directory, someone else's, or open to group/other — a control socket
/// there would hand the authenticated connection to another user.
fn ensure_private_dir(path: &Path) -> Result<(), ExecError> {
    let refuse = |detail: String| ExecError::ControlDir {
        path: path.to_path_buf(),
        detail,
    };
    match std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
    {
        Ok(()) => {}
        Err(error) => return Err(refuse(error.to_string())),
    }
    let metadata = std::fs::symlink_metadata(path).map_err(|error| refuse(error.to_string()))?;
    if !metadata.is_dir() {
        return Err(refuse("not a directory".into()));
    }
    if metadata.uid() != rustix::process::geteuid().as_raw() {
        return Err(refuse("owned by another user".into()));
    }
    if metadata.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| refuse(format!("cannot make it private: {error}")))?;
    }
    Ok(())
}

#[cfg(test)]
mod quote;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_dir_is_created_private_and_tightened() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("state/ssh");
        ensure_private_dir(&dir).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&dir).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn control_dir_symlink_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(matches!(
            ensure_private_dir(&link),
            Err(ExecError::ControlDir { .. })
        ));
    }
}
