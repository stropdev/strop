//! Undo history tree calculus (`#511`, `HIST-1`, `HIST-2`, `HIST-4`, `HIST-5`).
//!
//! Pure, total tree operations over revision indices: graph validation,
//! committing a new revision, stepping one revision up (`undo`) or down
//! (`redo`), and jumping across a fork (`jump`) with `last_child` bookkeeping.

use alloc::vec::Vec;

/// Structural links of one revision in the undo tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    /// Parent revision index (`0` for the root sentinel; `< index` otherwise).
    pub parent: usize,
    /// Last-visited child revision, if any (`> index` and pointing back here).
    pub last_child: Option<usize>,
}

/// Whether `nodes` and `current` satisfy the `HIST-1` tree invariant:
/// - `nodes` is non-empty and `current < nodes.len()`;
/// - node 0 is the root (`nodes[0].parent == 0`);
/// - every node `i > 0` has `nodes[i].parent < i`;
/// - every `nodes[i].last_child == Some(c)` satisfies `i < c < nodes.len()`
///   and `nodes[c].parent == i`.
pub fn valid(nodes: &[Node], current: usize) -> bool {
    if nodes.is_empty() || current >= nodes.len() {
        return false;
    }
    let mut i = 0;
    while i < nodes.len() {
        let node = nodes[i];
        if i == 0 {
            if node.parent != 0 {
                return false;
            }
        } else if node.parent >= i {
            return false;
        }
        if let Some(child) = node.last_child {
            if child <= i || child >= nodes.len() || nodes[child].parent != i {
                return false;
            }
        }
        i += 1;
    }
    true
}

/// Append a new revision whose parent is `current`, make it `current`'s
/// `last_child`, and return the new revision index.
///
/// If `!valid(nodes, current)` or `nodes.len() >= usize::MAX >> 3`, returns
/// `current` without mutating `nodes`.
pub fn commit(nodes: &mut Vec<Node>, current: usize) -> usize {
    let bound = usize::MAX >> 3;
    if !valid(nodes, current) || nodes.len() >= bound {
        return current;
    }
    let idx = nodes.len();
    let parent_of_cur = nodes[current].parent;
    nodes.push(Node {
        parent: current,
        last_child: None,
    });
    nodes[current] = Node {
        parent: parent_of_cur,
        last_child: Some(idx),
    };
    idx
}

/// Step one revision toward the root (`current -> parent`), pointing
/// `nodes[parent].last_child` at `current`.
///
/// Returns `(new_current, Some(stepped_off))` when `current > 0` on a valid
/// tree, or `(current, None)` at the root or on an invalid tree.
pub fn undo(nodes: &mut [Node], current: usize) -> (usize, Option<usize>) {
    if !valid(nodes, current) || current == 0 {
        return (current, None);
    }
    let parent = nodes[current].parent;
    let grand = nodes[parent].parent;
    nodes[parent] = Node {
        parent: grand,
        last_child: Some(current),
    };
    (parent, Some(current))
}

/// Step one revision down `nodes[current].last_child`, if any.
///
/// Returns `(new_current, Some(entered))` when `nodes[current].last_child` is
/// set on a valid tree, or `(current, None)` otherwise.
pub fn redo(nodes: &[Node], current: usize) -> (usize, Option<usize>) {
    if !valid(nodes, current) {
        return (current, None);
    }
    let last = nodes[current].last_child;
    match last {
        Some(child) => (child, Some(child)),
        None => (current, None),
    }
}

/// Move from `current` to `target` in a valid tree, updating `last_child`
/// along the redo leg from the nearest common ancestor down to `target`.
///
/// Returns `(new_current, undo_leg, redo_leg)` where:
/// - `undo_leg` holds the revisions stepped off from `current` up to (not
///   including) the fork, in undo order;
/// - `redo_leg` holds the revisions entered from the fork down to `target`,
///   in redo order.
///
/// If `!valid(nodes, current)`, `target >= nodes.len()`, or
/// `nodes.len() >= usize::MAX >> 3`, leaves `nodes` unchanged and returns
/// `(current, Vec::new(), Vec::new())`.
pub fn jump(nodes: &mut [Node], current: usize, target: usize) -> (usize, Vec<usize>, Vec<usize>) {
    let bound = usize::MAX >> 3;
    if !valid(nodes, current) || target >= nodes.len() || nodes.len() >= bound {
        return (current, Vec::new(), Vec::new());
    }
    let mut a = current;
    let mut b = target;
    let mut undo_leg = Vec::new();
    let mut up_path = Vec::new();
    while a != b {
        if a > b {
            undo_leg.push(a);
            a = nodes[a].parent;
        } else {
            up_path.push(b);
            b = nodes[b].parent;
        }
    }
    let fork = a;
    let mut redo_leg = Vec::new();
    let mut k = up_path.len();
    while k > 0 {
        k -= 1;
        redo_leg.push(up_path[k]);
    }
    let mut p = fork;
    let mut i = 0;
    while i < redo_leg.len() {
        let child = redo_leg[i];
        let parent_of_p = nodes[p].parent;
        nodes[p] = Node {
            parent: parent_of_p,
            last_child: Some(child),
        };
        p = child;
        i += 1;
    }
    (target, undo_leg, redo_leg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn root() -> Vec<Node> {
        vec![Node {
            parent: 0,
            last_child: None,
        }]
    }

    #[test]
    fn commit_undo_redo_and_fork_jump() {
        let mut nodes = root();
        let mut cur = 0;
        assert!(valid(&nodes, cur));

        cur = commit(&mut nodes, cur);
        assert_eq!(cur, 1);
        cur = commit(&mut nodes, cur);
        assert_eq!(cur, 2);
        assert!(valid(&nodes, cur));

        let (next, step) = undo(&mut nodes, cur);
        assert_eq!((next, step), (1, Some(2)));
        cur = next;

        // Fork revision 3 from 1.
        cur = commit(&mut nodes, cur);
        assert_eq!(cur, 3);
        assert!(valid(&nodes, cur));

        // Jump across fork 3 -> 2: undo [3], redo [2], last_child[1] = Some(2).
        let (next, undo_leg, redo_leg) = jump(&mut nodes, cur, 2);
        assert_eq!(next, 2);
        assert_eq!(undo_leg, vec![3]);
        assert_eq!(redo_leg, vec![2]);
        assert_eq!(nodes[1].last_child, Some(2));
        assert!(valid(&nodes, next));

        // Undo then redo returns to 2.
        let (u1, s1) = undo(&mut nodes, next);
        assert_eq!((u1, s1), (1, Some(2)));
        let (r1, sr1) = redo(&nodes, u1);
        assert_eq!((r1, sr1), (2, Some(2)));

        // Jump to root and invalid target.
        let (at_root, uleg, rleg) = jump(&mut nodes, r1, 0);
        assert_eq!(at_root, 0);
        assert_eq!(uleg, vec![2, 1]);
        assert!(rleg.is_empty());
        assert_eq!(jump(&mut nodes, at_root, 99), (0, vec![], vec![]));
    }
}
