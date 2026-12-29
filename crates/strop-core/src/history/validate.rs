//! Validation at the untrusted persistence boundary, using shared rope snapshots.
use super::{Edit, EditKind, History};
use ropey::Rope;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HistoryError {
    #[error("invalid history revision graph")]
    Graph,
    #[error("history edit range is outside text or splits UTF-8")]
    Range,
    #[error("history edit does not match the recorded text")]
    TextMismatch,
}

impl History {
    pub fn validate(&self) -> Result<(), HistoryError> {
        if self.revisions.is_empty() || self.current >= self.revisions.len() {
            return Err(HistoryError::Graph);
        }
        for (index, revision) in self.revisions.iter().enumerate() {
            if (index == 0 && revision.parent != 0) || (index > 0 && revision.parent >= index) {
                return Err(HistoryError::Graph);
            }
            if let Some(child) = revision.last_child {
                if child <= index
                    || child >= self.revisions.len()
                    || self.revisions[child].parent != index
                {
                    return Err(HistoryError::Graph);
                }
            }
        }
        Ok(())
    }

    pub fn validate_for(&self, text: &Rope) -> Result<(), HistoryError> {
        self.validate()?;
        if self.pending.is_some() {
            return Err(HistoryError::Graph);
        }
        let mut root = text.clone();
        let mut current = self.current;
        // a valid graph reaches the root in fewer steps than it has revisions
        for _ in 0..self.revisions.len() {
            if current == 0 {
                break;
            }
            apply(&mut root, self.revisions[current].undo.iter().rev())?;
            current = self.revisions[current].parent;
        }
        let mut states = Vec::with_capacity(self.revisions.len());
        states.push(root);
        for revision in self.revisions.iter().skip(1) {
            let parent = &states[revision.parent];
            let mut child = parent.clone();
            apply(&mut child, revision.redo.iter())?;
            let mut restored = child.clone();
            apply(&mut restored, revision.undo.iter().rev())?;
            if &restored != parent {
                return Err(HistoryError::TextMismatch);
            }
            states.push(child);
        }
        if states[self.current] != *text {
            return Err(HistoryError::TextMismatch);
        }
        Ok(())
    }
}

fn boundary(text: &Rope, byte: usize) -> bool {
    byte <= text.len_bytes() && text.char_to_byte(text.byte_to_char(byte)) == byte
}

pub(super) fn apply<'a>(
    text: &mut Rope,
    edits: impl Iterator<Item = &'a Edit>,
) -> Result<(), HistoryError> {
    for edit in edits {
        if !boundary(text, edit.at) {
            return Err(HistoryError::Range);
        }
        match edit.kind {
            EditKind::Insert => {
                let at = text.byte_to_char(edit.at);
                crate::buffer::rope_edit::insert(text, at, &edit.text);
            }
            EditKind::Delete => {
                let end = edit
                    .at
                    .checked_add(edit.text.len())
                    .ok_or(HistoryError::Range)?;
                if !boundary(text, end) {
                    return Err(HistoryError::Range);
                }
                if text.byte_slice(edit.at..end) != edit.text {
                    return Err(HistoryError::TextMismatch);
                }
                let range = text.byte_to_char(edit.at)..text.byte_to_char(end);
                crate::buffer::rope_edit::remove(text, range);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Revision;
    use super::*;

    fn insert(at: usize, text: &str) -> Edit {
        Edit {
            at,
            text: text.into(),
            kind: EditKind::Insert,
        }
    }

    fn delete(at: usize, text: &str) -> Edit {
        Edit {
            at,
            text: text.into(),
            kind: EditKind::Delete,
        }
    }

    fn revision(parent: usize, last_child: Option<usize>, undo: Edit, redo: Edit) -> Revision {
        Revision {
            parent,
            last_child,
            undo: vec![undo],
            redo: vec![redo],
            at: None,
            selections: None,
        }
    }

    /// "" -> 1: "ab" -> 2: "abé" and 3: "a" (a branch of 1); at 2 by default.
    fn tree() -> History {
        let mut history = History::default();
        history.revisions[0].last_child = Some(1);
        history
            .revisions
            .push(revision(0, Some(3), delete(0, "ab"), insert(0, "ab")));
        history
            .revisions
            .push(revision(1, None, delete(2, "\u{e9}"), insert(2, "\u{e9}")));
        history
            .revisions
            .push(revision(1, None, insert(1, "b"), delete(1, "b")));
        history.current = 2;
        history
    }

    fn text(text: &str) -> Rope {
        Rope::from_str(text)
    }

    #[test]
    fn a_consistent_tree_validates_from_every_node() {
        let mut history = tree();
        assert_eq!(history.validate(), Ok(()));
        assert_eq!(history.validate_for(&text("ab\u{e9}")), Ok(()));
        history.current = 3;
        assert_eq!(history.validate_for(&text("a")), Ok(()));
        history.current = 1;
        assert_eq!(history.validate_for(&text("ab")), Ok(()));
        history.current = 0;
        assert_eq!(history.validate_for(&text("")), Ok(()));
        assert_eq!(History::default().validate_for(&text("")), Ok(()));
    }

    #[test]
    fn the_revision_graph_must_be_a_tree_rooted_at_zero() {
        let broken = |change: fn(&mut History)| {
            let mut history = tree();
            change(&mut history);
            assert_eq!(history.validate(), Err(HistoryError::Graph));
        };
        broken(|h| h.revisions.clear());
        broken(|h| h.current = 4);
        broken(|h| h.current = 9);
        broken(|h| h.revisions[0].parent = 1);
        broken(|h| h.revisions[1].parent = 1);
        broken(|h| h.revisions[2].parent = 2);
        broken(|h| h.revisions[2].parent = 3);
        // a recorded child must come after, exist, and point back
        broken(|h| h.revisions[1].last_child = Some(1));
        broken(|h| h.revisions[1].last_child = Some(0));
        broken(|h| h.revisions[1].last_child = Some(4));
        broken(|h| h.revisions[0].last_child = Some(2));
        // the last revision is still a valid current one
        let mut history = tree();
        history.current = 3;
        assert_eq!(history.validate(), Ok(()));
    }

    #[test]
    fn an_open_step_cannot_be_restored() {
        let mut history = tree();
        history.pending = Some((vec![], vec![]));
        assert_eq!(
            history.validate_for(&text("ab\u{e9}")),
            Err(HistoryError::Graph)
        );
    }

    #[test]
    fn edits_must_fit_the_text_they_claim() {
        let check = |change: fn(&mut History), want: HistoryError| {
            let mut history = tree();
            change(&mut history);
            assert_eq!(history.validate_for(&text("ab\u{e9}")), Err(want));
        };
        // past the end, and inside a character
        check(|h| h.revisions[2].redo[0].at = 99, HistoryError::Range);
        check(|h| h.revisions[2].redo[0].at = 3, HistoryError::Range);
        check(|h| h.revisions[2].undo[0].at = 3, HistoryError::Range);
        // a deletion running past the end, or removing other text
        check(
            |h| h.revisions[3].redo[0] = delete(2, "\u{e9}\u{e9}"),
            HistoryError::Range,
        );
        check(
            |h| h.revisions[3].redo[0] = delete(usize::MAX, "x"),
            HistoryError::Range,
        );
        check(
            |h| h.revisions[3].redo[0] = delete(1, "x"),
            HistoryError::TextMismatch,
        );
        // the text itself disagrees with the current node
        let history = tree();
        assert_eq!(
            history.validate_for(&text("ab\u{e8}")),
            Err(HistoryError::TextMismatch)
        );
    }

    #[test]
    fn undo_must_invert_redo() {
        for change in [
            (|h: &mut History| h.revisions[2].undo[0] = delete(0, "a")) as fn(&mut History),
            |h| h.revisions[1].undo.clear(),
        ] {
            let mut history = tree();
            change(&mut history);
            history.current = 0;
            assert_eq!(
                history.validate_for(&text("")),
                Err(HistoryError::TextMismatch)
            );
        }
    }

    #[test]
    fn a_byte_is_a_boundary_only_inside_the_text_and_between_characters() {
        let rope = text("a\u{e9}");
        assert!(boundary(&rope, 0));
        assert!(boundary(&rope, 1));
        assert!(!boundary(&rope, 2));
        assert!(boundary(&rope, 3));
        assert!(!boundary(&rope, 4));
        assert!(!boundary(&rope, 99));
    }
}
