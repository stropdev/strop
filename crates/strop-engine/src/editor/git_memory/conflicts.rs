//! Shared, revision-bound conflict metadata for the pane, walk and actions.
//! Only the local gutter worker builds it, from the same text as the diff.

use strop_git::conflict::{at_line, scan, side_label, Conflict};
use strop_git::GitContext;

use super::HunkSet;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Unmerged {
    pub blocks: Vec<Conflict>,
    /// Zero-based first signed rows and openers, in buffer order.
    stops: Vec<usize>,
}

impl Unmerged {
    pub(crate) fn new(text: &str, context: &GitContext, hunks: &HunkSet) -> Self {
        let mut blocks = scan(text);
        // During a rebase HEAD is detached and may already include several
        // replayed commits: never name the original topic as our side.
        let detached = context.head_sha.as_deref().and_then(|sha| sha.get(..7));
        let head = context
            .head_branch
            .as_deref()
            .filter(|name| *name != "HEAD")
            .or(detached);
        for block in &mut blocks {
            if block.ours_label == "HEAD" {
                block.ours_label = head.unwrap_or("HEAD").to_owned();
            }
            for label in [&mut block.ours_label, &mut block.theirs_label] {
                let safe = side_label(label);
                if safe != label.as_str() {
                    *label = safe.to_owned();
                }
            }
        }
        let mut stops: Vec<_> = blocks.iter().map(|block| block.start).collect();
        stops.extend(
            hunks
                .first_signs()
                .filter(|line| at_line(&blocks, *line).is_none()),
        );
        stops.sort_unstable();
        Self { blocks, stops }
    }

    pub(crate) fn next(&self, current: usize, forward: bool) -> Option<usize> {
        let index = if forward {
            self.stops.partition_point(|line| *line <= current)
        } else {
            self.stops
                .partition_point(|line| *line < current)
                .checked_sub(1)?
        };
        self.stops.get(index).copied()
    }
}
