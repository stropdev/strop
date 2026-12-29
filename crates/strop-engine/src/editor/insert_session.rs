//! What an Insert session keeps while it lasts and just after: the snippet
//! being walked, a block insert, the keys beyond typing, the text recorded
//! for `.` and the count (#501, `docs/specs/state.md` `E-insert`).

use super::{block, insert};

pub(crate) struct InsertSession {
    pub(crate) snippet: Option<crate::world::snippet::SnippetSession>,
    /// The rows and cell edge owned by an ongoing block insert/change.
    pub(crate) block_insert_state: Option<block::BlockInsertState>,
    /// What the Insert keys beyond typing remember (`insert/keys.rs`).
    pub(crate) insert_keys: insert::keys::InsertKeys,
    pub(crate) recording_insert: Option<String>,
    pub(crate) insert_replay: Option<Vec<insert::replay::InsertStep>>,
    pub(crate) last_insert_replay: Vec<insert::replay::InsertStep>,
    /// vim insert counts: `3i…`/`2o` repeat the session's text (o/O
    /// repeat the opened line too — `insert_open` carries it).
    pub(crate) insert_count: usize,
    pub(crate) insert_open: Option<String>,
}

impl Default for InsertSession {
    fn default() -> Self {
        Self {
            snippet: None,
            block_insert_state: None,
            insert_keys: insert::keys::InsertKeys::default(),
            recording_insert: None,
            insert_replay: None,
            last_insert_replay: Vec::new(),
            insert_count: 1,
            insert_open: None,
        }
    }
}
