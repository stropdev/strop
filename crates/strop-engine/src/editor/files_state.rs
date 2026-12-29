//! Consolidated file, remote, directory, watcher, and recovery state (`#501`, RFC D3).

use crate::effect::EngineSender;

pub(crate) struct FileState {
    pub(crate) remote: super::remote::RemoteState,
    pub(crate) directories: super::directory::DirectoryState,
    pub(crate) filesystem: super::filesystem::FsState,
    /// Filesystem notifications (0058 S7): the scope subscription, its
    /// bounded landing queue and the guarded-reload state.
    pub(crate) notify: super::notify::NotifyState,
    pub(crate) io: super::io::IoState,
    pub(crate) remote_completion: super::ex::complete::paths::RemoteCompletionState,
    /// Draft checkpoint/recovery (0056 AR04): durable dirty/scratch draft
    /// bytes in private state storage — a different product from session.
    pub(crate) recovery: super::recovery::RecoveryState,
}

impl FileState {
    pub(crate) fn new(
        remote: super::remote::RemoteState,
        events: EngineSender<super::events::EngineEvent>,
    ) -> Self {
        Self {
            remote,
            directories: super::directory::DirectoryState::default(),
            filesystem: super::filesystem::FsState::default(),
            notify: super::notify::NotifyState::default(),
            io: super::io::IoState::new(events.clone()),
            remote_completion: super::ex::complete::paths::RemoteCompletionState::new(
                events.clone(),
            ),
            recovery: super::recovery::RecoveryState::new(events),
        }
    }
}
