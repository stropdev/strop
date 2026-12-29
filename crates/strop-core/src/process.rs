//! Pure subprocess execution specification and port (#500).
//!
//! `strop-core` defines the request/output data and the [`ProcessPort`] trait;
//! `strop-host::process` implements it over OS process groups and bounded pipe
//! readers, and `strop-server` installs it on the editor at startup.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::worker::{CancelToken, FailureKind, Outcome};

/// Pure description of one bounded subprocess run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    /// Extra environment variables injected into the child process (`STROP_SOCKET`, #1179).
    pub env: Vec<(OsString, OsString)>,
    /// Written to the child's stdin, which is then closed; `None` gives it `/dev/null`.
    pub input: Option<Vec<u8>>,
    /// Optional wall-clock deadline; past it the runner kills the child's
    /// process group and fails with `FailureKind::Wait` (#1106).
    pub timeout: Option<std::time::Duration>,
}

/// What a child wrote, bounded per pipe.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Host port for running bounded subprocesses off the input thread.
pub trait ProcessPort: Send + Sync {
    fn run_bounded(
        &self,
        spec: ProcessSpec,
        limit: usize,
        token: &CancelToken,
    ) -> Outcome<RunOutput>;
}

/// Default port for a pure engine with no host process runner installed.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableProcess;

impl ProcessPort for UnavailableProcess {
    fn run_bounded(
        &self,
        _spec: ProcessSpec,
        _limit: usize,
        _token: &CancelToken,
    ) -> Outcome<RunOutput> {
        Outcome::failed(FailureKind::Unavailable, "no process runner installed")
    }
}
