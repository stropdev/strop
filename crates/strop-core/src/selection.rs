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
    #[tauten::pure]
    #[tauten::ensures(result.anchor == at && result.head == at)]
    pub fn cursor(at: usize) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    #[tauten::pure]
    pub fn collapsed(self) -> bool {
        self.anchor == self.head
    }

    /// The head moved to `head`: a caret stays a caret (its anchor moves
    /// with it), a stretched selection keeps its anchor.
    #[tauten::pure]
    #[tauten::ensures(result.head == head)]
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
    #[tauten::pure]
    #[tauten::ensures(result.0 <= result.1)]
    pub fn range(self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

/// The editor's selections: a primary plus zero or more extras.
/// Invariant (enforced by `merge` on every mutation and on `Deserialize`,
/// `POS-10`): the selections are apart and the extras sorted by start;
/// selections that met became one. Fields are private so callers cannot
/// construct an unmerged set:
///
/// ```compile_fail
/// use strop_core::selection::{Selection, SelectionSet};
/// let mut set = SelectionSet::default();
/// set.extras.push(Selection::cursor(0));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SelectionSet {
    primary: Selection,
    extras: Vec<Selection>,
}

impl<'de> serde::Deserialize<'de> for SelectionSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct RawSelectionSet {
            primary: Selection,
            extras: Vec<Selection>,
        }
        let raw = RawSelectionSet::deserialize(deserializer)?;
        let mut set = Self {
            primary: raw.primary,
            extras: raw.extras,
        };
        set.merge();
        Ok(set)
    }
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

    /// Move the primary head (motions, edits); merges if it meets an extra.
    pub fn set_head(&mut self, head: usize) {
        self.primary.head = head;
        self.merge();
    }

    /// Move head and anchor together (leaving visual mode, plain moves);
    /// merges if it meets an extra.
    pub fn collapse_primary(&mut self, at: usize) {
        self.primary = Selection::cursor(at);
        self.merge();
    }

    /// Enter/extend visual: the anchor stays, the head walks; merges if it
    /// overlaps an extra.
    pub fn stretch_primary(&mut self, anchor: usize, head: usize) {
        self.primary = Selection { anchor, head };
        self.merge();
    }

    /// Replace primary and extras together atomically and normalize (`POS-10`).
    /// Cascades that compute new primary and extra selections at once use this
    /// instead of mutating primary while stale extras are still present.
    pub fn replace(&mut self, primary: Selection, extras: impl IntoIterator<Item = Selection>) {
        self.primary = primary;
        self.extras = extras.into_iter().collect();
        self.merge();
    }

    /// Replace primary and extras with collapsed cursors atomically (`POS-10`).
    pub fn replace_cursors(&mut self, primary: usize, extras: impl IntoIterator<Item = usize>) {
        self.replace(
            Selection::cursor(primary),
            extras.into_iter().map(Selection::cursor),
        );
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
    /// (0049 §7) keeps anchor/head, unlike a collapsed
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

    #[test]
    fn primary_mutators_and_deserialize_enforce_pos_10_disjointness() {
        let mut s = SelectionSet::default();
        s.collapse_primary(1);
        s.plant_extra_selection(5, 10);
        // Moving primary head into an extra merges instead of overlapping.
        s.set_head(7);
        assert_eq!(s.count(), 1);
        assert_eq!(
            s.primary(),
            Selection {
                anchor: 1,
                head: 10
            }
        );

        // Collapsing primary onto an extra merges them.
        s.replace_cursors(2, [8, 12]);
        s.collapse_primary(8);
        assert_eq!(s.heads(), vec![8, 12]);

        // Stretching primary across an extra merges them.
        s.replace(Selection::cursor(2), [Selection { anchor: 5, head: 9 }]);
        s.stretch_primary(2, 7);
        assert_eq!(s.count(), 1);
        assert_eq!(s.primary(), Selection { anchor: 2, head: 9 });

        // Deserializing unsorted, overlapping selections normalizes via merge().
        let json = r#"{"primary":{"anchor":4,"head":8},"extras":[{"anchor":12,"head":15},{"anchor":6,"head":10},{"anchor":1,"head":2}]}"#;
        let loaded: SelectionSet = serde_json::from_str(json).expect("deserializes");
        assert_eq!(
            loaded.primary(),
            Selection {
                anchor: 4,
                head: 10
            }
        );
        assert_eq!(
            loaded.extra_heads(),
            &[
                Selection { anchor: 1, head: 2 },
                Selection {
                    anchor: 12,
                    head: 15
                }
            ]
        );
    }
}

#[cfg(test)]
mod set_tests {
    use super::*;

    fn sel(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head }
    }

    fn set(primary: Selection, extras: &[Selection]) -> SelectionSet {
        let mut s = SelectionSet::default();
        s.stretch_primary(primary.anchor, primary.head);
        s.extras = extras.to_vec();
        s
    }

    #[test]
    fn a_selection_is_collapsed_when_its_ends_meet_and_moves_by_its_head() {
        assert!(Selection::cursor(4).collapsed());
        assert!(!sel(4, 5).collapsed());
        assert!(!sel(5, 4).collapsed());
        // a caret drags its anchor along, a stretch keeps it
        assert_eq!(Selection::cursor(4).with_head(9), Selection::cursor(9));
        assert_eq!(sel(4, 6).with_head(9), sel(4, 9));
        assert_eq!(sel(6, 4).range(), (4, 6));
        assert_eq!(sel(4, 6).range(), (4, 6));
    }

    #[test]
    fn the_heads_and_extras_are_read_back_in_order() {
        let mut s = set(sel(1, 2), &[sel(5, 6), sel(9, 9)]);
        assert_eq!(s.extra_heads(), &[sel(5, 6), sel(9, 9)]);
        assert_eq!(s.heads(), vec![2, 6, 9]);
        assert_eq!(s.count(), 3);
        s.set_head(7);
        assert_eq!(s.primary(), sel(1, 7));
        assert_eq!(s.heads()[0], 7);
        assert!(SelectionSet::default().extra_heads().is_empty());
    }

    #[test]
    fn merging_joins_overlaps_and_starts_but_not_selections_that_only_touch() {
        // touching ends stay apart, in order of start
        let mut s = set(sel(10, 12), &[sel(2, 5), sel(5, 8)]);
        s.merge();
        assert_eq!(s.primary(), sel(10, 12));
        assert_eq!(s.extra_heads(), &[sel(2, 5), sel(5, 8)]);
        // an overlap becomes one range running forward over both
        let mut s = set(sel(10, 12), &[sel(2, 6), sel(4, 8)]);
        s.merge();
        assert_eq!(s.extra_heads(), &[sel(2, 8)]);
        assert_eq!(s.primary(), sel(10, 12));
        // the same start: the shorter one joins the longer
        let mut s = set(sel(10, 12), &[sel(2, 4), sel(2, 9)]);
        s.merge();
        assert_eq!(s.extra_heads(), &[sel(2, 9)]);
        // a selection nested in the primary joins the primary, and the primary keeps its direction
        let mut s = set(sel(9, 2), &[sel(4, 5)]);
        s.merge();
        assert_eq!((s.count(), s.primary()), (1, sel(9, 2)));
        // a primary that starts after the extras it overlaps is the merged range's primary
        let mut s = set(sel(5, 9), &[sel(2, 6)]);
        s.merge();
        assert_eq!((s.count(), s.primary()), (1, sel(2, 9)));
        // extras given out of order come out sorted
        let mut s = set(sel(0, 0), &[sel(20, 21), sel(10, 11), sel(30, 31)]);
        s.merge();
        assert_eq!(s.extra_heads(), &[sel(10, 11), sel(20, 21), sel(30, 31)]);
        // a set with no extras is left alone
        let mut s = set(sel(3, 1), &[]);
        s.merge();
        assert_eq!(s.primary(), sel(3, 1));
    }

    #[test]
    fn the_primary_leads_selections_that_share_its_start() {
        let mut s = set(sel(5, 5), &[sel(5, 9)]);
        s.merge();
        assert_eq!((s.count(), s.primary()), (1, sel(5, 9)));
        let mut s = set(sel(5, 9), &[sel(5, 5)]);
        s.merge();
        assert_eq!((s.count(), s.primary()), (1, sel(5, 9)));
    }

    #[test]
    fn planting_a_selection_merges_it_with_what_it_meets() {
        let mut s = SelectionSet::default();
        s.stretch_primary(0, 3);
        s.plant_extra_selection(2, 6);
        assert_eq!((s.count(), s.primary()), (1, sel(0, 6)));
        s.plant_extra_selection(10, 12);
        assert_eq!(s.extra_heads(), &[sel(10, 12)]);
        // a range that equals an extra, or the primary, is not planted again
        s.plant_extra_selection(12, 10);
        s.plant_extra_selection(0, 6);
        assert_eq!(s.count(), 2);
        // a different range that merely shares an end is planted
        s.plant_extra_selection(10, 11);
        assert_eq!(s.count(), 2, "it lies inside the extra and joins it");
        s.plant_extra_selection(8, 9);
        assert_eq!(s.count(), 3);
        assert_eq!(s.heads(), vec![6, 9, 12]);
    }

    #[test]
    fn an_extra_becomes_the_primary_and_the_primary_an_extra() {
        let mut s = set(sel(1, 2), &[sel(5, 6), sel(9, 9)]);
        assert!(!s.make_primary(sel(7, 8)));
        assert!(!s.make_primary(sel(1, 2)), "the primary is not an extra");
        assert_eq!(s.primary(), sel(1, 2));
        assert!(s.make_primary(sel(9, 9)));
        assert_eq!(s.primary(), sel(9, 9));
        assert_eq!(s.extra_heads(), &[sel(1, 2), sel(5, 6)], "kept in order");
        assert!(s.make_primary(sel(1, 2)));
        assert_eq!(s.extra_heads(), &[sel(5, 6), sel(9, 9)]);
    }

    #[test]
    fn the_selection_before_the_primary_wraps_to_the_last() {
        let s = set(sel(10, 11), &[sel(2, 3), sel(5, 6), sel(20, 21)]);
        assert_eq!(s.before_primary(), Some(sel(5, 6)));
        let s = set(sel(2, 3), &[sel(5, 6), sel(20, 21)]);
        assert_eq!(s.before_primary(), Some(sel(20, 21)));
        // the nearest one below, not the first found from the front
        let s = set(sel(30, 31), &[sel(2, 3), sel(5, 6)]);
        assert_eq!(s.before_primary(), Some(sel(5, 6)));
        // one that starts where the primary starts is not before it
        let s = set(sel(5, 9), &[sel(5, 5)]);
        assert_eq!(s.before_primary(), Some(sel(5, 5)));
        assert_eq!(SelectionSet::default().before_primary(), None);
    }

    #[test]
    fn removing_an_extra_needs_its_exact_identity() {
        let mut s = set(sel(1, 2), &[sel(5, 6), sel(9, 9)]);
        assert_eq!(s.remove_extra(sel(6, 5)), None);
        assert_eq!(s.remove_extra(sel(1, 2)), None);
        assert_eq!(s.remove_extra(sel(5, 6)), Some(sel(5, 6)));
        assert_eq!(s.extra_heads(), &[sel(9, 9)]);
        assert_eq!(s.remove_extra(sel(9, 9)), Some(sel(9, 9)));
        assert_eq!(s.count(), 1);
    }

    #[test]
    fn mapping_positions_moves_every_end_and_keeps_direction() {
        let mut s = set(sel(8, 3), &[sel(12, 14), sel(20, 20)]);
        s.map_positions(|p| p + 1);
        assert_eq!(s.primary(), sel(9, 4));
        assert_eq!(s.extra_heads(), &[sel(13, 15), sel(21, 21)]);
        // positions that now meet merge
        let mut s = set(sel(0, 2), &[sel(6, 8)]);
        s.map_positions(|p| p.min(4));
        assert_eq!(s.count(), 2);
        let mut s = set(sel(0, 5), &[sel(2, 8)]);
        s.map_positions(|p| p.min(4));
        assert_eq!((s.count(), s.primary()), (1, sel(0, 4)));
    }

    #[test]
    fn merging_keeps_the_direction_of_what_it_keeps() {
        // selections that only touch stay apart, each as it was
        let mut s = set(sel(0, 3), &[sel(5, 3)]);
        s.merge();
        assert_eq!(
            (s.primary(), s.extra_heads()),
            (sel(0, 3), &[sel(5, 3)][..])
        );
        // a backward extra, apart from a backward primary
        let mut s = set(sel(3, 0), &[sel(9, 5)]);
        s.merge();
        assert_eq!(
            (s.primary(), s.extra_heads()),
            (sel(3, 0), &[sel(9, 5)][..])
        );
        // a duplicate of the primary's range never replaces it
        let mut s = set(sel(0, 3), &[sel(3, 0)]);
        s.merge();
        assert_eq!((s.primary(), s.count()), (sel(0, 3), 1));
        // the primary spans the others exactly: its own direction stays
        let mut s = set(sel(6, 0), &[sel(2, 3), sel(1, 2), sel(6, 0)]);
        s.merge();
        assert_eq!((s.primary(), s.count()), (sel(6, 0), 1));
        // an extra that spans the set exactly gives the merged range its direction
        let mut s = set(sel(1, 2), &[sel(5, 0)]);
        s.merge();
        assert_eq!((s.primary(), s.count()), (sel(5, 0), 1));
        // overlapping ranges join forward over both
        let mut s = set(sel(4, 1), &[sel(7, 3)]);
        s.merge();
        assert_eq!((s.primary(), s.count()), (sel(1, 7), 1));
        // three apart selections keep their order and each its direction
        let mut s = set(sel(8, 6), &[sel(3, 1), sel(12, 10)]);
        s.merge();
        assert_eq!(s.primary(), sel(8, 6));
        assert_eq!(s.extra_heads(), [sel(3, 1), sel(12, 10)]);
    }
}
