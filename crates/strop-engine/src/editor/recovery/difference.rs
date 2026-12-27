//! Exact line counts for the recovery offer. No edit script or flattened text.

use ropey::Rope;

#[cfg(test)]
mod tests;

// Bound the frontier, the work walking equal runs (including common edges),
// and repeated comparisons of long lines independently.
const MAX_EDITS: usize = 1_024;
const MAX_COMPARISONS: usize = 1_000_000;
const MAX_COMPARED_BYTES: usize = 32 * 1024 * 1024;

fn line_count(text: &Rope) -> usize {
    // Keep the terminator in the comparison, but not Ropey's empty line
    // after it. An empty file likewise contributes no lines.
    let last = text.len_bytes().checked_sub(1);
    if matches!(last.and_then(|i| text.get_byte(i)), None | Some(b'\n')) {
        text.len_lines().saturating_sub(1)
    } else {
        text.len_lines()
    }
}

/// Added and removed lines, or no estimate if cancelled or over budget.
pub(super) fn count(
    source: &Rope,
    draft: &Rope,
    cancelled: impl Fn() -> bool,
) -> Option<(usize, usize)> {
    if cancelled() {
        return None;
    }
    let mut comparisons = MAX_COMPARISONS;
    let mut bytes = MAX_COMPARED_BYTES;
    let mut same = |x, y| {
        if cancelled() {
            return None;
        }
        comparisons = comparisons.checked_sub(1)?;
        let a = source.get_line(x)?;
        let b = draft.get_line(y)?;
        if a.len_bytes() != b.len_bytes() {
            return Some(false);
        }
        bytes = bytes.checked_sub(a.len_bytes())?;
        Some(a == b)
    };

    let mut old = line_count(source);
    let mut new = line_count(draft);
    let mut prefix = 0;
    while prefix < old.min(new) && same(prefix, prefix)? {
        prefix = prefix.checked_add(1)?;
    }
    while prefix < old.min(new) {
        let x = old.checked_sub(1)?;
        let y = new.checked_sub(1)?;
        if !same(x, y)? {
            break;
        }
        (old, new) = (x, y);
    }
    // Pure insertion or deletion needs no frontier, regardless of size.
    if prefix == old.min(new) {
        return (!cancelled()).then_some((new.checked_sub(prefix)?, old.checked_sub(prefix)?));
    }
    if old.abs_diff(new) > MAX_EDITS {
        return None;
    }

    // Myers: on the diagonal with r removals and a additions, m matched
    // lines put us at (r + m, a + m). Either last edit preserves m, so
    // take the farther of the two previous diagonals, then extend its run.
    // Update in place, saving the previous slot before overwriting it.
    let mut frontier = vec![prefix];
    for edits in 1..=MAX_EDITS {
        if cancelled() {
            return None;
        }
        frontier.push(0);
        let mut after_removal = 0;
        for (removed, slot) in frontier.iter_mut().enumerate() {
            let added = edits.checked_sub(removed)?;
            let matched = after_removal.max(*slot);
            after_removal = *slot;
            let mut x = removed.checked_add(matched)?;
            let mut y = added.checked_add(matched)?;
            while x < old && y < new && same(x, y)? {
                x = x.checked_add(1)?;
                y = y.checked_add(1)?;
            }
            if x == old && y == new {
                return (!cancelled()).then_some((added, removed));
            }
            *slot = x.checked_sub(removed)?;
        }
    }
    None
}
