//! What the repeat keys replay and the registers they read: `.` (the last
//! change), `;` and `,` (the last find), `n` and `N` (the last search), `q`
//! and `@` (macros) and the register store. One owner, so a command that
//! repeats reaches one value (#501, `docs/specs/state.md` `E-repeat`).

use super::{dot, LastSearch};
use crate::reducers::editing::macros;
use crate::world::registers::RegisterStore;
use strop_core::frontend_input::Key;

#[derive(Default)]
pub(crate) struct Repeat {
    /// Last `f/F/t/T` find: (char, backward, till). `;` and `,` replay it.
    pub(crate) last_find: Option<(char, bool, bool)>,
    /// Armed by `/`/`?`/`*`/`#` searches. `n`/`N` replay it; the render
    /// highlights matches persistently (rootle: current match underlined).
    pub(crate) last_search: Option<LastSearch>,
    pub(crate) registers: RegisterStore,
    /// Macro recording (0016): the register being recorded into.
    pub(crate) recording: Option<macros::Recording>,
    /// Recorded macros: register → key events.
    pub(crate) macros: std::collections::HashMap<char, Vec<Key>>,
    /// The last replayed macro register (@@).
    pub(crate) last_macro: Option<char>,
    /// Macro self-replay depth guard.
    pub(crate) macro_depth: usize,
    /// What `.` repeats: the last change and its Insert's text.
    pub(crate) dot: dot::Dot,
}
