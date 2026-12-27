//! The environment values the engine reads (docs/specs/scheduler.md,
//! `SCHED-9`: the engine reads no environment variable). The server
//! captures them once at startup and installs them with
//! `Editor::set_host_env`; an editor nobody gave any sees none.
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostEnv {
    /// `HOME`: home-relative commands, SSH destinations and native Trash.
    pub home: Option<PathBuf>,
    /// `PATH`: where a language server's command is looked for.
    pub path: Option<OsString>,
    /// `XDG_DATA_HOME`: the optional override for native Trash storage.
    pub data_home: Option<PathBuf>,
}
