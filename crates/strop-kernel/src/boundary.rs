//! Project boundaries in one pinned workspace incarnation. Each `u64` names one
//! complete native path component. The host must intern by exact native equality
//! (including non-Unicode names), not by a digest or display name; all paths
//! use the same interner and are relative to the same observed workspace.

use alloc::vec::Vec;

fn encloses(root: &[u64], path: &[u64]) -> bool {
    if root.len() > path.len() {
        return false;
    }
    let mut i = 0;
    while i < root.len() {
        if root[i] != path[i] {
            return false;
        }
        i += 1;
    }
    true
}

fn consider(path: &[u64], root: &[u64], best: Option<usize>) -> Option<usize> {
    match best {
        Some(depth) if root.len() <= depth => return best,
        _ => {}
    }
    if encloses(root, path) {
        Some(root.len())
    } else {
        best
    }
}

/// Select the deepest enclosing boundary from all declared and discovered roots,
/// in any order. `Some(d)` identifies the project by `path[..d]` within this
/// workspace, so duplicate evidence at the same path denotes just one project.
/// `None` means no enclosing record; an explicit workspace root gives `Some(0)`.
#[must_use]
pub fn deepest(path: &[u64], roots: &[Vec<u64>]) -> Option<usize> {
    let mut best = None;
    let mut i = 0;
    while i < roots.len() {
        best = consider(path, &roots[i], best);
        i += 1;
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn deepest_enclosing_root_wins_in_any_order() {
        let path = [1, 2, 3];
        let shallow = vec![1];
        let mid = vec![1, 2];
        let deep = vec![1, 2, 3];
        let orders = [
            [&shallow, &mid, &deep],
            [&deep, &mid, &shallow],
            [&mid, &deep, &shallow],
            [&shallow, &deep, &mid],
        ];
        for order in orders {
            let roots = [order[0].clone(), order[1].clone(), order[2].clone()];
            assert_eq!(deepest(&path, &roots), Some(3));
        }
        assert_eq!(deepest(&path, &[shallow, mid]), Some(2));
    }

    #[test]
    fn duplicate_roots_denote_one_project() {
        let roots = [vec![4, 5], vec![4, 5], vec![4]];
        assert_eq!(deepest(&[4, 5, 6], &roots), Some(2));
    }

    #[test]
    fn no_enclosing_root_is_none_and_the_workspace_root_is_some_zero() {
        assert_eq!(deepest(&[1, 2], &[]), None);
        // A sibling, a divergent prefix and a root longer than the path never enclose.
        let elsewhere = [vec![2], vec![1, 3], vec![1, 2, 3]];
        assert_eq!(deepest(&[1, 2], &elsewhere), None);
        let with_workspace = [vec![2], Vec::new()];
        assert_eq!(deepest(&[1, 2], &with_workspace), Some(0));
        assert_eq!(deepest(&[], &[Vec::new()]), Some(0));
    }

    #[test]
    fn a_path_is_enclosed_by_itself_but_a_deeper_unrelated_root_does_not_win() {
        let roots = [vec![1, 2], vec![1, 9, 9]];
        assert_eq!(deepest(&[1, 2], &roots), Some(2));
    }
}
