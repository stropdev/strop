//! What the process may reach, minted once at startup (#1187, #1198).
//!
//! [`mint_host_caps`] is the only place that takes the clocks, the files and
//! the right to start programs, and reads the environment. `main` calls it and
//! every host port is built from the result, so nothing below it reaches the
//! machine on its own.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use strop_core::fs::Environment;
use tauten::cap::{Entropy, MonotonicClock, Subprocess, WallClock};

mod files;

pub use files::{Authority as LocalFs, Programs};

/// What this process may reach. Clones share the environment.
#[derive(Debug, Clone)]
pub struct HostCaps {
    pub wall_clock: WallClock,
    pub clock: MonotonicClock,
    pub files: LocalFs,
    pub programs: Programs,
    pub env: Arc<ProcessEnv>,
}

/// The variables strop reads, as they were at startup.
#[derive(Debug, Clone, Default)]
pub struct ProcessEnv {
    /// `HOME`.
    pub home: Option<PathBuf>,
    /// `PATH`.
    pub path: Option<OsString>,
    /// `XDG_CONFIG_HOME`.
    pub config_home: Option<PathBuf>,
    /// `XDG_DATA_HOME`.
    pub data_home: Option<PathBuf>,
    /// `XDG_STATE_HOME`.
    pub state_home: Option<PathBuf>,
    /// `XDG_RUNTIME_DIR`.
    pub runtime_dir: Option<PathBuf>,
    /// `NO_COLOR` is set to anything but nothing (no-color.org).
    pub no_color: bool,
    /// `TERM`, when it is text.
    pub term: Option<String>,
    /// `COLORTERM`, when it is text.
    pub color_term: Option<String>,
    /// `STROP_LOG`: where to record a trace.
    pub log: Option<PathBuf>,
    /// `STROP_SOCKET`: the control socket of the strop this runs inside.
    pub socket: Option<PathBuf>,
    /// `STROP_JOBS_BUDGET_MS`: how long a script waits for jobs to settle.
    pub jobs_budget: Option<Duration>,
}

impl ProcessEnv {
    /// `$XDG_CONFIG_HOME/strop`, or `~/.config/strop`.
    pub fn config_dir(&self) -> Option<PathBuf> {
        let base = self
            .config_home
            .clone()
            .or_else(|| Some(self.home.as_ref()?.join(".config")))?;
        Some(base.join("strop"))
    }

    /// Where session state lives: `$XDG_STATE_HOME`, or `~/.local/state`.
    pub fn state_root(&self) -> Option<PathBuf> {
        self.state_home
            .clone()
            .or_else(|| Some(self.home.as_ref()?.join(".local/state")))
    }

    /// What file operations need to find the native Trash.
    pub(crate) fn trash(&self) -> Environment {
        Environment {
            home: self.home.clone(),
            data_home: self.data_home.clone(),
        }
    }
}

/// Take the clocks and read the environment. Called once, by `main` or a test.
#[tauten::startup]
pub fn mint_host_caps() -> HostCaps {
    let directory = |name| std::env::var_os(name).map(PathBuf::from);
    HostCaps {
        wall_clock: WallClock::system(),
        clock: MonotonicClock::system(),
        files: LocalFs::acquire(Entropy::system()),
        programs: Programs(Subprocess::any()),
        env: Arc::new(ProcessEnv {
            home: directory("HOME"),
            path: std::env::var_os("PATH"),
            config_home: directory("XDG_CONFIG_HOME"),
            data_home: directory("XDG_DATA_HOME"),
            state_home: directory("XDG_STATE_HOME"),
            runtime_dir: directory("XDG_RUNTIME_DIR").filter(|dir| !dir.as_os_str().is_empty()),
            no_color: std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()),
            term: std::env::var("TERM").ok(),
            color_term: std::env::var("COLORTERM").ok(),
            log: directory("STROP_LOG"),
            socket: directory("STROP_SOCKET"),
            jobs_budget: std::env::var_os("STROP_JOBS_BUDGET_MS")
                .and_then(|raw| raw.to_str()?.parse().ok())
                .map(Duration::from_millis),
        }),
    }
}

/// Whole seconds since the Unix epoch; zero for a clock set before it.
pub fn unix_seconds(clock: WallClock) -> u64 {
    clock
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The editor's clock: time since it was built.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    clock: MonotonicClock,
    origin: Instant,
}

impl SystemClock {
    pub fn new(clock: MonotonicClock) -> Self {
        Self {
            clock,
            origin: clock.now(),
        }
    }
}

impl strop_core::clock::Clock for SystemClock {
    fn monotonic(&self) -> Duration {
        self.clock.elapsed_since(self.origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_directories_win_over_home() {
        let mut env = ProcessEnv {
            home: Some("/home/me".into()),
            ..ProcessEnv::default()
        };
        assert_eq!(env.config_dir(), Some("/home/me/.config/strop".into()));
        assert_eq!(env.state_root(), Some("/home/me/.local/state".into()));
        env.config_home = Some("/config".into());
        env.state_home = Some("/state".into());
        assert_eq!(env.config_dir(), Some("/config/strop".into()));
        assert_eq!(env.state_root(), Some("/state".into()));
        assert_eq!(ProcessEnv::default().config_dir(), None);
        assert_eq!(ProcessEnv::default().state_root(), None);
    }
}
