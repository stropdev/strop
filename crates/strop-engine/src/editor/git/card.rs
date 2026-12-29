//! Under-line hunk preview card (#1057): pins the exact hunk and origin
//! snapshot shown to the user so `Enter`, `Space g s`, `Space g X` and
//! `Space g u` never drift onto a different hunk when the gutter moves.

use std::sync::Arc;

use crate::view::HunkCard as PaintHunkCard;
use strop_core::frontend_input::Key;
use strop_core::worker::WorkerId;
use strop_git::{Hunk, RepoTarget};

use super::git_memory::{HunkOrigin, PreparedDiff};
use super::Editor;

/// Engine-owned state for an open A5 hunk preview card.
#[derive(Debug, Clone)]
pub(in crate::editor) struct HunkCard {
    pub origin: HunkOrigin,
    pub repo: RepoTarget,
    pub git_view: WorkerId,
    pub hunk: Arc<Hunk>,
    pub staged: bool,
    pub index: usize,
    pub total: usize,
    pub added: usize,
    pub deleted: usize,
}

impl HunkCard {
    pub(in crate::editor) fn paint(&self, inset: usize, tab: usize) -> Arc<PaintHunkCard> {
        Arc::new(PaintHunkCard {
            staged: self.staged,
            index: self.index,
            total: self.total,
            added: self.added,
            deleted: self.deleted,
            hunk: self.hunk.clone(),
            inset,
            tab,
        })
    }
}

/// Dispatch one key while `InputOwner::HunkCard` owns input.
/// `Esc` and `q` close the card; `Enter` promotes it to the full read-only
/// `git hunk` buffer; direct single-key `s` (stage), `u` (unstage), `X`
/// (discard) and `]c`/`[c` (next/prev hunk, reopening the card) act on the
/// pinned hunk (#1192); `Space g s/X/u` also continue to flow through the
/// shared leader walker; every other key closes the card and forwards to the
/// document.
pub(in crate::editor) fn feed_hunk_card(editor: &mut Editor, key: Key) {
    if key == Key::Esc {
        editor.close_hunk_card();
        editor.editing.walker.clear();
        return;
    }
    if editor.editing.walker.is_ground() {
        if key == Key::Char('q') {
            editor.close_hunk_card();
        } else if key == Key::Enter {
            open_hunk_card_full_view(editor);
        } else if key == Key::Char('s') {
            editor.stage_hunk();
        } else if key == Key::Char('u') {
            editor.unstage_hunk();
        } else if key == Key::Char('X') {
            editor.discard_hunk();
        } else if key == Key::CtrlL {
            editor.world.needs_repaint = true;
        } else if matches!(key, Key::Char(' ' | ']' | '[')) {
            editor.feed_document(key);
        } else {
            editor.close_hunk_card();
            editor.feed_document(key);
        }
        return;
    }
    if (editor.editing.walker.at_prefix(&["]"]) || editor.editing.walker.at_prefix(&["["]))
        && key == Key::Char('c')
    {
        editor.close_hunk_card();
        editor.feed_document(key);
        editor.preview_hunk();
        return;
    }
    if editor.editing.walker.at_prefix(&["space"]) && key == Key::Char('g') {
        editor.feed_document(key);
        return;
    }
    if editor.editing.walker.at_prefix(&["space", "g"]) && matches!(key, Key::Char('s' | 'X' | 'u'))
    {
        editor.feed_document(key);
        return;
    }
    editor.close_hunk_card();
    editor.feed_document(key);
}

/// Promote an open hunk card to today's full read-only `git hunk` buffer,
/// checking that its pinned origin is still current.
fn open_hunk_card_full_view(editor: &mut Editor) {
    let Some(card) = editor.git.work.hunk_card.take() else {
        return;
    };
    let same_doc = card.origin.buffer == editor.current()
        && editor
            .world
            .docs
            .get(card.origin.buffer)
            .is_some_and(|d| d.buf().revision() == card.origin.revision);
    if !same_doc {
        editor.world.message = "buffer changed — reopen the hunk preview".into();
        return;
    }
    let same_git = editor
        .git_context()
        .is_some_and(|context| context.repo == card.repo)
        && editor.git.view == card.git_view;
    if !same_git {
        editor.world.message = "git state changed — reopen the hunk preview".into();
        return;
    }
    let label = strop_core::layout::printable_text(card.origin.rel.to_string_lossy()).into_owned();
    let diff = PreparedDiff::new(label, vec![card.hunk.as_ref().clone()]);
    editor.open_delta("git hunk", diff, Some(card.origin), None);
}
