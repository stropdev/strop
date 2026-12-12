//! The port the engine reaches terminal sessions through (#532, decision 3:
//! S2). This crate holds the model; the I/O crate (`strop-terminal-io`)
//! holds the PTY, the emulator and the threads, and implements [`Host`].
//! The presentation installs one at startup; without one, a [`Unavailable`]
//! host refuses every session.
use crate::{
    launch::Launch,
    model::{Geometry, Palette, SessionId, Update},
    Error,
};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::Arc,
};
use strop_core::{frontend_input::Input, theme::ThemeId};

/// A remote machine's way of running a command in a local terminal: the
/// local program and arguments (`ssh -tt ...`) that run `argv` on the other
/// side in `directory`.
pub trait RemoteShell: Send + Sync + std::fmt::Debug {
    fn command(&self, argv: &[&OsStr], directory: &Path) -> (OsString, Vec<OsString>);
}

/// The caller's choice of where the shell runs (0090 §4).
#[derive(Debug, Clone)]
pub enum Target {
    /// This machine: the launch runs as given.
    Local,
    /// The endpoint behind the shell: the launch's program, arguments and
    /// directory are the remote side's (see [`Launch::shell_remote`]).
    Remote(Arc<dyn RemoteShell>),
}

/// Everything one session needs to start.
pub struct Start {
    pub session: SessionId,
    pub target: Target,
    pub launch: Launch,
    pub geometry: Geometry,
    pub keyboard: u8,
    pub palette: Option<Palette>,
    /// Called from the session's own thread when it has an update to take.
    pub notify: Arc<dyn Fn(SessionId) + Send + Sync>,
}

/// One running session: the bounded frontend handle. Callers only enqueue
/// intents or take immutable updates.
pub trait Session: Send {
    fn input(&self, value: Input) -> Result<(), Error>;
    fn resize(&self, geometry: Geometry) -> Result<(), Error>;
    fn focus(&self, focused: bool) -> Result<(), Error>;
    fn set_theme(&self, theme: ThemeId) -> Result<(), Error>;
    fn stop(&mut self);
    fn pending(&self) -> bool;
    /// What the session owes the frontend beyond its start and stop: queued input, an update
    /// not yet taken, a theme not yet applied. Read live from the session's own counters.
    fn owed(&self) -> Arc<dyn Fn() -> bool + Send + Sync>;
    fn take_update(&self) -> Option<Update>;
}

/// Starts sessions. Implemented by the I/O crate.
pub trait Host: Send + Sync {
    /// The launch of the user's local shell in `directory`, optionally
    /// running `command`: the shell and the environment it inherits are
    /// this machine's to name.
    fn shell(&self, directory: PathBuf, command: Option<OsString>) -> Launch;
    fn start(&self, request: Start) -> Result<Box<dyn Session>, Error>;
}

/// The host of a build without terminal support: no session can start.
#[derive(Debug, Clone, Copy, Default)]
pub struct Unavailable;

impl Host for Unavailable {
    fn shell(&self, directory: PathBuf, command: Option<OsString>) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            arguments: command.map_or_else(Vec::new, |command| vec!["-c".into(), command]),
            directory,
            environment: Vec::new(),
        }
    }

    fn start(&self, _request: Start) -> Result<Box<dyn Session>, Error> {
        Err(Error::Unavailable("built without terminal support".into()))
    }
}
