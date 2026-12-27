//! strop-server: the session (`Session`), the one loop every driver runs,
//! the bridge server (`--ui-stdio`) and the scripted drivers (headless,
//! replay). A presentation depends on this crate and on `strop-bridge`
//! (docs/specs/session.md).
#![deny(unreachable_pub)]

pub mod config;
mod frame_capture;
mod frames;
pub mod git;
mod headless;
pub mod host;
mod lane;
mod replay;
mod session;
#[cfg(feature = "terminal")]
pub mod terminal;
mod ui_stdio;

pub use frame_capture::{extend_covered_cells, paint};
pub use frames::{draw, frame_string};
pub use headless::run_script;
pub use replay::{run_full, write_script};
pub use session::{Delivery, FrameDue, Idle, Session, Step, Turn, WaitError};
pub use ui_stdio::{
    attach, list, negotiate, probe, serve, serve_session, stop, AlreadyRunning, Bound, Listed,
    Probe, SessionDir, StopOutcome, Transport,
};

/// Seed the tape and record the start step: what a live driver does once
/// the editor is configured, before it hands the editor to a session.
pub fn start(
    editor: &mut editor::Editor,
    message: Option<String>,
    open: Option<editor::trace::drive::StartupOpen>,
) -> std::io::Result<()> {
    editor.trace_state();
    if let Some(message) = message {
        editor.set_message(message);
    }
    if editor.tape().observes() {
        editor
            .tape()
            .seed(&editor::trace::seed::Seed::capture(editor)?)?;
    }
    let tick = editor.tape().sample_tick();
    editor.recorded_action(
        editor::trace::drive::Action::Start { open, watch: true },
        tick,
    )
}

use strop_engine::{editor, session as engine_session};
