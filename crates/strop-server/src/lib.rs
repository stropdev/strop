//! strop-server: the session (`Session`), the one loop every driver runs,
//! the bridge server (`--ui-stdio`) and the scripted drivers (headless,
//! replay). A presentation depends on this crate and on `strop-bridge`
//! (docs/specs/session.md).
#![deny(unreachable_pub)]

pub mod bench;
pub mod config;
pub mod ctl;
mod frame_capture;
mod frames;
mod headless;
pub mod host;
mod lane;
pub mod ports;
pub mod recording;
mod replay;
mod session;
mod startup;
mod ui_stdio;

pub use frame_capture::{extend_covered_cells, paint};
pub use frames::{draw, frame_string};
pub use replay::{run_full, write_script};
pub use session::{Delivery, FrameDue, Idle, Session, Step, Turn, WaitError};
pub use startup::{location, run_script, serve, serve_session, Startup, TerminalStartup};
pub use strop_engine::keymap::compat_report;
pub use strop_host::cap::{mint_host_caps, unix_seconds, HostCaps, LocalFs, ProcessEnv, Programs};
pub use strop_view::drop_colours;
pub use ui_stdio::{
    attach, connect_session, list, negotiate, probe, stop, AlreadyRunning, Bound, Listed, Probe,
    SessionDir, StopOutcome, Transport,
};

use strop_engine::{editor, session as engine_session};

/// The requests and reader handles a terminal needs, not worker completions.
pub mod input {
    pub use crate::ui_stdio::input_to_wire as to_wire;
    pub use strop_core::frontend_input::{
        Input, KeyCode, KeyEvent, KeyKind, KeyState, MediaKey, ModifierKey, Modifiers, MouseButton,
        MouseEvent, MouseKind, Wheel,
    };
    pub use strop_engine::editor::{
        events::{Request, RequestSender, StdinSink},
        interrupt::{is_interrupt, Interrupt},
    };
}
