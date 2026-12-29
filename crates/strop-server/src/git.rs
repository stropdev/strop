//! The Git service's wiring (#532): the engine reaches Git only through the
//! `strop_git::port::Git` port its model crate defines, and this is where the I/O
//! crate's implementation (libgit2, the bounded `git` process, the SSH channel) is
//! installed. An editor that never calls it finds no repository and refuses every
//! Git read.
use strop_engine::editor::Editor;

/// The service that reaches repositories on this machine and over SSH.
pub fn service() -> std::sync::Arc<dyn strop_git::port::Git> {
    std::sync::Arc::new(strop_host::git::LocalGit)
}

/// The supervised OS worker runtime for tests that construct an `Editor` directly.
pub fn worker_runtime() -> std::sync::Arc<dyn strop_core::worker::WorkerRuntime> {
    strop_host::worker::runtime()
}

/// The host local filesystem port for tests that construct an `Editor` directly.
pub fn local_fs() -> std::sync::Arc<dyn strop_core::fs::LocalFsPort> {
    strop_host::fs::local_fs_port()
}

/// The host LSP port for tests that construct an `Editor` directly.
pub fn lsp_host() -> std::sync::Arc<dyn strop_host::lsp::LspHostPort> {
    strop_host::lsp::host_port()
}

/// The host picker I/O port for tests that construct an `Editor` directly.
pub fn picker_io() -> std::sync::Arc<dyn strop_picker::io::PickerIo> {
    std::sync::Arc::new(strop_host::picker::LocalPickerIo)
}

/// Install it: every Git read the editor makes goes to libgit2 and `git`.
pub fn install(editor: &mut Editor) {
    editor.set_worker_runtime(strop_host::worker::runtime());
    editor.set_local_fs(strop_host::fs::local_fs_port());
    editor.set_lsp_host(strop_host::lsp::host_port());
    editor.set_git_service(service());
}

/// Install Git backed by startup-minted narrow capabilities (#1187, TAU-S050).
pub fn install_with_caps(
    editor: &mut Editor,
    wall_clock: tauten::cap::WallClock,
    subprocess: tauten::cap::Subprocess,
) {
    editor.set_worker_runtime(strop_host::worker::runtime());
    editor.set_local_fs(strop_host::fs::local_fs_port());
    editor.set_lsp_host(strop_host::lsp::host_port());
    editor.set_git_service(std::sync::Arc::new(strop_host::git::CappedGit::new(
        wall_clock, subprocess,
    )));
}
