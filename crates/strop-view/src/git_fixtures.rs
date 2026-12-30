//! Git fixtures for the view's tests: the engine's, with the real Git service named first.
//! The engine names no I/O crate (#532), so a test that renders a real repository's status,
//! log or blame hands it the service itself.

use std::path::Path;
use std::sync::Arc;

use strop_engine::editor::test_support::git as engine;
use strop_engine::editor::Editor;

pub(crate) use engine::{
    git_out, log_rows_fixture, pump, pump_hunks, pump_ready, settle, settle_dives, settle_work,
};

pub(crate) fn install_host_ports() {
    let caps = strop_host::cap::mint_host_caps();
    engine::provide(Arc::new(strop_host::git::LocalGit::new(caps.clone())));
    engine::provide_runtime(strop_host::worker::runtime());
    engine::provide_local_fs(strop_host::fs::local_fs_port(&caps));
    engine::provide_lsp_host(strop_host::lsp::host_port(&caps));
    engine::provide_picker_io(strop_host::picker::port(&caps));
}

/// See `test_support::git::fixture`.
pub(crate) fn fixture() -> (tempfile::TempDir, Editor) {
    install_host_ports();
    engine::fixture()
}

/// See `test_support::git::work_fixture`.
pub(crate) fn work_fixture() -> (tempfile::TempDir, Editor) {
    install_host_ports();
    engine::work_fixture()
}

/// See `test_support::git::editor_in`.
pub(crate) fn editor_in(root: &Path, file: &str) -> Editor {
    install_host_ports();
    engine::editor_in(root, file)
}
