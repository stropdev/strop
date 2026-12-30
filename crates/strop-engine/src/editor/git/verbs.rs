//! Hunk verbs (`Space g X` discard, `Space g s` stage, `Space g u` unstage,
//! `Space g p` preview) operating on an open hunk card, a `git hunk` surface,
//! or the active buffer's cursor line.
use std::sync::Arc;
use strop_git::Hunk;

use super::card::HunkCard;
use super::command::{HunkCommand, SelectedHunk};
use crate::editor::git_memory::{self, GitMutation, MutationKey, MutationOp};
use crate::editor::Editor;

/// What a hunk verb (`Space g X`/`g s`/`g u`) targets from the current view.
enum HunkTarget {
    /// Not on a hunk card or hunk surface: act on the cursor's own buffer.
    NotASurface,
    /// A hunk card or hunk surface whose origin still matches.
    Fresh {
        buffer: strop_core::id::DocumentId,
        hunk: Arc<Hunk>,
        rel: std::path::PathBuf,
        /// The origin buffer was untracked when captured: undo refuses.
        untracked: bool,
        /// True when the previewed hunk came from the staged (HEAD → index) edge.
        staged: bool,
        /// True when triggered from an open under-line card (active buffer).
        from_card: bool,
    },
    /// The origin buffer or Git view changed since the preview opened —
    /// applying the stored region would cut or stage the wrong lines.
    Stale { message: &'static str },
}

fn say_hunk_discarded(editor: &mut Editor) {
    editor.say(crate::editor::feedback::Notice {
        kind: crate::view::EchoKind::Message,
        text: "hunk discarded".into(),
        hints: vec![crate::view::KeyHint {
            keys: "u",
            label: "brings it back".into(),
            short: None,
            rank: 0,
        }],
        right: None,
        second: None,
    });
}

/// Apply `hunk`'s reverse to buffer `idx`: pure deletions reinsert,
/// pure additions drop, changes swap old content back — one
/// pre-edit Replacement through the gateway. `untracked` names an
/// origin with no HEAD content to restore from.
fn restore_hunk_in(
    editor: &mut Editor,
    idx: strop_core::id::DocumentId,
    hunk: &Hunk,
    untracked: bool,
) -> bool {
    if editor.doc(idx).buf().path.is_none() || untracked {
        return false; // nothing in HEAD to restore from
    }
    // byte-precise restore text (0020 §7): the hunk's own old-side
    // lines carry CRLF and missing-final-newline exactly — the
    // str::lines + LF join it replaces could not
    let old: String = {
        let mut bytes = Vec::new();
        for l in hunk
            .lines
            .iter()
            .filter(|l| l.origin != strop_git::LineOrigin::Addition)
        {
            bytes.extend_from_slice(&l.bytes_with_terminator());
        }
        match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => {
                editor.world.message = format!("hunk contains non-UTF-8 text: {error}");
                return false;
            }
        }
    };

    // one validated replacement through the gateway (0024) — the
    // base-revision check refuses a drifted hunk
    let base = editor.doc(idx).buf().revision();
    // Header extents include context; the restored old side includes the
    // same context. Mixing changed-only bounds with full text duplicates it.
    let first = hunk.new_first();
    let start = editor
        .doc(idx)
        .buf()
        .line_start(first)
        .min(editor.doc(idx).buf().len_bytes());
    let end = if hunk.new_count == 0 {
        start
    } else {
        editor
            .doc(idx)
            .buf()
            .line_start(first.saturating_add(hunk.new_count))
            .min(editor.doc(idx).buf().len_bytes())
    };
    let replacement = strop_core::Replacement::new(strop_core::Range::charwise(start, end), old);
    if let Err(error) = editor.apply(idx, base, vec![replacement], false) {
        editor.world.message = match error {
            crate::editor::transact::TransactError::Edit(
                strop_core::EditError::StaleRevision { .. },
            ) => "buffer changed — reopen the hunk preview".into(),
            other => format!("hunk discard failed: {other}"),
        };
        return false;
    }
    // cursor placement: the target's own pane moves to the first
    // restored line — the first change region starts at the same row on
    // both sides, a pure deletion's at the row its lines come back to
    // (`line_start` clamps past the end)
    let mut regions = Vec::new();
    hunk.regions(&mut regions);
    let land_line = regions.first().map_or(first, |region| region.new);
    let land = editor.doc(idx).buf().line_start(land_line);
    if editor.current() == idx {
        editor.set_head(land);
        editor.clamp_cursor();
        editor.flash(strop_core::Range::charwise(editor.head(), editor.head()));
    } else if let Some(pane) = editor
        .world
        .windows
        .panes
        .iter_mut()
        .chain(editor.world.windows.tabs.panes_mut())
        .find(|p| p.doc == idx)
    {
        pane.sels.collapse_primary(land);
    }
    true
}

/// `Space g X`: discard a hunk — back to HEAD's content. From the hunk
/// card or surface it restores the origin buffer's hunk (0010 §2, #1057).
/// A remote origin refuses: the snapshot is readonly and the remote
/// repository has no writable index to restore from (RW4).
pub(super) fn discard_hunk(editor: &mut Editor) {
    if editor.remote_endpoint().is_some() {
        editor.close_hunk_card();
        editor.world.message = "remote Git mutations are not supported".into();
        return;
    }
    let remote_refusal = |editor: &Editor, idx| {
        matches!(
            editor.world.docs.get(idx).map(|d| &d.source),
            Some(crate::editor::document::DocumentSource::Remote(_))
        )
        .then(|| "remote snapshots are read-only — hunk discard refused".to_string())
    };
    match take_hunk_target(editor) {
        HunkTarget::Fresh { staged: true, .. } => {
            editor.world.message = "hunk is staged — unstage first".into();
        }
        HunkTarget::Fresh {
            buffer,
            hunk,
            untracked,
            from_card,
            ..
        } => {
            if let Some(message) = remote_refusal(editor, buffer) {
                editor.world.message = message;
            } else if restore_hunk_in(editor, buffer, &hunk, untracked) {
                if from_card || buffer == editor.current() {
                    say_hunk_discarded(editor);
                } else {
                    editor.world.message = "hunk discarded".into();
                }
            }
        }
        HunkTarget::Stale { message } => editor.world.message = message.into(),
        HunkTarget::NotASurface => {
            let Some(SelectedHunk { data, index, .. }) = HunkCommand::Discard.under_cursor(editor)
            else {
                return;
            };
            let hunk = data.unstaged[index].clone();
            let untracked = data.untracked;
            if let Some(message) = remote_refusal(editor, editor.current()) {
                editor.world.message = message;
                return;
            }
            let current = editor.current();
            if restore_hunk_in(editor, current, &hunk, untracked) {
                say_hunk_discarded(editor);
            }
        }
    }
}

/// `Space g s`: stage a hunk (index ← worktree edge). The index
/// write runs on a worker, serialized FIFO with every other
/// mutation — the input path only validates and queues. A remote
/// repository refuses by capability (RW4): there is no remote
/// index write, and nothing ever falls back to a local one.
pub(super) fn stage_hunk(editor: &mut Editor) {
    if editor.remote_endpoint().is_some() {
        editor.close_hunk_card();
        editor.world.message = "remote Git mutations are not supported".into();
        return;
    }
    match take_hunk_target(editor) {
        HunkTarget::Fresh { staged: true, .. } => {
            editor.world.message = "hunk is already staged".into();
        }
        HunkTarget::Fresh {
            buffer, hunk, rel, ..
        } => stage_hunk_in(editor, buffer, hunk, rel),
        HunkTarget::Stale { message } => editor.world.message = message.into(),
        HunkTarget::NotASurface => {
            let Some(SelectedHunk { data, index, .. }) = HunkCommand::Stage.under_cursor(editor)
            else {
                return;
            };
            let hunk = data.unstaged[index].clone();
            let rel = data.rel.clone();
            let current = editor.current();
            stage_hunk_in(editor, current, hunk, rel);
        }
    }
}

fn stage_hunk_in(
    editor: &mut Editor,
    idx: strop_core::id::DocumentId,
    hunk: Arc<Hunk>,
    rel: std::path::PathBuf,
) {
    // staging reads the *disk* file's hunk: a dirty buffer means the
    // two disagree, and auto-saving would silently write every
    // unrelated unsaved edit to the worktree (0014). Refuse loudly.
    if editor.doc(idx).buf().is_dirty() {
        editor.world.message = "unsaved changes — :w first, then stage".into();
        return;
    }
    let Some(context) = editor.git.context.clone() else {
        editor.world.message = "not a git repo".into();
        return;
    };
    if context.repo.is_remote() {
        editor.world.message =
            "remote repositories are read-only — staging is refused (RW4)".into();
        return;
    }
    let op = MutationOp::Stage { hunk };
    let key = MutationKey {
        document: idx,
        revision: editor.doc(idx).buf().revision(),
        kind: op.kind(),
        rel,
        repo: context.repo.clone(),
        git_view: editor.git.view,
    };
    editor.git.work.mutations.push_back(GitMutation { key, op });
    editor.pump_git_mutations();
}

/// `Space g u`: unstage the hunk under the cursor — the index→HEAD
/// edge. Queued like staging; the index write never blocks input.
/// A remote repository refuses by capability (RW4) — no remote
/// index exists to write, and the local one is never touched.
pub(super) fn unstage_hunk(editor: &mut Editor) {
    if editor.remote_endpoint().is_some() {
        editor.close_hunk_card();
        editor.world.message = "remote Git mutations are not supported".into();
        return;
    }
    match take_hunk_target(editor) {
        HunkTarget::Fresh { staged: false, .. } => {
            editor.world.message = "hunk is unstaged".into();
        }
        HunkTarget::Fresh {
            buffer, hunk, rel, ..
        } => unstage_hunk_in(editor, buffer, hunk, rel),
        HunkTarget::Stale { message } => editor.world.message = message.into(),
        HunkTarget::NotASurface => {
            if editor.buf().is_dirty() {
                editor.world.message = "unsaved changes — :w first".into();
                return;
            }
            let Some(SelectedHunk { data, index, .. }) = HunkCommand::Unstage.under_cursor(editor)
            else {
                return;
            };
            let hunk = data.staged[index].clone();
            let rel = data.rel.clone();
            let current = editor.current();
            unstage_hunk_in(editor, current, hunk, rel);
        }
    }
}

fn unstage_hunk_in(
    editor: &mut Editor,
    idx: strop_core::id::DocumentId,
    hunk: Arc<Hunk>,
    rel: std::path::PathBuf,
) {
    if editor.doc(idx).buf().is_dirty() {
        editor.world.message = "unsaved changes — :w first".into();
        return;
    }
    let Some(context) = editor.git.context.clone() else {
        editor.world.message = "not a git repo".into();
        return;
    };
    if context.repo.is_remote() {
        editor.world.message =
            "remote repositories are read-only — unstaging is refused (RW4)".into();
        return;
    }
    let op = MutationOp::Unstage { hunk };
    let key = MutationKey {
        document: idx,
        revision: editor.doc(idx).buf().revision(),
        kind: op.kind(),
        rel,
        repo: context.repo.clone(),
        git_view: editor.git.view,
    };
    editor.git.work.mutations.push_back(GitMutation { key, op });
    editor.pump_git_mutations();
}

/// `Space g p`: open an A5 under-line hunk preview card (#1057) for the
/// unstaged hunk on the cursor line, or the staged hunk when only staged
/// changes touch it. `Esc` closes; `Enter` promotes to the full read-only
/// `git hunk` buffer. Not offered in Insert mode.
pub(super) fn preview_hunk(editor: &mut Editor) {
    if editor.world.mode == crate::editor::Mode::Insert {
        return;
    }
    editor.close_hunk_card();
    let Some(SelectedHunk {
        data,
        index,
        staged,
    }) = HunkCommand::Preview.under_cursor(editor)
    else {
        return;
    };
    let set = if staged { &data.staged } else { &data.unstaged };
    let Some(hunk) = set.get(index).cloned() else {
        return;
    };
    let total = set.len();
    let (added, deleted) = git_memory::hunk_stats(std::slice::from_ref(hunk.as_ref()));
    let rel = data.rel.clone();
    let untracked = data.untracked;
    let maps = git_memory::LineMaps::of(data);
    let Some(repo) = editor.git_context().map(|context| context.repo.clone()) else {
        return;
    };
    let origin = git_memory::HunkOrigin {
        rel,
        buffer: editor.current(),
        revision: editor.cur().buf().revision(),
        untracked,
        staged,
        maps,
    };
    editor.git.work.hunk_card = Some(HunkCard {
        origin,
        repo,
        git_view: editor.git.view,
        hunk,
        staged,
        index: index.saturating_add(1),
        total,
        added,
        deleted,
    });
}

/// What `Space g X`/`g s`/`g u` should act on: an open hunk card first
/// (consuming it), else a full `git hunk` surface's origin, else the
/// cursor's own buffer.
fn take_hunk_target(editor: &mut Editor) -> HunkTarget {
    if let Some(card) = editor.git.work.hunk_card.take() {
        let same_doc = card.origin.buffer == editor.current()
            && editor
                .world
                .docs
                .get(card.origin.buffer)
                .is_some_and(|d| d.buf().revision() == card.origin.revision);
        if !same_doc {
            return HunkTarget::Stale {
                message: "buffer changed — reopen the hunk preview",
            };
        }
        let same_git = editor
            .git_context()
            .is_some_and(|context| context.repo == card.repo)
            && editor.git.view == card.git_view;
        if !same_git {
            return HunkTarget::Stale {
                message: "git state changed — reopen the hunk preview",
            };
        }
        return HunkTarget::Fresh {
            buffer: card.origin.buffer,
            hunk: card.hunk,
            rel: card.origin.rel,
            untracked: card.origin.untracked,
            staged: card.staged,
            from_card: true,
        };
    }
    let Some(crate::editor::Surface::Diff { hunks, origin, .. }) = editor.surface() else {
        return HunkTarget::NotASurface;
    };
    let Some(origin) = origin else {
        return HunkTarget::NotASurface; // commit delta: nothing to undo
    };
    let Some(hunk) = hunks.first() else {
        return HunkTarget::NotASurface;
    };
    if editor
        .world
        .docs
        .get(origin.buffer)
        .is_some_and(|d| d.buf().revision() == origin.revision)
    {
        HunkTarget::Fresh {
            buffer: origin.buffer,
            hunk: hunk.clone(),
            rel: origin.rel.clone(),
            untracked: origin.untracked,
            staged: origin.staged,
            from_card: false,
        }
    } else {
        HunkTarget::Stale {
            message: "buffer changed — reopen the hunk preview",
        }
    }
}
