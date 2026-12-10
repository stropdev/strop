//! The undo tree's walk (HIST-1, HIST-2, HIST-4, HIST-5; #511). Revisions are
//! node indices: node 0 is the root, `parent[i] < i` for every other node, and
//! `last_child[p]` is the child a redo from `p` goes to, when one was visited.
//! `strop-core`'s `History` keeps the edit payloads beside these arrays and
//! asks every question about the shape here: where a move goes (`plan`), which
//! pointers it leaves (`links`) and what it costs (`depth`).
//!
//! Proved (proofs/Kernel/History.lean):
//!
//! - `plan` finds a move's path: the nodes undone from `from` up to the
//!   nearest common ancestor of `from` and `to` (`ups`, in undo order) and the
//!   nodes redone from there down to `to` (`downs`, target first), each a
//!   child of the next on its leg;
//! - on a well-formed tree, walking the path (undo each node of `ups`, redo
//!   each of `downs` back to front) from the text of `from` gives the text of
//!   `to`, given only that undoing a node inverts redoing it (HIST-3): undo,
//!   redo and `Jump` land on the exact text of the revision (HIST-4);
//! - `links` returns, for a move, the last-visited pointers it leaves: every
//!   node undone points its parent at itself and every node redone is the
//!   pointer of its parent, so a redo from any node of the path retraces it
//!   (HIST-5) and undo then redo, and redo then undo, are the identity
//!   (HIST-2); setting those pointers keeps the tree well formed (HIST-1).
//!
//! None of the functions fails on any input: out-of-range nodes and arrays
//! too short for the path stop the walk, which is exact on a well-formed tree
//! with room.

/// The number of steps from `at` up to the root (node 0), counted at most
/// `parent.len()` times, so that no input loops: a node outside the tree has
/// depth 0.
pub fn depth(parent: &[usize], at: usize) -> usize {
    let mut node = at;
    let mut steps = 0;
    while node != 0 && node < parent.len() && steps < parent.len() {
        node = parent[node];
        steps += 1;
    }
    steps
}

/// The move from node `from` to node `to`: undo from `from` up to (not
/// including) the nearest common ancestor, then redo down to `to`. `ups[..u]`
/// receives the nodes undone, `from` first; `downs[..d]` the nodes redone,
/// `to` first (the move redoes them last first). Returns `(u, d)`. A move to
/// the same node is `(0, 0)`.
pub fn plan(
    parent: &[usize],
    from: usize,
    to: usize,
    ups: &mut [usize],
    downs: &mut [usize],
) -> (usize, usize) {
    let mut left = depth(parent, from);
    let mut right = depth(parent, to);
    let mut fuel = left.saturating_add(right);
    let mut low = from;
    let mut high = to;
    let mut u = 0;
    let mut d = 0;
    while low != high && fuel > 0 && low < parent.len() && high < parent.len() {
        if left >= right {
            if u < ups.len() {
                ups[u] = low;
            }
            u += 1;
            low = parent[low];
            left = left.saturating_sub(1);
        } else {
            if d < downs.len() {
                downs[d] = high;
            }
            d += 1;
            high = parent[high];
            right = right.saturating_sub(1);
        }
        fuel -= 1;
    }
    (u, d)
}

/// The last-visited pointers a move planned by `plan` leaves, as `(node,
/// child)` pairs in `out`: each node undone becomes its parent's pointer, and
/// each node redone becomes its parent's, down from the common ancestor.
/// `ups` and `downs` are the first `u` and `d` entries `plan` wrote. Returns
/// how many pairs it wrote: `u + d`.
pub fn links(
    parent: &[usize],
    from: usize,
    ups: &[usize],
    downs: &[usize],
    out: &mut [(usize, usize)],
) -> usize {
    let mut n = 0;
    let mut k = 0;
    // the common ancestor: where the last node undone hangs, or `from`
    let mut fork = from;
    while k < ups.len() {
        let node = ups[k];
        if node < parent.len() && n < out.len() {
            out[n] = (parent[node], node);
            n += 1;
        }
        fork = if node < parent.len() {
            parent[node]
        } else {
            fork
        };
        k += 1;
    }
    let mut above = fork;
    k = downs.len();
    while k > 0 {
        k -= 1;
        if n < out.len() {
            out[n] = (above, downs[k]);
            n += 1;
        }
        above = downs[k];
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    // 0 - 1 - 2 - 3
    //      \- 4 - 5
    //          \- 6
    const TREE: [usize; 7] = [0, 0, 1, 2, 1, 4, 4];

    fn walk(from: usize, to: usize) -> (Vec<usize>, Vec<usize>) {
        let mut ups = [0; 8];
        let mut downs = [0; 8];
        let (u, d) = plan(&TREE, from, to, &mut ups, &mut downs);
        (ups[..u].to_vec(), downs[..d].to_vec())
    }

    #[test]
    fn depths_count_steps_to_the_root() {
        assert_eq!(depth(&TREE, 0), 0);
        assert_eq!(depth(&TREE, 3), 3);
        assert_eq!(depth(&TREE, 6), 3);
        assert_eq!(depth(&TREE, 99), 0);
        // a cycle is cut off rather than followed
        assert_eq!(depth(&[0, 2, 1], 1), 3);
    }

    #[test]
    fn a_move_undoes_to_the_fork_then_redoes_down() {
        assert_eq!(walk(3, 6), (vec![3, 2], vec![6, 4]));
        assert_eq!(walk(6, 3), (vec![6, 4], vec![3, 2]));
        assert_eq!(walk(3, 1), (vec![3, 2], vec![]));
        assert_eq!(walk(1, 6), (vec![], vec![6, 4]));
        assert_eq!(walk(5, 5), (vec![], vec![]));
        assert_eq!(walk(2, 0), (vec![2, 1], vec![]));
    }

    #[test]
    fn a_move_leaves_the_pointers_of_its_path() {
        let (ups, downs) = walk(3, 6);
        let mut out = [(0, 0); 8];
        let n = links(&TREE, 3, &ups, &downs, &mut out);
        assert_eq!(&out[..n], &[(2, 3), (1, 2), (1, 4), (4, 6)]);
        let (ups, downs) = walk(1, 0);
        let n = links(&TREE, 1, &ups, &downs, &mut out);
        assert_eq!(&out[..n], &[(0, 1)]);
    }

    #[test]
    fn nothing_fails_on_a_broken_tree() {
        let mut ups = [0; 1];
        let mut downs = [0; 1];
        // too little room, a node outside the tree, a cycle
        assert_eq!(plan(&TREE, 3, 6, &mut ups, &mut downs), (2, 2));
        let _ = plan(&TREE, 40, 41, &mut ups, &mut downs);
        let _ = plan(&[0, 2, 1], 1, 2, &mut ups, &mut downs);
        let mut out = [(0, 0); 1];
        let _ = links(&TREE, 3, &[3, 2], &[6, 4], &mut out);
        let _ = links(&[], 3, &[3], &[6], &mut out);
    }
}
