//! What the engine asks of its host after a step. Scheduling the steps (the
//! turn, the frame, the idle sleep and the shutdown order) belongs to the
//! session in `strop-server`.

/// Everything the engine asks of its host after one step (#526). The
/// one-shot fields are set for the step that caused them and not repeated;
/// the state fields hold the current value on every step. A presentation
/// reads no other state of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOutputs {
    /// Copy this text to the system clipboard. Once.
    pub set_clipboard: Option<String>,
    /// Paint every cell, not only what changed. Once.
    pub repaint: bool,
    pub cursor_style: CursorStyle,
    /// Whether the host delivers mouse reports (`:set mouse`).
    pub mouse_capture: bool,
    /// Suspend the TUI process to the parent shell (`SIGTSTP` / `SIGCONT`). Once.
    pub suspend: bool,
    /// Detach the current client from a `session serve` editor (`:detach`, #1100). Once.
    pub detach: bool,
    /// The editor is done: stop the loop and shut down.
    pub quit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorStyle {
    pub shape: CursorShape,
    pub blinking: bool,
}
