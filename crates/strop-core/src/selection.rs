//! One selection model for everything (0014 wave 2): normal mode is a
//! collapsed selection, visual mode is a stretched one, multicursor is
//! several. Cursor / anchor / extra-cursors used to be three fields that
//! could disagree; the set owns them with the invariants in one place.

/// One selection: the anchor sits, the head moves. Collapsed (equal) is
/// a cursor. Byte offsets, always char boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn cursor(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    pub fn collapsed(self) -> bool {
        self.anchor == self.head
    }

    /// The head moved to `head`: a caret stays a caret (its anchor moves
    /// with it), a stretched selection keeps its anchor.
    pub fn with_head(self, head: usize) -> Self {
        if self.collapsed() {
            Self::cursor(head)
        } else {
            Self {
                anchor: self.anchor,
                head,
            }
        }
    }

    /// (start, end) ordered.
    pub fn range(self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

/// The editor's selections: a primary plus zero or more extras.
/// Invariant (enforced by `merge`): the selections are apart and the extras
/// sorted by start; selections that met became one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelectionSet {
    primary: Selection,
    extras: Vec<Selection>,
}

impl Default for SelectionSet {
    fn default() -> Self {
        Self {
            primary: Selection::cursor(0),
            extras: Vec::new(),
        }
    }
}

impl SelectionSet {
    pub fn primary(&self) -> Selection {
        self.primary
    }

    /// Every head, primary first (0013 §3 cascade order).
    pub fn heads(&self) -> Vec<usize> {
        std::iter::once(self.primary.head)
            .chain(self.extras.iter().map(|s| s.head))
            .collect()
    }

    pub fn extra_heads(&self) -> &[Selection] {
        &self.extras
    }

    pub fn count(&self) -> usize {
        1 + self.extras.len()
    }

    /// Move the primary head (motions, edits).
    pub fn set_head(&mut self, head: usize) {
        self.primary.head = head;
    }

    /// Move head and anchor together (leaving visual mode, plain moves).
    pub fn collapse_primary(&mut self, at: usize) {
        self.primary = Selection::cursor(at);
    }

    /// Enter/extend visual: the anchor stays, the head walks.
    pub fn stretch_primary(&mut self, anchor: usize, head: usize) {
        self.primary = Selection { anchor, head };
    }

    /// Plant an extra cursor (both ends at `at`); one that meets a selection
    /// already there merges into it.
    pub fn plant_extra(&mut self, at: usize) {
        self.extras.push(Selection::cursor(at));
        self.merge();
    }

    /// Merge the selections (kernel `selections::merge`, many-selections RFC
    /// §2): sorted by start, a selection that starts inside another or at
    /// its start joins it, and the merged set keeps which selection is
    /// primary. Selections that only touch stay apart. A merged range keeps
    /// the anchor and head of a selection that spans it exactly (the
    /// primary's first), else it runs forward over the joined ranges.
    pub fn merge(&mut self) {
        if self.extras.is_empty() {
            return;
        }
        let mut all = Vec::with_capacity(1 + self.extras.len());
        all.push(self.primary);
        all.append(&mut self.extras);
        // stable: the primary leads the selections that share its start
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by_key(|&k| all[k].range().0);
        let ranges: Vec<(usize, usize)> = order.iter().map(|&k| all[k].range()).collect();
        let primary = order.iter().position(|&k| k == 0).unwrap_or(0);
        let mut out = vec![(0, 0); ranges.len()];
        let (count, held) = strop_kernel::selections::merge(&ranges, primary, &mut out);
        debug_assert!(count >= 1 && held < count, "a merged set keeps its primary");
        // the inputs of output range `i` are those starting before the next
        // output range starts (the kernel's `merge_apart`/`merge_covers`)
        let mut next = 0;
        for (i, &range) in out[..count].iter().enumerate() {
            let end = out.get(i + 1).filter(|_| i + 1 < count).map(|r| r.0);
            let mut exact = None;
            while next < order.len() && end.is_none_or(|end| ranges[next].0 < end) {
                let selection = all[order[next]];
                if selection.range() == range && (exact.is_none() || order[next] == 0) {
                    exact = Some(selection);
                }
                next += 1;
            }
            let selection = exact.unwrap_or(Selection {
                anchor: range.0,
                head: range.1,
            });
            if i == held {
                self.primary = selection;
            } else {
                self.extras.push(selection);
            }
        }
    }

    /// Esc: extras die, primary stays.
    pub fn collapse_extras(&mut self) {
        self.extras.clear();
    }

    /// Replace the extras wholesale — the motion cascade replants
    /// computed heads; cursors that meet merge.
    pub fn set_extras(&mut self, heads: impl IntoIterator<Item = usize>) {
        self.extras = heads.into_iter().map(Selection::cursor).collect();
        self.merge();
    }

    /// Plant a real (stretched) extra selection — occurrence selection
    /// (0049 §7) keeps anchor/head, unlike the collapsed `Space c`
    /// cursor. Skips ranges already owned by the primary or an extra.
    pub fn plant_extra_selection(&mut self, anchor: usize, head: usize) {
        let selection = Selection { anchor, head };
        if selection.range() == self.primary.range()
            || self
                .extras
                .iter()
                .any(|extra| extra.range() == selection.range())
        {
            return;
        }
        self.extras.push(selection);
        self.merge();
    }

    /// Replace the extras wholesale, keeping each anchor/head and
    /// direction — occurrence selections are real ranges, so the
    /// motion/insert cascades replant full selections where the plain
    /// cursor flow replants heads.
    pub fn set_extra_selections(&mut self, selections: impl IntoIterator<Item = Selection>) {
        self.extras = selections.into_iter().collect();
        self.merge();
    }

    /// Make the extra `selection` the primary; the primary becomes an
    /// extra. False when no extra is `selection`.
    pub fn make_primary(&mut self, selection: Selection) -> bool {
        let Some(at) = self.extras.iter().position(|extra| *extra == selection) else {
            return false;
        };
        self.extras[at] = std::mem::replace(&mut self.primary, selection);
        self.extras.sort_by_key(|extra| extra.range().0);
        true
    }

    /// The selection before the primary in document order, wrapping to the
    /// last; None with one selection.
    pub fn before_primary(&self) -> Option<Selection> {
        let start = self.primary.range().0;
        self.extras
            .iter()
            .rev()
            .find(|extra| extra.range().0 < start)
            .or(self.extras.last())
            .copied()
    }

    /// Drop one extra by exact identity (`Space m x`).
    /// Returns the removed selection when one matched.
    pub fn remove_extra(&mut self, selection: Selection) -> Option<Selection> {
        let at = self.extras.iter().position(|extra| *extra == selection)?;
        Some(self.extras.remove(at))
    }

    /// Map every endpoint in place, preserving selection direction and capacity.
    pub fn map_positions(&mut self, mut map: impl FnMut(usize) -> usize) {
        self.primary.anchor = map(self.primary.anchor);
        self.primary.head = map(self.primary.head);
        for selection in &mut self.extras {
            selection.anchor = map(selection.anchor);
            selection.head = map(selection.head);
        }
        self.merge();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_that_meet_merge() {
        let mut s = SelectionSet::default();
        s.collapse_primary(5);
        s.plant_extra(5); // a cursor on the primary is the primary
        assert_eq!(s.count(), 1);
        s.plant_extra(2);
        s.plant_extra(2); // a second cursor on the same byte merges
        assert_eq!(s.heads(), vec![5, 2]);
        s.set_extras([9, 2, 9, 5]);
        assert_eq!(s.heads(), vec![5, 2, 9]);
        s.collapse_extras();
        assert_eq!(s.count(), 1);
    }

    #[test]
    fn planting_a_range_the_primary_or_an_extra_already_owns_adds_nothing() {
        let mut s = SelectionSet::default();
        s.stretch_primary(2, 5);
        s.plant_extra_selection(2, 5);
        assert_eq!(
            (s.count(), s.primary()),
            (1, Selection { anchor: 2, head: 5 })
        );
        // the same range in the other direction is still the primary's range
        s.plant_extra_selection(5, 2);
        assert_eq!(
            (s.count(), s.primary()),
            (1, Selection { anchor: 2, head: 5 })
        );
        s.plant_extra_selection(8, 10);
        assert_eq!(s.count(), 2);
        s.plant_extra_selection(10, 8);
        s.plant_extra_selection(8, 10);
        assert_eq!(s.count(), 2);
        assert_eq!(s.primary(), Selection { anchor: 2, head: 5 });
    }

    #[test]
    fn a_cursor_inside_a_selection_joins_it_and_the_primary_survives() {
        let mut s = SelectionSet::default();
        s.stretch_primary(8, 3); // backwards over 3..8
        s.set_extra_selections([
            Selection::cursor(5),
            Selection::cursor(8),
            Selection::cursor(12),
        ]);
        // 5 lies inside, 8 only touches the end, 12 is apart
        assert_eq!(s.primary(), Selection { anchor: 8, head: 3 });
        assert_eq!(s.heads(), vec![3, 8, 12]);
        // a selection reaching past the primary merges with it forward
        s.set_extra_selections([Selection {
            anchor: 6,
            head: 10,
        }]);
        assert_eq!(
            s.primary(),
            Selection {
                anchor: 3,
                head: 10
            }
        );
        assert_eq!(s.count(), 1);
    }
}
