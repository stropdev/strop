//! Startup-minted narrow capabilities for host adapters (#1187, TAU-S050 / TAU-S051).
//!
//! Capabilities (`ReadDir`, `WriteDir`, `WallClock`, `MonotonicClock`,
//! `Subprocess`) are minted exclusively inside `#[tauten::startup]` and passed
//! narrowly into the `strop-*-io` crates.

use std::path::Path;
use std::time::{Duration, Instant};

use tauten::cap::{MonotonicClock, ReadDir, Subprocess, WallClock, WriteDir};

/// Narrow host capabilities minted once at process/session startup.
#[derive(Debug, Clone)]
pub struct HostCaps {
    pub wall_clock: WallClock,
    pub monotonic_clock: MonotonicClock,
    pub git_subprocess: Subprocess,
    pub state_dir: Option<WriteDir>,
    pub workspace_dir: Option<ReadDir>,
}

/// Mint narrow host capabilities at the startup boundary (TAU-S050).
#[tauten::startup]
pub fn mint_host_caps(state_dir: Option<&Path>, workspace_dir: Option<&Path>) -> HostCaps {
    let wall_clock = WallClock::system();
    let monotonic_clock = MonotonicClock::system();
    let git_subprocess = Subprocess::allow(["git"]);
    let state_dir = state_dir.and_then(|dir| WriteDir::open(dir).ok());
    let workspace_dir = workspace_dir.and_then(|dir| ReadDir::open(dir).ok());
    HostCaps {
        wall_clock,
        monotonic_clock,
        git_subprocess,
        state_dir,
        workspace_dir,
    }
}

/// Monotonic clock adapter implementing [`strop_core::clock::Clock`] from a
/// startup-minted [`tauten::cap::MonotonicClock`].
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    clock: MonotonicClock,
    origin: Instant,
}

impl SystemClock {
    pub fn new(clock: MonotonicClock) -> Self {
        let origin = clock.now();
        Self { clock, origin }
    }

    pub fn capability(&self) -> MonotonicClock {
        self.clock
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
    use strop_core::clock::Clock;

    #[test]
    fn startup_mints_narrow_caps_and_confines_directories() {
        let state = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("hello.txt"), b"hi").unwrap();

        let caps = mint_host_caps(Some(state.path()), Some(workspace.path()));
        let clock = SystemClock::new(caps.monotonic_clock);
        let _ = clock.monotonic();

        let ws = caps.workspace_dir.as_ref().expect("workspace ReadDir");
        assert_eq!(ws.read("hello.txt").unwrap(), b"hi");
        assert!(ws.read("../escape.txt").is_err());

        let st = caps.state_dir.as_ref().expect("state WriteDir");
        st.write("marker.txt", b"ok").unwrap();
        assert_eq!(st.as_read_dir().read("marker.txt").unwrap(), b"ok");
        assert!(st.write("../escape.txt", b"no").is_err());

        assert!(!caps.git_subprocess.is_allowed("sh"));
        assert!(caps.git_subprocess.run("sh", &[]).is_err());
        assert!(caps.git_subprocess.is_allowed("git"));
    }
}
