//! Tab line fit (plans/0113 §5, rule 6; measured-performance RFC D9): which
//! tab pages the tab line shows, how far their names are cut, and which
//! labels keep a name. `render/tabline.rs` measures each label once and
//! paints exactly what `fit` and `named` decide.
//!
//! A label is ` N name +k ● `: `base` cells for the number, the marks and
//! the blanks around them, and, when it is named, one blank and the name cut
//! to the cap. Rule 6: every label whole; else names cut, 24 cells down to
//! 6; else the other labels drop their names and the current name is cut
//! the same way; else a run of unnamed labels around the current one, `‹`
//! and `›` (one cell each) where tab pages go on.
//!
//! Proved (proofs/Kernel/Tabline.lean): the current tab page is always
//! shown and always named, and the row never runs past the width unless the
//! current label alone is shown (the paint clips it then).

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
}
