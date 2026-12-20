//! The terminal service's wiring (#532): the engine reaches a terminal only
//! through the `strop_terminal::port::Host` port its model crate defines, and
//! this is where the I/O crate's implementation (PTYs, the emulator, the
//! session threads) is installed. A build without the `terminal` feature
//! never calls it; the engine's default host then refuses every session.
use strop_engine::editor::Editor;

/// Install the host that starts sessions on this machine's PTYs.
pub fn install(editor: &mut Editor) {
    editor.set_terminal_host(std::sync::Arc::new(strop_terminal_io::LocalHost));
}
