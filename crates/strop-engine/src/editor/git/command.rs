//! A cursor command can wait for the shared gutter job, then (for a preview)
//! for a private dive. Neither wait takes ownership of the next key.
use strop_core::id::DocumentId;
use strop_core::worker::{Load, WorkerId};

use super::{Editor, HunkData};

pub(super) struct SelectedHunk<'a> {
    pub(super) data: &'a HunkData,
    pub(super) index: usize,
    pub(super) staged: bool,
}

pub(super) enum HunkCommand {
    Preview,
    Stage,
    Discard,
    Unstage,
}

pub(super) enum AfterDiff {
    UnderCursor(HunkCommand),
    Jump { forward: bool },
}

pub(in crate::editor) struct PendingHunk {
    command: AfterDiff,
    pub(super) request: WorkerId,
    pub(super) document: DocumentId,
    pub(super) focus: u64,
    pub(super) head: usize,
}

impl PendingHunk {
    /// Re-enter the normal command with a ready diff: the remote, dirty
    /// buffer and surface guards still apply at the time of execution.
    pub(in crate::editor) fn resume(self, editor: &mut Editor) {
        match self.command {
            AfterDiff::UnderCursor(HunkCommand::Preview) => editor.preview_hunk(),
            AfterDiff::UnderCursor(HunkCommand::Stage) => editor.stage_hunk(),
            AfterDiff::UnderCursor(HunkCommand::Discard) => editor.discard_hunk(),
            AfterDiff::UnderCursor(HunkCommand::Unstage) => editor.unstage_hunk(),
            AfterDiff::Jump { forward } => editor.jump_hunk(forward),
        }
    }
}

impl AfterDiff {
    pub(super) fn hold(self, editor: &mut Editor, request: WorkerId) {
        editor.git.work.pending_hunk = Some(PendingHunk {
            command: self,
            request,
            document: editor.current(),
            focus: editor.world.focus_epoch,
            head: editor.head(),
        });
    }
}

impl HunkCommand {
    pub(super) fn under_cursor(self, editor: &mut Editor) -> Option<SelectedHunk<'_>> {
        if editor.git.context.is_none() {
            editor.world.message = if matches!(editor.git.discovery, Load::Running(_)) {
                "still looking for the repository — try again"
            } else {
                "not a git repository"
            }
            .into();
            return None;
        }
        editor.git.hunk_load.retry_failed();
        editor.refresh_hunks();
        match &editor.git.hunk_load {
            Load::Running(ticket) => {
                let request = ticket.request;
                AfterDiff::UnderCursor(self).hold(editor, request);
                return None;
            }
            Load::Ready(_) => {}
            Load::Idle | Load::Failed { .. } | Load::Cancelled { .. } => {
                if editor.world.message.is_empty() {
                    editor.world.message = "no diff for this buffer".into();
                }
                return None;
            }
        }
        debug_assert!(
            editor.git.hunk_snapshot.is_some(),
            "a ready diff owns its snapshot"
        );
        let data = editor.git.hunk_snapshot.as_ref()?;
        let line = editor.buf().line_of(editor.head()).saturating_add(1);
        match self {
            Self::Unstage => match data.staged.at_line(line) {
                Some(index) => Some(SelectedHunk {
                    data,
                    index,
                    staged: true,
                }),
                None => {
                    editor.world.message = "no staged hunk here".into();
                    None
                }
            },
            Self::Stage | Self::Discard => match data.unstaged.at_line(line) {
                Some(index) => Some(SelectedHunk {
                    data,
                    index,
                    staged: false,
                }),
                None => {
                    editor.world.message = "no hunk here".into();
                    None
                }
            },
            Self::Preview => {
                if let Some(index) = data.unstaged.at_line(line) {
                    Some(SelectedHunk {
                        data,
                        index,
                        staged: false,
                    })
                } else if let Some(index) = data.staged.at_line(line) {
                    Some(SelectedHunk {
                        data,
                        index,
                        staged: true,
                    })
                } else {
                    editor.world.message = "no hunk here".into();
                    None
                }
            }
        }
    }
}
