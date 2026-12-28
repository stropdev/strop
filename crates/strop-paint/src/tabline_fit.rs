//! Tab line fit (plans/0113 §5, rule 6): which tab pages the tab line
//! shows, how far their names are cut, and which labels keep a name.
//! `tabline.rs` measures each label once and paints what `fit` and `named`
//! decide.
//!
//! A label is ` N name +k ● `: `base` cells for the number, the marks and
//! the blanks around them, and, when it is named, one blank and the name cut
//! to the cap. Rule 6: every label whole; else names cut, 24 cells down to
//! 6; else the other labels drop their names and the current name is cut
//! the same way; else a run of unnamed labels around the current one, `‹`
//! and `›` (one cell each) where tab pages go on.
//!
//! Invariants (tested below): the current tab page is always shown and
//! always named, and the row never runs past `columns` unless the current
//! label alone is shown (the painter clips it then).

/// One label's cells: `base` without the name, `name` the name's width.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label {
    pub base: usize,
    pub name: usize,
}

/// What fits: tab pages `first..end`, names cut to `cap`, and whether every
/// label but the current one has dropped its name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fit {
    pub first: usize,
    pub end: usize,
    pub cap: usize,
    pub short: bool,
}

/// Names are cut to at most this many cells before anything else gives…
const LONGEST: usize = 24;
/// …and never below this many.
const SHORTEST: usize = 6;
/// The whole-row candidates of one pass: names whole, then caps 24 to 6.
const CAPS: usize = 20;

/// Whether tab page `index` shows its name under `fit`.
pub fn named(fit: Fit, index: usize, current: usize) -> bool {
    !fit.short || index == current
}

fn label_cells(label: Label, cap: usize, named: bool) -> usize {
    if named {
        let name = if label.name < cap { label.name } else { cap };
        label.base.saturating_add(1).saturating_add(name)
    } else {
        label.base
    }
}

/// The cells of the row `fit` shows.
fn cells(labels: &[Label], current: usize, fit: Fit) -> usize {
    let mut total: usize = 0;
    let mut k = fit.first;
    while k < fit.end && k < labels.len() {
        total = total.saturating_add(label_cells(labels[k], fit.cap, named(fit, k, current)));
        k += 1;
    }
    if fit.first > 0 {
        total = total.saturating_add(1);
    }
    if fit.end < labels.len() {
        total = total.saturating_add(1);
    }
    total
}

/// Whole-row candidate `t` of `2 * CAPS`, in the order rule 6 tries them.
fn candidate(len: usize, t: usize) -> Fit {
    let short = t >= CAPS;
    let r = if short { t - CAPS } else { t };
    let cap = if r == 0 { usize::MAX } else { LONGEST + 1 - r };
    Fit {
        first: 0,
        end: len,
        cap,
        short,
    }
}

/// A run of unnamed labels around the current one, its name cut short.
fn run(first: usize, end: usize) -> Fit {
    Fit {
        first,
        end,
        cap: SHORTEST,
        short: true,
    }
}

/// Rule 6 for `labels` on a row of `columns` cells, `current` the current
/// tab page.
pub fn fit(labels: &[Label], current: usize, columns: usize) -> Fit {
    let mut t = 0;
    while t < 2 * CAPS && cells(labels, current, candidate(labels.len(), t)) > columns {
        t += 1;
    }
    if t < 2 * CAPS {
        return candidate(labels.len(), t);
    }
    // the current label first, then its right and left neighbours in turn
    let mut first = current;
    let mut end = current.saturating_add(1);
    let mut grew = true;
    while grew {
        let wider = end < labels.len() && cells(labels, current, run(first, end + 1)) <= columns;
        if wider {
            end += 1;
        }
        let earlier = first > 0 && cells(labels, current, run(first - 1, end)) <= columns;
        if earlier {
            first -= 1;
        }
        grew = wider || earlier;
    }
    run(first, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(count: usize) -> [Label; 8] {
        let mut out = [Label { base: 0, name: 0 }; 8];
        let mut k = 0;
        while k < count {
            out[k] = Label { base: 3, name: 10 };
            k += 1;
        }
        out
    }

    #[test]
    fn whole_labels_when_they_fit() {
        let labels = labels(3);
        let fit = fit(&labels[..3], 1, 42);
        assert_eq!(
            (fit.first, fit.end, fit.cap, fit.short),
            (0, 3, usize::MAX, false)
        );
    }

    #[test]
    fn names_are_cut_before_they_drop() {
        let labels = labels(3);
        // three labels of 3 + 1 + cap: a cap of 9 is 39 cells
        let fit = fit(&labels[..3], 1, 39);
        assert_eq!((fit.cap, fit.short), (9, false));
        let fit = super::fit(&labels[..3], 1, 20);
        assert_eq!(
            (fit.first, fit.end, fit.cap, fit.short),
            (0, 3, usize::MAX, true)
        );
    }

    #[test]
    fn a_narrow_row_shows_a_run_around_the_current_label() {
        let labels = labels(8);
        let fit = fit(&labels, 4, 20);
        assert!(fit.first <= 4 && 4 < fit.end && fit.short && fit.cap == SHORTEST);
        assert!(cells(&labels, 4, fit) <= 20);
        let alone = super::fit(&labels, 4, 1);
        assert_eq!((alone.first, alone.end), (4, 5));
    }

    fn row(labels: &[Label], current: usize, columns: usize) -> Fit {
        fit(labels, current, columns)
    }

    /// The whole row is the first candidate that fits: names are cut one cell
    /// at a time from 24 down to 6, then names drop off the other tabs.
    #[test]
    fn names_are_cut_one_cell_at_a_time_before_they_drop() {
        let labels = [Label { base: 3, name: 40 }; 3];
        // whole names: 3 * (3 + 1 + 40)
        assert_eq!(row(&labels, 1, 132).cap, usize::MAX);
        for columns in 30..132 {
            let fit = row(&labels, 1, columns);
            let cap = (columns / 3 - 4).min(24);
            assert_eq!(
                (fit.first, fit.end, fit.cap, fit.short),
                (0, 3, cap, false),
                "{columns}"
            );
        }
        // below that the other tabs lose their names; the current keeps its
        // name at the longest cap that fits: 6 + 4 + cap
        for columns in 16..30 {
            let fit = row(&labels, 1, columns);
            let cap = columns - 10;
            assert_eq!(
                (fit.first, fit.end, fit.cap, fit.short),
                (0, 3, cap, true),
                "{columns}"
            );
        }
    }

    /// A row too narrow for every tab shows the current one and as many of
    /// its neighbours as fit, right before left, never an empty row.
    #[test]
    fn a_run_around_the_current_tab_is_as_wide_as_it_fits() {
        // short labels: the current one is 3 + 1 + 6 cells, each other one 3,
        // and an arrow cell on each side that has more tabs beyond
        let labels = [Label { base: 3, name: 40 }; 8];
        for current in 0..8 {
            for columns in 0..31 {
                let fit = row(&labels, current, columns);
                assert!(fit.first <= current && current < fit.end && fit.end <= 8);
                assert!(fit.short && fit.cap == 6);
                let cells = |first, end| cells(&labels, current, run(first, end));
                if (fit.first, fit.end) != (current, current + 1) {
                    assert!(cells(fit.first, fit.end) <= columns, "{current} {columns}");
                }
                if fit.end < 8 {
                    assert!(
                        cells(fit.first, fit.end + 1) > columns,
                        "{current} {columns}"
                    );
                }
                if fit.first > 0 {
                    assert!(
                        cells(fit.first - 1, fit.end) > columns,
                        "{current} {columns}"
                    );
                }
            }
        }
        // exact shapes: the current label is 10 cells, each other one 3,
        // and an arrow is one
        let at = |current, columns| {
            let fit = row(&labels, current, columns);
            (fit.first, fit.end)
        };
        assert_eq!(at(0, 17), (0, 3));
        assert_eq!(at(0, 16), (0, 2));
        assert_eq!(at(0, 13), (0, 1));
        assert_eq!(at(7, 17), (5, 8));
        assert_eq!(at(3, 19), (2, 5));
        assert_eq!(at(3, 22), (2, 6));
        assert_eq!(at(3, 5), (3, 4));
        assert_eq!(at(3, 0), (3, 4));
    }

    #[test]
    fn the_cells_of_a_row_count_what_it_shows() {
        let labels = [Label { base: 3, name: 10 }; 4];
        let all = Fit {
            first: 0,
            end: 4,
            cap: usize::MAX,
            short: false,
        };
        assert_eq!(cells(&labels, 0, all), 4 * (3 + 1 + 10));
        let cut = Fit { cap: 6, ..all };
        assert_eq!(cells(&labels, 0, cut), 4 * (3 + 1 + 6));
        let short = Fit { short: true, ..all };
        assert_eq!(cells(&labels, 2, short), 3 * 3 + (3 + 1 + 10));
        // an arrow cell marks tabs hidden on either side
        let middle = Fit {
            first: 1,
            end: 3,
            ..all
        };
        assert_eq!(cells(&labels, 0, middle), 2 * 14 + 2);
        let head = Fit {
            first: 0,
            end: 3,
            ..all
        };
        assert_eq!(cells(&labels, 0, head), 3 * 14 + 1);
        let tail = Fit {
            first: 1,
            end: 4,
            ..all
        };
        assert_eq!(cells(&labels, 0, tail), 3 * 14 + 1);
        // a row never counts labels the list does not have
        let past = Fit { end: 9, ..all };
        assert_eq!(cells(&labels, 0, past), 4 * 14);
        let empty = Fit {
            first: 2,
            end: 2,
            ..all
        };
        assert_eq!(cells(&labels, 0, empty), 2);
    }

    #[test]
    fn a_candidate_row_is_whole_then_cut_then_short() {
        let caps = |t| candidate(5, t).cap;
        assert_eq!(caps(0), usize::MAX);
        assert_eq!(caps(1), 24);
        assert_eq!(caps(19), 6);
        assert_eq!(caps(20), usize::MAX);
        assert_eq!(caps(21), 24);
        assert_eq!(caps(39), 6);
        assert!(!candidate(5, 19).short && candidate(5, 20).short);
        assert_eq!((candidate(5, 3).first, candidate(5, 3).end), (0, 5));
    }

    /// Property sweep (#1175): across varied heterogeneous tab bars, current
    /// indices and screen widths, the current tab is always visible and named,
    /// the returned slice is in bounds, and the rendered row never exceeds
    /// `columns` unless the current tab alone overflows.
    #[test]
    fn property_current_always_shown_and_row_fits_width() {
        let mut seed: u64 = 0x57ab_1175;
        let mut next = || -> usize {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize
        };
        for _ in 0..1_000 {
            let count = 1 + (next() % 20);
            let labels: Vec<Label> = (0..count)
                .map(|_| Label {
                    base: 2 + (next() % 8),
                    name: next() % 40,
                })
                .collect();
            let current = next() % count;
            let columns = next() % 240;
            let f = fit(&labels, current, columns);
            assert!(
                f.first <= current && current < f.end && f.end <= count,
                "invalid range {f:?} for current={current} len={count}"
            );
            assert!(
                named(f, current, current),
                "current tab must always keep its name: {f:?}"
            );
            if !(f.first == current && f.end == current + 1) {
                assert!(
                    cells(&labels, current, f) <= columns,
                    "row {} > columns {} for {f:?}",
                    cells(&labels, current, f),
                    columns
                );
            }
        }
    }
}
