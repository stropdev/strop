//! The environment values the engine reads (docs/specs/scheduler.md,
//! `SCHED-9`: the engine reads no environment variable). The presentation
//! captures them once at startup and installs them with
//! `Editor::set_host_env`; an editor nobody gave any sees none.
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostEnv {
    /// `HOME`: what `:cd ~` and host-data completion resolve against.
    pub home: Option<PathBuf>,
    /// `PATH`: where a language server's command is looked for.
    pub path: Option<OsString>,
}
