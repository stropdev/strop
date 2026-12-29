//! Partition a prefix into measured columns. The widest key and widest label
//! in a column need not come from the same row.

use super::Choice;
use std::cmp::Reverse;

pub(super) const GAP: usize = 2;

#[derive(Clone, Copy, Default)]
pub(super) struct Column {
    pub(super) len: usize,
    pub(super) height: usize,
    pub(super) keys: usize,
    labels: usize,
    headings: usize,
}

impl Column {
    fn add(&mut self, item: &Choice<'_>, heading: bool) {
        self.len = self.len.saturating_add(1);
        self.height = self
            .height
            .saturating_add(1)
            .saturating_add(usize::from(heading));
        self.keys = self.keys.max(item.key_cells);
        self.labels = self.labels.max(item.label_cells);
        self.headings = self.headings.max(item.heading_cells);
    }

    pub(super) fn width(self) -> usize {
        self.headings
            .max(self.keys.saturating_add(GAP).saturating_add(self.labels))
    }
}

#[derive(Default, Clone, Copy)]
struct Plan {
    last: Column,
    previous: usize,
    width: usize,
    splits: usize,
    columns: usize,
    height: usize,
}

impl Plan {
    // Whole groups first, then as many columns as will fit, then balance.
    fn cost(self) -> (usize, Reverse<usize>, usize) {
        (self.splits, Reverse(self.columns), self.height)
    }

    fn dominates(self, other: Self) -> bool {
        self.width <= other.width && self.cost() <= other.cost()
    }
}

/// Most cards fit one column per group. Only search for breaks when
/// a group is too tall or their combined widths exceed the frame.
pub(super) fn fit(items: &[Choice<'_>], width: usize, height: usize, single: bool) -> Vec<Column> {
    let mut columns = Vec::new();
    let mut used = 0usize;
    for group in items.chunk_by(|a, b| single || a.row.group == b.row.group) {
        let mut column = Column::default();
        for item in group {
            let heading = item.heading_cells > 0 && item.starts_group;
            if single && column.height.saturating_add(usize::from(heading)) >= height {
                break;
            }
            column.add(item, heading);
        }
        used = used.saturating_add(column.width());
        if !single && (column.height > height || used > width) {
            return breaks(items, width, height);
        }
        if column.len > 0 {
            columns.push(column);
        }
        used = used.saturating_add(GAP);
    }
    columns
}

/// For each prefix, try each legal last column. Retain a wider plan only
/// when it improves the breaks: a later group may need those spare cells.
/// The longest reachable prefix wins, so truncation never skips a choice.
fn breaks(items: &[Choice<'_>], width: usize, height: usize) -> Vec<Column> {
    let mut prefixes = vec![vec![Plan::default()]];
    for _ in items {
        let mut plans: Vec<Plan> = Vec::new();
        let mut column = Column::default();
        let mut next = None;
        for (item, before) in items.iter().zip(&prefixes).rev() {
            let group = item.row.group;
            column.add(item, item.heading_cells > 0 && next != Some(group));
            next = Some(group);
            if column.height > height {
                break;
            }
            for (previous, plan) in before.iter().enumerate() {
                // Only clip when the column has the whole frame to itself.
                let used = if plan.columns == 0 {
                    column.width().min(width)
                } else {
                    plan.width
                        .saturating_add(GAP)
                        .saturating_add(column.width())
                };
                if used > width {
                    continue;
                }
                let candidate = Plan {
                    last: column,
                    previous,
                    width: used,
                    splits: plan.splits.saturating_add(usize::from(!item.starts_group)),
                    columns: plan.columns.saturating_add(1),
                    height: plan.height.max(column.height),
                };
                if !plans.iter().any(|old| old.dominates(candidate)) {
                    plans.retain(|old| !candidate.dominates(*old));
                    plans.push(candidate);
                }
            }
        }
        if plans.is_empty() {
            break;
        }
        prefixes.push(plans);
    }

    let mut end = prefixes.len().saturating_sub(1);
    let mut best = prefixes
        .last()
        .and_then(|plans| plans.iter().min_by_key(|plan| plan.cost()));
    let mut columns = Vec::new();
    while let Some(plan) = best.filter(|p| p.columns > 0) {
        columns.push(plan.last);
        end = end.saturating_sub(plan.last.len);
        best = prefixes.get(end).and_then(|plans| plans.get(plan.previous));
    }
    debug_assert_eq!(end, 0);
    columns.reverse();
    columns
}
