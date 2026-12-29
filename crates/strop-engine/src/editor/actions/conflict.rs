//! A conflict choice holds the exact worker snapshot that named its sides.
//! A fresh diff at the same revision (e.g. after staging) is a new owner.

use std::sync::Arc;

use strop_core::{Buffer, Range, Replacement};
use strop_git::conflict::{at_line, Conflict};

use crate::editor::git_memory::Unmerged;
use crate::editor::Editor;

#[derive(Clone, Copy)]
enum Keep {
    Ours,
    Theirs,
    Both,
}

pub(crate) struct Choice {
    file: Arc<Unmerged>,
    index: usize,
    keep: Keep,
}

impl Choice {
    pub(super) fn here(editor: &Editor) -> Option<[Self; 3]> {
        let file = editor.unmerged()?;
        let (index, _) = at_line(&file.blocks, editor.buf().line_of(editor.head()))?;
        Some([Keep::Ours, Keep::Theirs, Keep::Both].map(|keep| Self {
            file: Arc::clone(file),
            index,
            keep,
        }))
    }

    pub(super) fn heading(&self) -> String {
        format!(
            "conflict {} of {}",
            self.index.saturating_add(1),
            self.file.blocks.len()
        )
    }

    pub(super) fn title(&self) -> String {
        let Some(block) = self.file.blocks.get(self.index) else {
            return String::new();
        };
        let side = |name: &str, label: &str, lines: usize| {
            let what = match lines {
                0 => "the empty side",
                1 => "the line",
                _ => "the lines",
            };
            format!("{name:<15}{what} from {label}")
        };
        match self.keep {
            Keep::Ours => side("Keep ours", &block.ours_label, block.ours.len()),
            Keep::Theirs => side("Keep theirs", &block.theirs_label, block.theirs.len()),
            Keep::Both => "Keep both      ours, then theirs".into(),
        }
    }

    pub(super) fn detail_range(&self, title: &str) -> Option<std::ops::Range<u32>> {
        let start = 15usize.min(title.len());
        let start = u32::try_from(start).ok()?;
        let end = u32::try_from(title.len()).ok()?;
        (start < end).then_some(start..end)
    }

    pub(super) fn invoke(self, editor: &mut Editor) {
        if !editor
            .unmerged()
            .is_some_and(|live| Arc::ptr_eq(live, &self.file))
        {
            editor.world.message = "Git changed since actions were listed; reopen actions".into();
            return;
        }
        let Some(block) = self.file.blocks.get(self.index) else {
            return;
        };
        let edits = self.keep.deletions(editor.buf(), block);
        if let Err(error) = editor.apply(editor.current(), editor.buf().revision(), edits, false) {
            editor.world.message = error.to_string();
            return;
        }
        let first = block.start.min(editor.buf().last_content_line());
        editor.set_head(editor.buf().line_start(first));
        editor.clamp_cursor();
        editor.world.message.clear();
    }
}

impl Keep {
    /// Delete around the surviving bytes in one batch. The journal then
    /// moves marks inside the kept lines with them, even for CRLF or an
    /// unterminated closing marker. Empty sides give adjacent deletions.
    fn deletions(self, buf: &Buffer, block: &Conflict) -> Vec<Replacement> {
        let delete = |start, end| Replacement::new(Range::charwise(start, end), String::new());
        let start = buf.line_start(block.start);
        let after = block.end.saturating_add(1);
        let end = if after < buf.len_lines() {
            buf.line_start(after)
        } else {
            buf.len_bytes()
        };
        let ours = buf.line_start(block.ours.start)..buf.line_start(block.ours.end);
        let theirs = buf.line_start(block.theirs.start)..buf.line_start(block.theirs.end);
        match self {
            Self::Ours => vec![delete(start, ours.start), delete(ours.end, end)],
            Self::Theirs => vec![delete(start, theirs.start), delete(theirs.end, end)],
            Self::Both => vec![
                delete(start, ours.start),
                delete(ours.end, theirs.start),
                delete(theirs.end, end),
            ],
        }
    }
}
