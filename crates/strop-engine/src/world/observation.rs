//! The editor's public read model (#501): pure serializable snapshot data
//! with zero dependency on `Editor`.

use serde::Serialize;
use serde_json::Value;
use strop_core::selection::Selection;

/// What an observer may know about the editor between two inputs: the
/// current buffer, where the selections are, which mode and prompt is
/// open, what the registers hold, how panes and tab pages are laid out,
/// and whether anything is unsaved. Offsets are bytes into [`text`].
///
/// [`text`]: Observation::text
#[tauten::persisted]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Observation {
    /// The current buffer's text, whole. Never serialised: the state JSON is
    /// embedded in session logs, which hold file text only when the user
    /// opts in. The `text` script directive prints it.
    #[serde(skip)]
    pub text: String,
    pub mode: String,
    /// The primary cursor's byte offset.
    pub cursor: usize,
    /// The primary cursor's line and byte column, 1-based, as Neovim counts.
    pub line: usize,
    pub col: usize,
    /// Every selection, the primary one first.
    pub selections: Vec<Selection>,
    /// The heads of the selections beyond the primary one.
    pub extra_cursors: Vec<usize>,
    /// The open command line, sigil first (`:2`); empty when none is open.
    pub cmdline: String,
    /// The echo row.
    pub message: String,
    /// The pane count, and the active pane's index.
    pub panes: usize,
    pub active_pane: usize,
    /// The window tree of the current tab page, as Vim's `winlayout()` with
    /// 1-based window numbers.
    pub layout: Value,
    /// The window tree of every tab page, and the current tab page's index.
    pub tabs: Vec<Value>,
    pub active_tab: usize,
    /// A picker is open, its query, how many items it lists, and whether it
    /// is still receiving them.
    pub picker: bool,
    pub picker_input: Option<String>,
    pub picker_items: Option<usize>,
    pub picker_streaming: Option<bool>,
    /// The unnamed register's text.
    pub register: String,
    /// The registers `0 1 2 - a b`.
    pub registers: std::collections::BTreeMap<String, String>,
    /// The current buffer has unsaved changes; how many buffers do.
    pub dirty: bool,
    pub dirty_buffers: usize,
    pub completion: Value,
}
