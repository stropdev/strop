//! Consolidated editing state: key walker, insert session, places, and repeat (`#501`, RFC D3).

pub(crate) struct EditingState {
    /// The input walker (0008 stage 2): typed parser state for
    /// counts/registers/operators/prefixes — pending stays for the
    /// free-text lines only.
    pub(crate) walker: super::input::Walker,
    /// What an Insert session keeps: snippet, block insert, replay, count and
    /// the keys beyond typing (#501, `docs/specs/state.md` E-insert).
    pub(crate) insert_session: super::insert_session::InsertSession,
    /// The places a command goes back to: marks, `gv`, `gi`, the `g;` walk, the
    /// undo browser and occurrence sessions (#501, `docs/specs/state.md` E-edit).
    pub(crate) places: super::places::Places,
    /// What the repeat keys replay: `.`, `;`, `n`, `@`, and the registers
    /// they read (#501, `docs/specs/state.md` E-repeat).
    pub(crate) repeat: super::repeat::Repeat,
    /// Compiled declarative `[keys.{normal,visual,insert}]` runtime (#80).
    pub(crate) user_keys: super::user_keys::UserKeyRuntime,
}

impl Default for EditingState {
    fn default() -> Self {
        Self {
            walker: super::input::Walker::new(),
            insert_session: super::insert_session::InsertSession::default(),
            places: super::places::Places::default(),
            repeat: super::repeat::Repeat::default(),
            user_keys: super::user_keys::UserKeyRuntime::default(),
        }
    }
}
