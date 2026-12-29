//! The engine's Git flows against real repositories and the real `git` (#532). The engine
//! reaches Git only through the `strop_git::port::Git` port and names no I/O crate, so the
//! tests that need a real index, real blobs and real `git` runs live here, where the server's
//! service is wired in. They reach the editor through its public API plus the `seam_*`
//! helpers of `strop_engine::editor::test_support`.

mod bases;
mod conflicts;
mod gutter;
mod head_lines;
mod hunks;
mod line_selection;
mod memory;
mod native_paths;
mod work;

/// Make every editor these tests build use the server's Git service.
fn real_git() {
    strop_engine::editor::test_support::git::provide(strop_server::git::service());
    strop_engine::editor::test_support::git::provide_runtime(strop_server::git::worker_runtime());
    strop_engine::editor::test_support::git::provide_local_fs(strop_server::git::local_fs());
    strop_engine::editor::test_support::git::provide_lsp_host(strop_server::git::lsp_host());
    strop_engine::editor::test_support::git::provide_picker_io(strop_server::git::picker_io());
}
