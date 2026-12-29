//! Bounded line diff for the undo browser preview (#1049): shows what
//! restoring a revision would change relative to the origin buffer's live
//! text without ever mutating the live rope (`EDIT-1`).

use crate::view::{UndoDiffKind, UndoDiffLine, UndoDiffPreview};
use ropey::Rope;
use strop_core::Buffer;

const MAX_PREVIEW_LINES: usize = 64;
const MAX_DIFF_LINES: usize = 512;
const MAX_EDITS: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

/// Compute a bounded preview of restoring `revision` from `origin`'s current
/// text. Pure with respect to `origin`: never mutates the buffer or history.
pub(super) fn preview(origin: &Buffer, revision: usize, is_current: bool) -> UndoDiffPreview {
    if is_current {
        return UndoDiffPreview {
            revision,
            is_current: true,
            lines: Vec::new(),
            more: 0,
        };
    }
    let Some(target) = origin.history().text_at(origin.text(), revision) else {
        return UndoDiffPreview {
            revision,
            is_current: false,
            lines: Vec::new(),
            more: 0,
        };
    };
    let (lines, more) = diff_lines(origin.text(), &target);
    UndoDiffPreview {
        revision,
        is_current: false,
        lines,
        more,
    }
}

fn content_lines(text: &Rope) -> usize {
    let last = text.len_bytes().checked_sub(1);
    if matches!(last.and_then(|i| text.get_byte(i)), None | Some(b'\n')) {
        text.len_lines().saturating_sub(1)
    } else {
        text.len_lines()
    }
}

fn same_line(a: &Rope, x: usize, b: &Rope, y: usize) -> bool {
    a.get_line(x)
        .zip(b.get_line(y))
        .is_some_and(|(la, lb)| la == lb)
}

fn line_body(text: &Rope, line: usize) -> String {
    let Some(slice) = text.get_line(line) else {
        return String::new();
    };
    let mut end = slice.len_bytes();
    while end > 0 && matches!(slice.get_byte(end.saturating_sub(1)), Some(b'\r' | b'\n')) {
        end = end.saturating_sub(1);
    }
    slice.byte_slice(..end).to_string()
}

fn diff_lines(current: &Rope, target: &Rope) -> (Vec<UndoDiffLine>, usize) {
    let old_total = content_lines(current);
    let new_total = content_lines(target);
    let mut prefix = 0usize;
    while prefix < old_total.min(new_total) && same_line(current, prefix, target, prefix) {
        prefix = prefix.saturating_add(1);
    }
    let mut old_end = old_total;
    let mut new_end = new_total;
    while old_end > prefix
        && new_end > prefix
        && same_line(
            current,
            old_end.saturating_sub(1),
            target,
            new_end.saturating_sub(1),
        )
    {
        old_end = old_end.saturating_sub(1);
        new_end = new_end.saturating_sub(1);
    }
    let old_mid = old_end.saturating_sub(prefix);
    let new_mid = new_end.saturating_sub(prefix);
    if old_mid == 0 && new_mid == 0 {
        return (Vec::new(), 0);
    }
    let ops = if old_mid == 0 {
        Some((prefix..new_end).map(Op::Insert).collect())
    } else if new_mid == 0 {
        Some((prefix..old_end).map(Op::Delete).collect())
    } else if old_mid.saturating_add(new_mid) <= MAX_DIFF_LINES {
        myers(current, target, prefix, old_end, new_end)
    } else {
        None
    };
    match ops {
        Some(ops) => render_ops(current, target, prefix, new_end, new_total, &ops),
        None => fallback_diff(current, target, prefix, old_end, new_end),
    }
}

fn myers(
    current: &Rope,
    target: &Rope,
    prefix: usize,
    old_end: usize,
    new_end: usize,
) -> Option<Vec<Op>> {
    let n = old_end.saturating_sub(prefix);
    let m = new_end.saturating_sub(prefix);
    let max_d = n.saturating_add(m).min(MAX_EDITS);
    let offset = max_d;
    let width = max_d.saturating_mul(2).saturating_add(1);
    let mut v = vec![0usize; width];
    let mut trace = Vec::with_capacity(max_d.saturating_add(1));

    for d in 0..=max_d {
        trace.push(v.clone());
        let lo = offset.saturating_sub(d);
        let hi = offset.saturating_add(d);
        let mut k = lo;
        while k <= hi {
            let take_insert =
                k == lo || (k != hi && v.get(k.saturating_sub(1)) < v.get(k.saturating_add(1)));
            let mut x = if take_insert {
                v.get(k.saturating_add(1)).copied().unwrap_or(0)
            } else {
                v.get(k.saturating_sub(1))
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(1)
            };
            let mut y = x.saturating_add(offset).checked_sub(k)?;
            while x < n
                && y < m
                && same_line(
                    current,
                    prefix.saturating_add(x),
                    target,
                    prefix.saturating_add(y),
                )
            {
                x = x.saturating_add(1);
                y = y.saturating_add(1);
            }
            if let Some(slot) = v.get_mut(k) {
                *slot = x;
            }
            if x >= n && y >= m {
                return Some(backtrack(&trace, offset, prefix, n, m));
            }
            k = k.saturating_add(2);
        }
    }
    None
}

fn backtrack(
    trace: &[Vec<usize>],
    offset: usize,
    prefix: usize,
    mut x: usize,
    mut y: usize,
) -> Vec<Op> {
    let mut ops = Vec::new();
    for (d, prev_v) in trace.iter().enumerate().skip(1).rev() {
        let lo = offset.saturating_sub(d);
        let hi = offset.saturating_add(d);
        let k = x.saturating_add(offset).saturating_sub(y);
        let take_insert = k == lo
            || (k != hi && prev_v.get(k.saturating_sub(1)) < prev_v.get(k.saturating_add(1)));
        let prev_k = if take_insert {
            k.saturating_add(1)
        } else {
            k.saturating_sub(1)
        };
        let prev_x = prev_v.get(prev_k).copied().unwrap_or(0);
        let prev_y = prev_x.saturating_add(offset).saturating_sub(prev_k);
        while x > prev_x && y > prev_y {
            x = x.saturating_sub(1);
            y = y.saturating_sub(1);
            ops.push(Op::Equal(
                prefix.saturating_add(x),
                prefix.saturating_add(y),
            ));
        }
        if x == prev_x {
            ops.push(Op::Insert(prefix.saturating_add(prev_y)));
            y = prev_y;
        } else {
            ops.push(Op::Delete(prefix.saturating_add(prev_x)));
            x = prev_x;
        }
    }
    while x > 0 && y > 0 {
        x = x.saturating_sub(1);
        y = y.saturating_sub(1);
        ops.push(Op::Equal(
            prefix.saturating_add(x),
            prefix.saturating_add(y),
        ));
    }
    ops.reverse();
    ops
}

fn render_ops(
    current: &Rope,
    target: &Rope,
    prefix: usize,
    new_end: usize,
    new_total: usize,
    ops: &[Op],
) -> (Vec<UndoDiffLine>, usize) {
    let mut all = Vec::new();
    if prefix > 0 {
        let ctx = prefix.saturating_sub(1);
        all.push(UndoDiffLine {
            line: ctx.saturating_add(1),
            kind: UndoDiffKind::Context,
            text: line_body(target, ctx),
        });
    }
    for (idx, &op) in ops.iter().enumerate() {
        match op {
            Op::Delete(old_line) => all.push(UndoDiffLine {
                line: old_line.saturating_add(1),
                kind: UndoDiffKind::Removed,
                text: line_body(current, old_line),
            }),
            Op::Insert(new_line) => all.push(UndoDiffLine {
                line: new_line.saturating_add(1),
                kind: UndoDiffKind::Added,
                text: line_body(target, new_line),
            }),
            Op::Equal(_, new_line) => {
                let near_change = idx
                    .checked_sub(1)
                    .and_then(|i| ops.get(i))
                    .is_some_and(|p| !matches!(p, Op::Equal(..)))
                    || ops
                        .get(idx.saturating_add(1))
                        .is_some_and(|n| !matches!(n, Op::Equal(..)));
                if near_change {
                    all.push(UndoDiffLine {
                        line: new_line.saturating_add(1),
                        kind: UndoDiffKind::Context,
                        text: line_body(target, new_line),
                    });
                }
            }
        }
    }
    if new_end < new_total {
        all.push(UndoDiffLine {
            line: new_end.saturating_add(1),
            kind: UndoDiffKind::Context,
            text: line_body(target, new_end),
        });
    }
    let more = all.len().saturating_sub(MAX_PREVIEW_LINES);
    all.truncate(MAX_PREVIEW_LINES);
    (all, more)
}

fn fallback_diff(
    current: &Rope,
    target: &Rope,
    prefix: usize,
    old_end: usize,
    new_end: usize,
) -> (Vec<UndoDiffLine>, usize) {
    let mut out = Vec::new();
    if prefix > 0 {
        let ctx = prefix.saturating_sub(1);
        out.push(UndoDiffLine {
            line: ctx.saturating_add(1),
            kind: UndoDiffKind::Context,
            text: line_body(target, ctx),
        });
    }
    let half = MAX_PREVIEW_LINES.div_euclid(2);
    let del_total = old_end.saturating_sub(prefix);
    let add_total = new_end.saturating_sub(prefix);
    for line in prefix..prefix.saturating_add(del_total.min(half)) {
        out.push(UndoDiffLine {
            line: line.saturating_add(1),
            kind: UndoDiffKind::Removed,
            text: line_body(current, line),
        });
    }
    let add_room = MAX_PREVIEW_LINES.saturating_sub(out.len());
    for line in prefix..prefix.saturating_add(add_total.min(add_room)) {
        out.push(UndoDiffLine {
            line: line.saturating_add(1),
            kind: UndoDiffKind::Added,
            text: line_body(target, line),
        });
    }
    let shown = del_total.min(half).saturating_add(add_total.min(add_room));
    let more = del_total.saturating_add(add_total).saturating_sub(shown);
    (out, more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_a_deleted_line_shows_context_and_addition() {
        let current = Rope::from_str("a\n\nb\n");
        let target = Rope::from_str("a\n\n    }\nb\n");
        let (lines, more) = diff_lines(&current, &target);
        assert_eq!(more, 0);
        assert_eq!(
            lines,
            vec![
                UndoDiffLine {
                    line: 2,
                    kind: UndoDiffKind::Context,
                    text: String::new(),
                },
                UndoDiffLine {
                    line: 3,
                    kind: UndoDiffKind::Added,
                    text: "    }".into(),
                },
                UndoDiffLine {
                    line: 4,
                    kind: UndoDiffKind::Context,
                    text: "b".into(),
                },
            ]
        );
    }

    #[test]
    fn myers_handles_two_hunks_with_unchanged_middle() {
        let current = Rope::from_str("old1\nkeep1\nkeep2\nkeep3\nold2\n");
        let target = Rope::from_str("new1\nkeep1\nkeep2\nkeep3\nnew2\n");
        let (lines, more) = diff_lines(&current, &target);
        assert_eq!(more, 0);
        let kinds: Vec<_> = lines.iter().map(|l| (l.kind, l.text.as_str())).collect();
        assert_eq!(
            kinds,
            vec![
                (UndoDiffKind::Removed, "old1"),
                (UndoDiffKind::Added, "new1"),
                (UndoDiffKind::Context, "keep1"),
                (UndoDiffKind::Context, "keep3"),
                (UndoDiffKind::Removed, "old2"),
                (UndoDiffKind::Added, "new2"),
            ]
        );
    }
}
