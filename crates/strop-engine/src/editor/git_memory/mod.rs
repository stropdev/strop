//! Git memory surfaces (M3, reworked 0010): commit browser, changed-files
//! dive, diff view, blame card, permalinks. Every surface is a real
//! readonly buffer (0001 §3: motions, /, yank work); jobs post onto the
//! event loop (0001 §5.6: no blocking the input path on shell git).
//! R9/R6: every job owns a ticket; results land through
//! `git_memory::jobs` handlers which validate ownership first.

pub(crate) mod bases;
pub(crate) mod gutter;
mod history;
mod jobs;
/// The log's buffer text moved to `crate::view::git::log` (#502); kept at this path.
pub mod log_text {
    pub use crate::view::git::log::{row_text, text, LogColumns};
}
#[cfg(test)]
pub(crate) use crate::reducers::git::{types, LogRequest, MutationKind};
pub use crate::reducers::git::{BlameGutter, GitJob, LogDone, LogKey};
pub(crate) use crate::reducers::git::{
    BlameKey, BranchKey, CardKey, CommitDraft, ContextKey, DiveData, DiveKey, DiveTarget, DraftKey,
    GitMutation, HunkData, HunkKey, MutationKey, MutationOp, Porcelain, PorcelainDone,
    PorcelainKey, StatusCounts, StatusData, StatusKey,
};
pub use crate::view::git::diff::{diff_surface_text, hunk_stats, PreparedDiff};
pub use crate::view::git::files::{file_row_text, FilesRow, PreparedFiles};
pub use crate::world::git::hunk_set;
pub use crate::world::git::{CommitFile, HunkOrigin, LineMaps};
pub(crate) use crate::world::git::{HeadLines, HeldLines, HunkSet, Unmerged};
pub(crate) use bases::GutterBases;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use history::publish_rows as publish_log_rows;
pub(crate) use jobs::{git_failure, repo_host, repo_or_unavailable};

use std::path::{Path, PathBuf};

use strop_git::RepoTarget;

use super::Editor;
use crate::world::document::Surface;

/// The history of 1-based HEAD `lines` of the current file.
pub(crate) fn open_history_at(editor: &mut Editor, lines: (usize, usize)) {
    history::open(editor, true, None, Some(lines));
}
use strop_core::frontend_input::Key;

impl Editor {
    pub fn surface(&self) -> Option<&Surface> {
        self.cur().surface_payload()
    }
    // ---- surface lifecycle --------------------------------------------
    pub(crate) fn push_surface(
        &mut self,
        name: Option<&str>,
        text: ropey::Rope,
        mut surface: Surface,
    ) {
        let Some(context) = self.git_context().cloned() else {
            self.world.message = "not a git repository".into();
            return;
        };
        // rebind-after-insert happens in Document::surface insertion
        // below — dropping before the new id exists strands panes

        // surfaces stack: only the first one opened from a plain buffer
        // carries a return point (closing the deepest unwinds the chain)
        if self.surface().is_none() {
            surface.set_return_point(self.jump_record());
        }
        let mut buf = strop_core::Buffer::from_snapshot(text);
        buf.name = name.map(|n| n.to_string());
        // surfaces render via delta/plain rules: no tree-sitter;
        // readonly derives from the source (0021 §4)
        let Ok(id) = self.insert_document(super::Document::surface(buf, surface, context)) else {
            self.world.message = "document identity space exhausted".into();
            return;
        };
        self.drop_stale_scratch(id);
        self.push_jump(); // opening a surface is a jumplist entry
        self.world.generation += 1; // document set changed: old jobs are stale (0011 §2)
        self.switch_to(id);
        self.set_head(0);
        self.view_mut().view_top = 0;
    }

    /// A diff surface from structured hunks (0010 §2). `label` heads the
    /// heading row; `origin` is set only for working-tree hunk previews.
    pub fn open_delta(
        &mut self,
        name: &str,
        hunks: PreparedDiff,
        origin: Option<HunkOrigin>,
        commit: Option<CommitFile>,
    ) {
        let text = hunks.text();
        self.push_surface(
            Some(name),
            text,
            Surface::Diff {
                hunks,
                origin,
                commit,
                return_to: None,
            },
        );
    }

    /// The current log surface is still reading: more pages may come.
    pub fn log_loading(&self) -> bool {
        self.git.log_requests.contains_key(&self.current())
    }

    /// `Space g l`: commit browser. `Space g h`: log scoped to the file.
    pub(crate) fn open_log(&mut self, file_scoped: bool) {
        history::open(self, file_scoped, None, None);
    }

    /// Open the commit browser *at* a commit — the blame dive lands on
    /// the row it was asked about (0011 §3), not the newest entry.
    pub(crate) fn open_log_at(&mut self, sha: &str) {
        history::open(self, false, Some(sha.to_string()), None);
    }

    /// `Space g h` in visual mode: the history of the selected lines
    /// (git log -L) — selection archaeology (0014 wave 4).
    /// `git log -L` reads its range against HEAD, so the 1-based buffer
    /// lines map to HEAD lines first (#291) — refused when the range holds
    /// an uncommitted change, held while the hunk snapshot is in flight.
    pub(crate) fn open_line_history(&mut self, start: usize, end: usize) {
        self.git.hunk_load.retry_failed();
        self.refresh_hunks();
        let rows = (start.saturating_sub(1), end.saturating_sub(1));
        match self.head_lines(rows) {
            HeadLines::Ready(lines) => open_history_at(self, lines),
            HeadLines::Refused(reason) => self.world.message = reason,
            HeadLines::Pending => self.hold_lines(rows),
        }
    }

    // ---- surface interaction -------------------------------------------

    /// Keys for readonly surface buffers (0001 §3): q closes, Enter
    /// dives, and everything else flows through the shared Walker
    /// command path — motions and yank resolve, mutations refuse
    /// (0010 §6). The Walker owns the pending state, so `: / ?` and
    /// multi-key sequences behave exactly as in normal mode.
    pub(crate) fn feed_readonly(&mut self, key: Key) {
        if key == Key::Esc {
            self.cancel_remote_write(self.current());
            if self.collect.review.preparing.is_some() {
                self.review_cancel_pub();
            }
            self.cancel_directory_filter(self.current());
            self.git.work.clear_pending_keys();
            self.editing.walker.clear();
            return;
        }
        if self.editing.walker.at_prefix(&["space", "w"]) && key == Key::Char('q') {
            self.editing.walker.clear();
            self.close_surface();
            return;
        }
        if key == Key::Char('c')
            && (self.editing.walker.at_prefix(&["]"]) || self.editing.walker.at_prefix(&["["]))
            && self.step_diff_hunks(
                self.editing.walker.at_prefix(&["]"]),
                self.editing.walker.state.count().unwrap_or(1),
            )
        {
            self.editing.walker.clear();
            return;
        }
        if self.editing.walker.at_prefix(&["g"])
            && key == Key::Char('f')
            && self.current_shell_output().is_some()
        {
            self.editing.walker.clear();
            self.jump_shell_target();
            return;
        }
        if self.help_key(key) {
            return;
        }
        if !self.editing.walker.is_ground() {
            return self.feed_command(key);
        }
        if self.status_key(key) || self.directory_key(key) || self.review_key(key) {
            return;
        }
        match key {
            Key::Char('q') => self.close_surface(),
            Key::Char('R') if self.current_shell_output().is_some() => self.rerun_shell_output(),
            Key::CtrlL => self.world.needs_repaint = true,
            Key::CtrlO => self.jump_back(),
            Key::Tab | Key::Backtab => self.jump_forward(),
            Key::Enter if self.surface().is_some() => self.dive(),
            _ => self.feed_command(key),
        }
    }

    /// Yank the plan's target ranges (shared with normal mode's
    /// dispatch: one implementation, one behavior).
    pub(crate) fn yank_only(&mut self, command: &strop_grammar::Command) {
        let bound = match super::normal::bind::bind_command(self, command) {
            Ok(bound) => bound,
            Err(message) => {
                self.world.message = message;
                return;
            }
        };
        let command = &bound;
        if self.defer_resolution(
            command,
            self.all_cursors(),
            super::resolution::ResolutionPurpose::Execute,
        ) {
            return;
        }
        let plan = match self.resolved_plan(command, &self.all_cursors()) {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                self.world.message = "no target".into();
                return;
            }
            Err(error) => {
                self.world.message = error.to_string();
                return;
            }
        };
        let Some(first) = plan.targets.first() else {
            return;
        };
        let range = first.range;
        let text = plan
            .targets
            .iter()
            .map(|target| self.buf().slice_string(target.range))
            .collect::<Vec<_>>()
            .join("\n");
        self.yank_register(
            command.register,
            if range.is_linewise() {
                super::Register::linewise(text)
            } else {
                super::Register::characterwise(text)
            },
        );
        self.note_search(command);
        self.flash(range);
    }

    /// `q`: pop one surface (0011 §1). In a split the *pane* closes —
    /// the buffer stays, vim `:q` semantics — and only the last pane's
    /// close closes the buffer, running the guaranteed return-point
    /// restore.
    fn close_surface(&mut self) {
        self.close_pane_or_buffer(true);
    }

    /// The current buffer's repo-relative path for `repo` — a local
    /// buffer's path or a remote buffer's remote-file path, stripped
    /// by the repository that owns it. A buffer never borrows another
    /// machine's spelling: a remote file only resolves under its own
    /// endpoint's repository, a local file only under a local one.
    pub(crate) fn current_buffer_rel(&self, repo: &RepoTarget) -> Option<PathBuf> {
        match &self.cur().source {
            super::document::DocumentSource::Remote(file) => match repo {
                RepoTarget::Remote { endpoint, .. } if endpoint == file.file.endpoint() => {
                    repo.rel_of(file.file.path())
                }
                _ => None,
            },
            super::document::DocumentSource::File => {
                let path = self.cur().buf().path.as_deref()?;
                let abs = if Path::new(path).is_absolute() {
                    PathBuf::from(path)
                } else {
                    repo.workdir().join(path)
                };
                repo.rel_of(&abs)
            }
            _ => None,
        }
    }
}

/// The git jobs' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct GitTx(crate::effect::EngineSender<crate::editor::events::EngineEvent>);

impl GitTx {
    pub(crate) fn new(
        events: crate::effect::EngineSender<crate::editor::events::EngineEvent>,
    ) -> Self {
        Self(events)
    }

    pub(crate) fn deliver(&self, job: GitJob) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            crate::editor::events::EngineEvent::Git(Box::new(job)),
        )
    }
}

#[cfg(test)]
mod tests;
