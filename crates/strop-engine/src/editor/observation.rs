//! The editor's public read model.
//!
//! One value that tests, headless scripts and (later) the bridge read the
//! editor through, so that nothing outside the engine reaches into
//! `Editor`'s fields. The same value is the `state` directive's JSON; the
//! field names are the contract the differential harness reads.

use serde::Serialize;
use serde_json::Value;
use strop_core::selection::Selection;

use super::{tabs, Editor, Layout};

/// What an observer may know about the editor between two inputs: the
/// current buffer, where the selections are, which mode and prompt is
/// open, what the registers hold, how panes and tab pages are laid out,
/// and whether anything is unsaved. Offsets are bytes into [`text`].
///
/// [`text`]: Observation::text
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
    pub terminal: Option<Value>,
    pub completion: Value,
}

impl Observation {
    /// `with_text` false leaves [`Observation::text`] empty: the state JSON
    /// never carries it, and the session log reads that JSON on every action.
    pub(super) fn of(editor: &Editor, with_text: bool) -> Observation {
        let registers = ['0', '1', '2', '-', 'a', 'b']
            .into_iter()
            .map(|name| (name.to_string(), editor.register(Some(name)).text))
            .collect();
        let sels = editor.sels();
        let selections = std::iter::once(sels.primary())
            .chain(sels.extra_heads().iter().copied())
            .collect();
        Observation {
            text: if with_text {
                editor.buf().text().to_string()
            } else {
                String::new()
            },
            // an open command line is its own state (the differential
            // harness compares it with Neovim's `mode()`)
            mode: if editor.terminal_input_active() {
                "TERMINAL"
            } else if editor.cmdline.is_open() {
                "COMMAND"
            } else {
                editor.mode.chip()
            }
            .to_owned(),
            cursor: editor.head(),
            line: editor.buf().line_of(editor.head()).saturating_add(1),
            col: editor.buf().col_of(editor.head()).saturating_add(1),
            selections,
            extra_cursors: editor.extra_selections().iter().map(|s| s.head).collect(),
            cmdline: editor.cmdline.text().to_owned(),
            message: editor.message.clone(),
            panes: editor.panes.len(),
            active_pane: editor.active_pane,
            layout: editor.layout().outline(),
            tabs: editor.tabs.layouts().map(Layout::outline).collect(),
            active_tab: tabs::current(editor),
            picker: editor.picker_open(),
            picker_input: editor
                .picker
                .as_ref()
                .map(|glue| glue.picker.input.text().to_string()),
            picker_items: editor.picker.as_ref().map(|glue| glue.picker.items.len()),
            picker_streaming: editor.picker.as_ref().map(|glue| glue.picker.streaming),
            register: editor.register(None).text,
            registers,
            dirty: editor.buf().is_dirty(),
            dirty_buffers: editor
                .docs
                .iter()
                .filter(|(_, doc)| doc.buf().is_dirty())
                .count(),
            terminal: editor.terminal_status(editor.current()),
            completion: editor.completion_snapshot(true),
        }
    }
}
