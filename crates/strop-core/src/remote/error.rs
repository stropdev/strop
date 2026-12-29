//! Typed remote-read failures: the stage that stopped, a classified kind,
//! bounded ssh(1) stderr and an actionable hint. Pure diagnostic data.

use std::fmt;

/// Where a remote read stopped. Retained so diagnostics name the phase
/// instead of a bare transport error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteStage {
    Spawn,
    Connect,
    Open,
    Inspect,
    Transfer,
    Validate,
    Teardown,
    Session,
}

impl RemoteStage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Connect => "connect",
            Self::Open => "open",
            Self::Inspect => "inspect",
            Self::Transfer => "transfer",
            Self::Validate => "validate",
            Self::Teardown => "teardown",
            Self::Session => "session",
        }
    }
}

impl fmt::Display for RemoteStage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// What went wrong, classified far enough to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteFailureKind {
    Spawn,
    Auth,
    Trust,
    Network,
    Subsystem,
    Connect,
    NotFound,
    Permission,
    Protocol,
    Io,
    NotRegularFile,
    UnknownLength,
    TooLarge,
    ShortRead,
    InvalidUtf8,
    Cancelled,
    Stopped,
    NotConnected,
    QueueFull,
    NotDirectory,
    TooManyEntries,
    HomeUnsupported,
    Deadline,
    Changed,
    Exists,
    Failure,
}

impl RemoteFailureKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Spawn => "local ssh unavailable",
            Self::Auth => "authentication failed",
            Self::Trust => "host key refused",
            Self::Network => "network failure",
            Self::Subsystem => "sftp subsystem unavailable",
            Self::Connect => "connection failed",
            Self::NotFound => "remote file missing",
            Self::Permission => "remote access denied",
            Self::Protocol => "sftp protocol failure",
            Self::Io => "transport I/O failure",
            Self::NotRegularFile => "not a regular file",
            Self::UnknownLength => "unknown file length",
            Self::TooLarge => "snapshot too large",
            Self::ShortRead => "short read",
            Self::InvalidUtf8 => "invalid UTF-8",
            Self::Cancelled => "request cancelled",
            Self::QueueFull => "session queue full",
            Self::Stopped => "session stopped",
            Self::NotConnected => "not connected",
            Self::NotDirectory => "not a directory",
            Self::TooManyEntries => "too many directory entries",
            Self::HomeUnsupported => "home expansion unavailable",
            Self::Deadline => "deadline exceeded",
            Self::Changed => "changed on disk",
            Self::Exists => "file exists",
            Self::Failure => "refused by the server",
        }
    }
}

impl fmt::Display for RemoteFailureKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A fully diagnosed remote read failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteError {
    remote: String,
    stage: RemoteStage,
    kind: RemoteFailureKind,
    detail: String,
    stderr: Option<String>,
    exit: Option<String>,
}

impl RemoteError {
    pub fn bare(stage: RemoteStage, kind: RemoteFailureKind, detail: impl Into<String>) -> Self {
        Self {
            remote: String::new(),
            stage,
            kind,
            detail: detail.into(),
            stderr: None,
            exit: None,
        }
    }

    pub fn remote(mut self, remote: &str) -> Self {
        self.remote = remote.to_owned();
        self
    }

    pub fn stderr(mut self, stderr: Option<String>) -> Self {
        self.stderr = stderr;
        self
    }

    pub fn exit(mut self, exit: Option<String>) -> Self {
        self.exit = exit;
        self
    }

    pub fn kind(&self) -> RemoteFailureKind {
        self.kind
    }

    pub fn is_cancellation(&self) -> bool {
        self.kind == RemoteFailureKind::Cancelled
    }

    pub fn hint(&self) -> Option<&'static str> {
        match self.kind {
            RemoteFailureKind::Spawn => {
                Some("install the OpenSSH client; strop runs ssh(1) found on PATH")
            }
            RemoteFailureKind::Auth => Some(
                "strop authenticates noninteractively: load the key into ssh-agent \
                 or configure it in ~/.ssh/config, then verify `ssh` to the host \
                 answers without any prompt",
            ),
            RemoteFailureKind::Trust => Some(
                "connect to the host once outside strop to establish trust, or \
                 repair its known_hosts entry; strop never accepts an unknown or \
                 changed host key",
            ),
            RemoteFailureKind::Subsystem => {
                Some("the remote sshd must offer the SFTP subsystem (internal-sftp)")
            }
            RemoteFailureKind::TooLarge => Some(
                "remote snapshots are capped at 256 MiB in memory; read a \
                 smaller file or tail it on the host",
            ),
            RemoteFailureKind::InvalidUtf8 => {
                Some("strop buffers are text; this remote file is not valid UTF-8")
            }
            RemoteFailureKind::Deadline => Some(
                "connection, transfer and close must finish within the total \
                 deadline; check reachability and file size",
            ),
            RemoteFailureKind::Stopped => Some(
                "the connection was closed by a disconnect or because no file \
                 there is open any more; retrying connects again",
            ),
            RemoteFailureKind::NotConnected => Some(
                "no authenticated session exists for this endpoint: open a \
                 remote location or connect explicitly first — completion and \
                 browsing of cached entries never authenticate on their own",
            ),
            RemoteFailureKind::Changed => Some(
                "another program changed the file since it was read: reload \
                 it with :e!, or overwrite it with :w!",
            ),
            RemoteFailureKind::Exists => Some("use :w! to overwrite it"),
            RemoteFailureKind::TooManyEntries => {
                Some("the directory exceeds the browseable entry cap; narrow the path")
            }
            RemoteFailureKind::HomeUnsupported => Some(
                "the server does not advertise expand-path@openssh.com; address \
                 the file by its absolute path instead of `~`",
            ),
            _ => None,
        }
    }

    pub fn refine_connect(&mut self) {
        debug_assert_eq!(self.kind, RemoteFailureKind::Connect);
        let mut haystack = format!("{}\n{}", self.detail, self.stderr.as_deref().unwrap_or(""));
        haystack.make_ascii_lowercase();
        self.kind = classify_connect(&haystack);
    }
}

fn classify_connect(haystack: &str) -> RemoteFailureKind {
    const AUTH: &[&str] = &[
        "permission denied",
        "authentication failed",
        "no supported authentication methods",
        "too many authentication failures",
        "passphrase",
    ];
    const TRUST: &[&str] = &[
        "host key verification failed",
        "host key for server changed",
    ];
    const NETWORK: &[&str] = &[
        "could not resolve hostname",
        "name or service not known",
        "connection refused",
        "timed out",
        "timeout",
        "network is unreachable",
        "no route to host",
        "connection reset",
        "connection aborted",
    ];
    const SUBSYSTEM: &[&str] = &["subsystem request failed"];
    if TRUST.iter().any(|needle| haystack.contains(needle)) {
        return RemoteFailureKind::Trust;
    }
    if AUTH.iter().any(|needle| haystack.contains(needle)) {
        return RemoteFailureKind::Auth;
    }
    if SUBSYSTEM.iter().any(|needle| haystack.contains(needle)) {
        return RemoteFailureKind::Subsystem;
    }
    if NETWORK.iter().any(|needle| haystack.contains(needle)) {
        return RemoteFailureKind::Network;
    }
    RemoteFailureKind::Connect
}

impl fmt::Display for RemoteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let subject: &dyn fmt::Display = if self.remote.is_empty() {
            &self.kind
        } else {
            &self.remote
        };
        if matches!(
            self.kind,
            RemoteFailureKind::Protocol
                | RemoteFailureKind::Io
                | RemoteFailureKind::ShortRead
                | RemoteFailureKind::Deadline
        ) {
            write!(
                formatter,
                "{subject}: {} failed: {}",
                self.stage, self.detail
            )?;
        } else {
            write!(formatter, "{subject}: {}", self.detail)?;
        }
        if let Some(stderr) = &self.stderr {
            write!(formatter, "\nssh stderr: {stderr}")?;
        }
        if let Some(exit) = &self.exit {
            write!(formatter, "\nssh exit: {exit}")?;
        }
        if let Some(hint) = self.hint() {
            write!(formatter, "\nhint: {hint}")?;
        }
        Ok(())
    }
}

impl std::error::Error for RemoteError {}
