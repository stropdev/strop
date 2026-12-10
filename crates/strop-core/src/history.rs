//! Undo history (Helix `helix-core/history.rs` lineage, ported):
//! revisions form a tree — every committed transaction is a node holding
//! both its undo and redo edit sets; `u` walks to the parent, `Ctrl-r`
//! descends to the last-visited child. Editing after an undo forks a new
//! branch; the tree keeps the old one (0001 pillar 4: Neovim users
//! expect branches).

mod validate;
use crate::selection::SelectionSet;
use strop_kernel::history as walk;
pub use validate::HistoryError;
/// One buffer mutation as seen by history. Both directions are stored so
/// redo replays exactly what undo undid — no re-derivation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Edit {
    pub at: usize,
    /// Text inserted (for Insert) or removed (for Delete) by this edit.
    pub text: String,
    pub kind: EditKind,
}

impl Edit {
    /// `(start, old_end, new_end)` as the edit was applied.
    fn extent(&self) -> (usize, usize, usize) {
        match self.kind {
            EditKind::Insert => (self.at, self.at, self.at.saturating_add(self.text.len())),
            EditKind::Delete => (self.at, self.at.saturating_add(self.text.len()), self.at),
        }
    }
}

/// A borrowed payload location in this buffer's immutable history tree (or its
/// current pending node). It carries no mutation authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EditRef {
    pub revision: usize,
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EditKind {
    Insert,
    Delete,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Revision {
    parent: usize,
    last_child: Option<usize>,
    /// Applied in reverse order on undo.
    undo: Vec<Edit>,
    /// Applied in order on redo.
    redo: Vec<Edit>,
    /// The selections the step began from and those it left, kept when
    /// either had several (many-selections RFC §2): `u` restores the first,
    /// `Ctrl-R` the second. Not persisted: a restored history has no
    /// selections to return to.
    #[serde(skip)]
    selections: Option<Box<(SelectionSet, SelectionSet)>>,
}

/// See [`History::witness`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HistoryWitness {
    pub revisions: usize,
    pub current: usize,
    pub pending: Option<(usize, usize)>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct History {
    /// Depth cap (0001 §3: full trees per project bloat fast).
    revisions: Vec<Revision>,
    current: usize,
    /// Open transaction: (undo ops, redo ops), recorded in apply order.
    pending: Option<(Vec<Edit>, Vec<Edit>)>,
    /// Steps that are open. A command that runs other commands (`:g`,
    /// `:normal` over a range, a command run at each cursor) opens the
    /// outer step; the inner ones join it, and the outermost close commits.
    #[serde(skip)]
    steps: usize,
}

impl Default for History {
    /// Revisions[0] is the root sentinel — `current == 0` means "nothing
    /// to undo" and undo never lands above it.
    fn default() -> Self {
        Self {
            revisions: vec![Revision {
                parent: 0,
                last_child: None,
                undo: vec![],
                redo: vec![],
                selections: None,
            }],
            current: 0,
            pending: None,
            steps: 0,
        }
    }
}

/// One row of the undo-tree browser (`Space u`).
#[derive(Debug, Clone)]
pub struct RevisionRow {
    pub index: usize,
    pub parent: usize,
    /// Depth in the tree (root = 0) — the browser indents by it.
    pub depth: usize,
    /// Short description of the change, e.g. `+ "foo"` / `- "bar"`.
    pub summary: String,
    pub is_current: bool,
    /// True when the revision's parent isn't depth-1 above it in display
    /// order — the browser draws a branch marker.
    pub branches: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum HistoryAction {
    Undo,
    Redo,
    Jump(usize),
}

impl History {
    /// Count a move without changing the tree, so revision capacity is checked
    /// before publishing history navigation or committing an open undo group.
    pub(crate) fn movement_cost(&self, action: HistoryAction) -> Option<usize> {
        let pending = self.pending.as_ref().map_or(0, |(undo, _)| undo.len());
        match action {
            HistoryAction::Undo if pending > 0 => Some(pending),
            HistoryAction::Undo => {
                (self.current != 0).then(|| self.revisions[self.current].undo.len())
            }
            HistoryAction::Redo if pending > 0 => None,
            HistoryAction::Redo => self.revisions[self.current]
                .last_child
                .map(|child| self.revisions[child].redo.len()),
            HistoryAction::Jump(target) => {
                if target >= self.revisions.len() {
                    return None;
                }
                let (ups, downs) = self.path(self.current, target);
                let undone: usize = ups.iter().map(|&at| self.revisions[at].undo.len()).sum();
                let redone: usize = downs.iter().map(|&at| self.revisions[at].redo.len()).sum();
                Some(pending + undone + redone)
            }
        }
    }

    pub(crate) fn navigate(&mut self, action: HistoryAction) -> Option<Vec<Edit>> {
        self.commit_pending();
        match action {
            HistoryAction::Undo => self.undo_ops(),
            HistoryAction::Redo => self.redo_ops(),
            HistoryAction::Jump(target) => self.ops_to(target),
        }
    }
}

impl History {
    /// The revision tree, newest-first, for the undo-tree browser.
    pub fn tree_rows(&self) -> Vec<RevisionRow> {
        let mut depths = vec![0usize; self.revisions.len()];
        for i in 1..self.revisions.len() {
            depths[i] = depths[self.revisions[i].parent] + 1;
        }
        let mut out: Vec<RevisionRow> = (1..self.revisions.len())
            .rev()
            .map(|i| {
                let rev = &self.revisions[i];
                let first = rev.redo.first();
                let summary = match first {
                    Some(e) => {
                        let sign = match e.kind {
                            EditKind::Insert => "+",
                            EditKind::Delete => "-",
                        };
                        let text: String = e
                            .text
                            .chars()
                            .take(24)
                            .map(|c| if c == '\n' { '↵' } else { c })
                            .collect();
                        let more = if e.text.chars().count() > 24 {
                            "…"
                        } else {
                            ""
                        };
                        format!("{sign} \"{text}{more}\"")
                    }
                    None => "(empty)".into(),
                };
                RevisionRow {
                    index: i,
                    parent: rev.parent,
                    depth: depths[i],
                    summary,
                    is_current: i == self.current,
                    // a sibling (the root sentinel is not one) with the same parent exists →
                    // this revision forked off a branch
                    branches: self.revisions[1..i].iter().any(|r| r.parent == rev.parent),
                }
            })
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.index));
        out
    }

    /// Edits that move the buffer from `current` to `target`: undo up to
    /// the fork, redo down the target's branch. None when target is
    /// unknown. `current` is updated; the caller applies the ops.
    pub fn ops_to(&mut self, target: usize) -> Option<Vec<Edit>> {
        if target >= self.revisions.len() {
            return None;
        }
        // the tree's walk is the kernel's (proofs/Kernel/History.lean): which
        // revisions to undo, which to redo, and which last-visited pointers
        // the move leaves
        let (ups, downs) = self.path(self.current, target);
        let mut ops = Vec::new();
        for &at in &ups {
            ops.extend(self.revisions[at].undo.iter().rev().cloned());
        }
        for &at in downs.iter().rev() {
            ops.extend(self.revisions[at].redo.iter().cloned());
        }
        let parents: Vec<usize> = self.revisions.iter().map(|r| r.parent).collect();
        let mut pairs = vec![(0, 0); ups.len() + downs.len()];
        let n = walk::links(&parents, self.current, &ups, &downs, &mut pairs);
        for &(node, child) in &pairs[..n] {
            self.revisions[node].last_child = Some(child);
        }
        self.current = target;
        Some(ops)
    }

    /// The revisions a move from `from` to `to` undoes (from first) and
    /// redoes (to first): [`walk::plan`] over the parent links.
    fn path(&self, from: usize, to: usize) -> (Vec<usize>, Vec<usize>) {
        let parents: Vec<usize> = self.revisions.iter().map(|r| r.parent).collect();
        let mut ups = vec![0; walk::depth(&parents, from)];
        let mut downs = vec![0; walk::depth(&parents, to)];
        let (u, d) = walk::plan(&parents, from, to, &mut ups, &mut downs);
        ups.truncate(u);
        downs.truncate(d);
        (ups, downs)
    }
}

/// An open undo group on one document. Not `Clone`, not `Copy`:
/// [`History::close`] consumes it, so a group is closed exactly once.
#[must_use = "an open step is closed with `History::close`"]
#[derive(Debug)]
pub struct Step(());

/// What closing a step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The outermost step closed and the group held edits: a new node.
    Committed(RevisionId),
    /// The outermost step closed and nothing was recorded: no node.
    Empty,
    /// An inner step closed: the group stays open.
    Joined,
}

/// A node of the tree; 0 is the root, the text as loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevisionId(usize);

impl RevisionId {
    pub fn index(self) -> usize {
        self.0
    }
}

impl History {
    /// Open a group, or join the one that is open.
    pub fn open_step(&mut self) -> Step {
        self.ensure_open();
        self.steps += 1;
        Step(())
    }

    /// Close `step`. Only the outermost close commits.
    pub fn close_step(&mut self, step: Step) -> Closed {
        let Step(()) = step;
        self.steps = self.steps.saturating_sub(1);
        if self.steps > 0 {
            return Closed::Joined;
        }
        match self.commit_pending() {
            Some(index) => Closed::Committed(RevisionId(index)),
            None => Closed::Empty,
        }
    }

    /// The group an edit is recorded into exists. An edit made outside any
    /// step opens one by itself; it ends with the next step or move.
    pub(crate) fn ensure_open(&mut self) {
        if self.pending.is_none() {
            self.pending = Some((Vec::new(), Vec::new()));
        }
    }

    /// Commit the open group unless a step holds it open.
    pub(crate) fn commit_unless_stepping(&mut self) {
        if self.steps == 0 {
            self.commit_pending();
        }
    }

    fn commit_pending(&mut self) -> Option<usize> {
        let (undo, redo) = self.pending.take()?;
        if undo.is_empty() {
            return None;
        }
        let rev = Revision {
            parent: self.current,
            last_child: None,
            undo,
            redo,
            selections: None,
        };
        self.revisions.push(rev);
        let idx = self.revisions.len() - 1;
        self.revisions[self.current].last_child = Some(idx);
        self.current = idx;
        Some(idx)
    }

    /// Record one buffer mutation's inverse+forward pair.
    pub(crate) fn record(&mut self, undo: Edit, redo: Edit) -> EditRef {
        let revision = self.revisions.len();
        let (undo_edits, redo_edits) = self.pending.get_or_insert_with(Default::default);
        let index = redo_edits.len();
        undo_edits.push(undo);
        redo_edits.push(redo);
        EditRef { revision, index }
    }

    pub(crate) fn inserted_text(&self, reference: EditRef) -> Option<&str> {
        let edits = if reference.revision == self.revisions.len() {
            &self.pending.as_ref()?.1
        } else {
            &self.revisions.get(reference.revision)?.redo
        };
        let edit = edits.get(reference.index)?;
        (edit.kind == EditKind::Insert).then_some(edit.text.as_str())
    }

    pub fn can_undo(&self) -> bool {
        self.current > 0
    }

    #[cfg(test)]
    pub(crate) fn can_redo(&self) -> bool {
        self.revisions
            .get(self.current)
            .and_then(|r| r.last_child)
            .is_some()
    }

    /// The edits to apply to the buffer (in order) for one undo step.
    pub fn undo_ops(&mut self) -> Option<Vec<Edit>> {
        if self.current == 0 {
            return None;
        }
        self.ops_to(self.revisions[self.current].parent)
    }

    pub fn redo_ops(&mut self) -> Option<Vec<Edit>> {
        let child = self.revisions.get(self.current)?.last_child?;
        self.ops_to(child)
    }

    /// The change list (vim g;/g,): positions of the ancestor chain's
    /// committed revisions, NEWEST first. Each revision contributes its
    /// earliest edit position — where that change began — followed
    /// through the edits of the newer revisions, so it names the same text
    /// now.
    pub fn change_positions(&self) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut i = self.current;
        while i != 0 {
            let rev = &self.revisions[i];
            chain.push(rev);
            i = rev.parent;
        }
        let mut out = Vec::with_capacity(chain.len());
        for (index, rev) in chain.iter().enumerate() {
            // redo ops are in apply order; the first one's position is
            // where the change starts
            let Some(first) = rev.redo.first() else {
                continue;
            };
            let journal: Vec<(usize, usize, usize)> = chain
                .iter()
                .take(index)
                .rev()
                .flat_map(|newer| newer.redo.iter().map(Edit::extent))
                .collect();
            out.push(strop_kernel::editmap::map_through_edits(first.at, &journal));
        }
        out
    }

    /// Keep the selections revision `revision` began from and left
    /// (many-selections RFC §2).
    pub fn keep_selections(&mut self, revision: usize, before: SelectionSet, after: SelectionSet) {
        if let Some(step) = self.revisions.get_mut(revision).filter(|_| revision != 0) {
            step.selections = Some(Box::new((before, after)));
        }
    }

    /// The selections revision `revision` began from and left, when kept.
    pub fn selections(&self, revision: usize) -> Option<&(SelectionSet, SelectionSet)> {
        self.revisions.get(revision)?.selections.as_deref()
    }

    /// A step holds the open group: nothing commits it until the outermost
    /// step closes.
    pub fn stepping(&self) -> bool {
        self.steps > 0
    }

    /// A step is open: begun or recorded into, and not yet committed.
    pub fn open(&self) -> bool {
        self.pending.is_some()
    }

    /// The revision the last undo stepped off: the current one's last
    /// visited child.
    pub fn undone(&self) -> Option<usize> {
        self.revisions.get(self.current)?.last_child
    }

    /// A constant-size witness of the tree: how many revisions it holds,
    /// where it stands and how much is pending. Per-action observations
    /// carry this, never the tree itself.
    pub fn witness(&self) -> HistoryWitness {
        HistoryWitness {
            revisions: self.revisions.len(),
            current: self.current,
            pending: self
                .pending
                .as_ref()
                .map(|(undo, redo)| (undo.len(), redo.len())),
        }
    }

    pub fn depth(&self) -> usize {
        self.revisions.len()
    }

    /// Stable node identity only when no uncommitted edits are pending.
    /// Unlike depth or the monotonic buffer revision, this identifies a
    /// restored branch position after undo without accepting another branch.
    pub fn committed_position(&self) -> Option<usize> {
        if self
            .pending
            .as_ref()
            .is_some_and(|(undo, _)| !undo.is_empty())
        {
            None
        } else {
            Some(self.current)
        }
    }

    /// Persist only the newest linear undo path, bounded before cloning text.
    /// Branches remain in memory. If the newest transaction exceeds the byte
    /// limit, no history is retained: skipping it would make older edits invalid.
    pub fn snapshot(&self, revisions: usize, text_bytes: usize) -> Self {
        let mut chain = Vec::new();
        let mut bytes = 0usize;
        let mut retain = |undo: &Vec<Edit>, redo: &Vec<Edit>| {
            let size = undo
                .iter()
                .chain(redo)
                .try_fold(0usize, |n, e| n.checked_add(e.text.len()));
            let Some(next) = size.and_then(|size| bytes.checked_add(size)) else {
                return false;
            };
            if chain.len() >= revisions || next > text_bytes {
                return false;
            }
            bytes = next;
            chain.push((undo.clone(), redo.clone()));
            true
        };
        if let Some((undo, redo)) = &self.pending {
            if !undo.is_empty() && !retain(undo, redo) {
                return Self::default();
            }
        }
        let mut at = self.current;
        while at != 0 {
            let revision = &self.revisions[at];
            if !retain(&revision.undo, &revision.redo) {
                break;
            }
            at = revision.parent;
        }
        let mut snapshot = Self::default();
        for (undo, redo) in chain.into_iter().rev() {
            let parent = snapshot.current;
            let index = snapshot.revisions.len();
            snapshot.revisions[parent].last_child = Some(index);
            snapshot.revisions.push(Revision {
                parent,
                last_child: None,
                undo,
                redo,
                selections: None,
            });
            snapshot.current = index;
        }
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(at: usize, text: &str, kind: EditKind) -> Edit {
        Edit {
            at,
            text: text.into(),
            kind,
        }
    }

    #[test]
    fn linear_undo_redo() {
        let mut h = History::default();
        let step = h.open_step();
        h.record(
            edit(0, "", EditKind::Delete),
            edit(0, "x", EditKind::Insert),
        );
        let _ = h.close_step(step);
        assert!(h.can_undo());
        let ops = h.undo_ops().unwrap();
        assert_eq!(ops, vec![edit(0, "", EditKind::Delete)]);
        assert!(h.can_redo());
        let ops = h.redo_ops().unwrap();
        assert_eq!(ops, vec![edit(0, "x", EditKind::Insert)]);
        // at the tip after redo: undo is available, redo is not
        assert!(h.can_undo());
        assert!(!h.can_redo());
    }

    #[test]
    fn edit_after_undo_forks_a_branch() {
        let mut h = History::default();
        let step = h.open_step();
        h.record(
            edit(0, "", EditKind::Delete),
            edit(0, "a", EditKind::Insert),
        );
        let _ = h.close_step(step);
        h.undo_ops();
        let step = h.open_step();
        h.record(
            edit(0, "", EditKind::Delete),
            edit(0, "b", EditKind::Insert),
        );
        let _ = h.close_step(step);
        // the branch through "a" is still reachable: redo from root picks
        // the last-visited child
        assert!(h.depth() >= 2);
    }

    fn insert_step(h: &mut History, text: &str) {
        let step = h.open_step();
        h.record(
            edit(0, text, EditKind::Delete),
            edit(0, text, EditKind::Insert),
        );
        let _ = h.close_step(step);
    }

    fn summary_of(text: &str) -> String {
        let mut h = History::default();
        insert_step(&mut h, text);
        h.tree_rows().remove(0).summary
    }

    #[test]
    fn the_browser_truncates_a_summary_after_24_characters_and_marks_it() {
        let exactly = "é".repeat(24);
        assert_eq!(summary_of(&exactly), format!("+ \"{exactly}\""));
        let over = "é".repeat(25);
        assert_eq!(summary_of(&over), format!("+ \"{}…\"", "é".repeat(24)));
        assert_eq!(summary_of("a\nb"), "+ \"a↵b\"");
        let mut h = History::default();
        let step = h.open_step();
        h.record(
            edit(0, "gone", EditKind::Insert),
            edit(0, "gone", EditKind::Delete),
        );
        let _ = h.close_step(step);
        assert_eq!(h.tree_rows()[0].summary, "- \"gone\"");
    }

    /// Revisions: 1 "a" (root child), 2 "b" (child of 1), 3 "c" (child of 1, a branch).
    fn forked() -> History {
        let mut h = History::default();
        insert_step(&mut h, "a");
        insert_step(&mut h, "b");
        h.undo_ops();
        insert_step(&mut h, "c");
        h
    }

    #[test]
    fn the_tree_rows_describe_depth_branches_and_the_current_revision() {
        let h = forked();
        let rows = h.tree_rows();
        let facts: Vec<_> = rows
            .iter()
            .map(|r| (r.index, r.parent, r.depth, r.is_current, r.branches))
            .collect();
        assert_eq!(
            facts,
            vec![
                (3, 1, 2, true, true),
                (2, 1, 2, false, false),
                (1, 0, 1, false, false),
            ]
        );
    }

    #[test]
    fn jumping_across_a_fork_undoes_to_the_fork_then_redoes_down_the_target() {
        let mut h = forked();
        let ops = h.ops_to(2).unwrap();
        assert_eq!(
            ops,
            vec![
                edit(0, "c", EditKind::Delete),
                edit(0, "b", EditKind::Insert)
            ]
        );
        assert!(h.tree_rows()[1].is_current);
        // the walk leaves redo pointing down the branch just visited
        h.undo_ops();
        assert_eq!(h.undone(), Some(2));
        // forward, backward over several revisions, and to the root
        let mut h = forked();
        h.undo_ops();
        assert_eq!(h.ops_to(2).unwrap(), vec![edit(0, "b", EditKind::Insert)]);
        assert_eq!(
            h.ops_to(0).unwrap(),
            vec![
                edit(0, "b", EditKind::Delete),
                edit(0, "a", EditKind::Delete)
            ]
        );
        assert!(!h.can_undo());
    }

    #[test]
    fn jumping_to_the_current_or_an_unknown_revision_changes_nothing() {
        let mut h = forked();
        assert_eq!(h.ops_to(3).unwrap(), vec![]);
        assert!(h.tree_rows()[0].is_current);
        assert!(h.ops_to(4).is_none());
        assert!(h.tree_rows()[0].is_current);
    }

    #[test]
    fn navigating_commits_the_open_step_first() {
        let mut h = History::default();
        let _step = h.open_step();
        h.record(
            edit(0, "x", EditKind::Delete),
            edit(0, "x", EditKind::Insert),
        );
        let ops = h.navigate(HistoryAction::Undo).unwrap();
        assert_eq!(ops, vec![edit(0, "x", EditKind::Delete)]);
        assert!(!h.open() && !h.can_undo());
        assert_eq!(h.navigate(HistoryAction::Redo).unwrap().len(), 1);
        assert!(h.navigate(HistoryAction::Jump(9)).is_none());
    }

    /// HIST-2 and HIST-4 by model: random edits, undos, redos and jumps over a
    /// plain string, each revision's text remembered when it is committed. Every
    /// move must leave exactly the text of the revision it lands on.
    #[test]
    fn every_move_lands_on_the_text_of_its_revision() {
        fn apply(text: &mut String, ops: &[Edit]) {
            for op in ops {
                match op.kind {
                    EditKind::Insert => text.insert_str(op.at, &op.text),
                    EditKind::Delete => {
                        text.replace_range(op.at..op.at + op.text.len(), "");
                    }
                }
            }
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |bound: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound as u64) as usize
        };
        for _ in 0..200 {
            let mut h = History::default();
            let mut text = String::new();
            let mut texts = vec![String::new()];
            for _ in 0..40 {
                match next(4) {
                    0 | 1 => {
                        let at = next(text.len() + 1);
                        let piece = ["a", "bc", "d"][next(3)];
                        h.ensure_open();
                        h.record(
                            edit(at, piece, EditKind::Delete),
                            edit(at, piece, EditKind::Insert),
                        );
                        text.insert_str(at, piece);
                        h.commit_unless_stepping();
                        texts.push(text.clone());
                        assert_eq!(h.committed_position(), Some(texts.len() - 1));
                    }
                    2 => {
                        let before = h.committed_position();
                        let undone = h.undo_ops();
                        if let Some(ops) = undone {
                            apply(&mut text, &ops);
                            // redo goes back to where undo started
                            let back = h.redo_ops().unwrap();
                            apply(&mut text, &back);
                            assert_eq!(h.committed_position(), before);
                            let ops = h.undo_ops().unwrap();
                            apply(&mut text, &ops);
                        }
                    }
                    _ => {
                        let target = next(texts.len());
                        let ops = h.ops_to(target).unwrap();
                        apply(&mut text, &ops);
                        assert_eq!(h.committed_position(), Some(target));
                    }
                }
                assert_eq!(text, texts[h.committed_position().unwrap()]);
            }
            h.validate().unwrap();
        }
    }
}

#[cfg(test)]
mod steps_tests;
