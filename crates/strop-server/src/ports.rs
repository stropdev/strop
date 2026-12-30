//! The host ports an editor runs on. The engine reaches processes, files, language servers and
//! Git only through ports its model crates define; this is where strop-host's implementations,
//! built from the capabilities `main` minted, are installed (#532, #1198).
use std::sync::Arc;
use strop_engine::editor::Editor;
use strop_host::cap::HostCaps;

/// What every session needs: workers, processes, files, language servers and the trace.
pub fn install(editor: &mut Editor, caps: &HostCaps) {
    editor.set_worker_runtime(strop_host::worker::runtime());
    editor.set_process_port(strop_host::process::port(caps));
    editor.set_local_fs(strop_host::fs::local_fs_port(caps));
    editor.set_lsp_host(strop_host::lsp::host_port(caps));
    editor.set_trace_sink(strop_host::trace::global_events());
}

/// [`install`] and the rest of a live editor: Git, the picker's file access, the tape and the
/// clock. An editor without Git finds no repository and refuses every Git read.
pub fn install_live(editor: &mut Editor, caps: &HostCaps) {
    install(editor, caps);
    editor.set_tape_sink(strop_host::trace::global_sink(caps));
    editor.set_picker_io(strop_host::picker::port(caps));
    editor.set_clock(Arc::new(strop_host::cap::SystemClock::new(caps.clock)));
    editor.set_git_service(Arc::new(strop_host::git::LocalGit::new(caps.clone())));
}
