//! The command line (plan 0110): how it opens, what a range is, and one
//! row per key action of `editor/cmdline/keys.rs` (a test pins both
//! directions). The commands themselves are not listed here — `?`
//! writes one row per command from the registry (`editor/ex/table`).
use super::super::{Binding, Handler};

const fn row(
    keys: &'static str,
    desc: &'static str,
    card: &'static str,
    id: &'static str,
) -> Binding {
    Binding {
        keys,
        desc,
        group: "Command",
        card,
        labels: &[],
        sections: &["cmdline"],
        live: true,
        readonly: true,
        id,
        handler: Handler::TextLine,
    }
}

/// A key of the open line: the line's reducer dispatches it, not the
/// Normal-mode trie.
const fn key(
    keys: &'static str,
    desc: &'static str,
    card: &'static str,
    id: &'static str,
) -> Binding {
    Binding {
        keys,
        desc,
        group: "Command",
        card,
        labels: &[],
        sections: &["cmdline"],
        live: true,
        readonly: true,
        id,
        handler: Handler::Contextual,
    }
}

pub(super) const ROWS: &[Binding] = &[
    row(
        ":",
        "the command line (from Visual it opens with '<,'>)",
        "command line",
        "cmdline-open",
    ),
    row(
        ":N :N,M :. :$ :% :'a :'<,'> :/pat/ :?pat? :.+N :N;+M",
        "ranges: lines, marks, searches and offsets; :N alone goes to the line",
        "line ranges",
        "cmdline-ranges",
    ),
    key(
        "enter ctrl-j ctrl-m",
        "run the line (a failed line says so in error ink)",
        "run command",
        "cmdline-run",
    ),
    key(
        "esc ctrl-[ ctrl-c",
        "cancel; the view returns to where it was",
        "cancel",
        "cmdline-cancel",
    ),
    key(
        "backspace ctrl-h",
        "delete before the cursor; on an empty line, cancel",
        "delete back",
        "cmdline-backspace",
    ),
    key(
        "delete",
        "delete under the cursor (at the end: before it)",
        "delete character",
        "cmdline-delete",
    ),
    key(
        "ctrl-w",
        "delete the word before the cursor",
        "delete word back",
        "cmdline-delete-word",
    ),
    key(
        "ctrl-u",
        "delete everything before the cursor",
        "delete to start",
        "cmdline-delete-to-start",
    ),
    key("left", "one character left", "move left", "cmdline-left"),
    key("right", "one character right", "move right", "cmdline-right"),
    key("ctrl-b home", "start of the line", "line start", "cmdline-home"),
    key(
        "ctrl-e end",
        "end of the line; with a completion selected: put back what was typed",
        "line end or revert",
        "cmdline-end",
    ),
    key(
        "ctrl-r",
        "insert a register (\" a-z 0 : / +); ctrl-r ctrl-w / ctrl-a: the word / WORD under the cursor",
        "insert register",
        "cmdline-register",
    ),
    key(
        "tab",
        "next completion, written into the line (after the last: what was typed)",
        "next completion",
        "cmdline-complete",
    ),
    key("s-tab", "previous completion", "prior completion", "cmdline-complete-back"),
    key(
        "ctrl-p",
        "older history line; previous completion while the menu is open",
        "older entry",
        "cmdline-older",
    ),
    key(
        "ctrl-n",
        "newer history line; next completion while the menu is open",
        "newer entry",
        "cmdline-newer",
    ),
    key(
        "up",
        "older history line that starts with what is typed; the row above once one is selected",
        "older prefix match",
        "cmdline-older-prefix",
    ),
    key(
        "down",
        "newer history line that starts with what is typed; the row below once one is selected",
        "newer prefix match",
        "cmdline-newer-prefix",
    ),
    key(
        "ctrl-y",
        "keep the selected completion, close the menu",
        "accept completion",
        "cmdline-accept",
    ),
    key("ctrl-d", "list the completions", "list completions", "cmdline-list"),
    key(
        "ctrl-f",
        "edit this line in the command-line window",
        "edit in window",
        "cmdline-window",
    ),
    key("ctrl-l", "repaint the screen", "redraw screen", "cmdline-repaint"),
    Binding {
        keys: "q: q/ q?",
        desc: "the command-line window: the : (or / ?) history as a buffer, the line being typed last",
        group: "Command",
        card: "history window",
        labels: &["command history", "search history /", "search history ?"],
        sections: &["cmdline"],
        live: true,
        readonly: true,
        id: "cmdline-window-open",
        handler: Handler::Contextual,
    },
    key(
        "enter",
        "in the command-line window: run the cursor's line (Insert too)",
        "run current line",
        "cmdline-window-run",
    ),
    key(
        "ctrl-c :q",
        "in the command-line window: close it",
        "close window",
        "cmdline-window-close",
    ),
    Binding {
        keys: ":r !cmd",
        desc: "insert a command's output below the cursor",
        group: "Command",
        card: "insert output",
        labels: &[],
        sections: &["cmdline"],
        live: true,
        readonly: false,
        id: "read-command",
        handler: Handler::Contextual,
    },
];
