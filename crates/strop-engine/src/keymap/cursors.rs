//! How every editing row meets several cursors (many-selections RFC §1):
//! it acts at each cursor or selection, or at one for a stated reason. A
//! row of the editing or Visual sections that declares neither fails the
//! table test, the way an unlisted key fails the help coverage test.

/// One row's answer to several cursors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursors {
    /// Resolved and applied at every cursor as one batch and one undo step.
    Each,
    /// Acts at the primary only, for this reason; typed with several
    /// cursors it drops the others first and says "1 of N cursors".
    One(&'static str),
    /// Edits no text at a cursor: it moves, selects, reads, or works on
    /// the buffer or the editor as a whole.
    NoEdit,
}

/// The declaration for row `id`, or None for a row that has none.
pub fn cursors(id: &str) -> Option<Cursors> {
    use Cursors::{Each, NoEdit, One};
    Some(match id {
        "operators"
        | "line-ops"
        | "op-alias-d"
        | "op-alias-c"
        | "op-alias-y"
        | "op-alias-s"
        | "op-alias-x"
        | "op-alias-x-back"
        | "subst-line"
        | "surround-add"
        | "surround-replace"
        | "surround-delete"
        | "insert-entries"
        | "paste"
        | "paste-after"
        | "paste-indent-after"
        | "paste-indent-before"
        | "replace-char"
        | "join"
        | "join-raw"
        | "repeat"
        | "toggle-case"
        | "number-add"
        | "number-subtract" => Each,
        "visual-delete"
        | "visual-yank"
        | "visual-change"
        | "visual-indent"
        | "visual-dedent"
        | "visual-upper"
        | "visual-lower"
        | "visual-toggle-case"
        | "visual-rot13"
        | "visual-comment-operator"
        | "visual-delete-lines"
        | "visual-yank-lines"
        | "visual-change-lines"
        | "visual-put"
        | "visual-put-keep"
        | "visual-join"
        | "visual-join-raw"
        | "visual-replace"
        | "visual-insert"
        | "visual-append"
        | "visual-add"
        | "visual-subtract"
        | "visual-comment"
        | "visual-surround" => Each,
        "filter-operator" | "visual-filter" | "visual-pipe-shell" => {
            One("a filter runs one command over one range of lines")
        }
        "substitute-again" | "substitute-again-all" => {
            One("a substitution acts on the primary's line")
        }
        "insert-at-last" => One("the last insert is one place"),
        "replace-mode" => One("Replace mode overtypes at one cursor"),
        "visual-block" => One("a block is one rectangle"),
        "visual-clip-yank" => One("the clipboard takes the primary selection"),
        "write-quit"
        | "quit-discard"
        | "occurrence-next"
        | "occurrence-all"
        | "redo"
        | "undo-redo"
        | "macro-record"
        | "macro-play"
        | "cursor-toggle"
        | "objects"
        | "match-bracket"
        | "match-select"
        | "reg-clipboard"
        | "reg-named"
        | "reselect-visual"
        | "visual-enter"
        | "visual-swap"
        | "visual-search"
        | "visual-search-back"
        | "visual-mark-set"
        | "visual-objects"
        | "visual-git-prefix"
        | "visual-line-history"
        | "visual-permalink-yank"
        | "visual-permalink-open"
        | "visual-selections-prefix"
        | "visual-selection-drop" => NoEdit,
        _ => return None,
    })
}
