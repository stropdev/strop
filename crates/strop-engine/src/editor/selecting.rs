//! Several selections (many-selections RFC): what the editor keeps about
//! them beyond the set itself, and the one rule for commands (§1): a
//! command that acts at a cursor runs at each cursor, last first, as one
//! undo step. The cursors' targets are merged first (kernel
//! `selections::merge`), so cursors whose targets meet act once, and every
//! cursor lands where its own run left it, moved by the runs above it
//! (kernel `selections::offsets`, claim `offsets_landing`).

use super::occurrence::OccurrenceState;
use super::Editor;

/// The editor's selection state beyond the set.
#[derive(Debug, Default)]
pub(crate) struct Selecting {
    /// A live `gb`/`gB` session (0049 §7).
    pub(crate) occurrence: Option<OccurrenceState>,
}

/// Run `run` at every cursor (§1). `target` gives the bytes the command at
/// a cursor may edit: every edit `run` makes lies inside them, and it
/// leaves the cursor at or after their start. With one cursor `run` simply
/// runs, so the one-cursor path is the command itself.
pub(crate) fn each_cursor(
    editor: &mut Editor,
    target: impl Fn(&Editor, usize) -> (usize, usize),
    mut run: impl FnMut(&mut Editor),
) {
    if editor.sels().count() == 1 {
        run(editor);
        return;
    }
    let primary = editor.head();
    let targets: Vec<((usize, usize), usize)> = editor
        .all_cursors()
        .into_iter()
        .map(|at| (target(editor, at), at))
        .collect();
    each_merged(editor, targets, primary, |editor, _, _| run(editor));
}

/// Run `run(editor, k, target)` once per merged target (§1): `targets`
/// pairs each target with the cursor it belongs to (`merge_targets`).
pub(crate) fn each_merged(
    editor: &mut Editor,
    targets: Vec<((usize, usize), usize)>,
    primary: usize,
    run: impl FnMut(&mut Editor, usize, (usize, usize)),
) {
    let merged = merge_targets(targets, primary);
    each_target(editor, &merged, run);
}

/// Targets merged (§1), each with the cursor that acts for it.
pub(crate) struct Merged {
    /// Ascending and apart.
    pub(crate) targets: Vec<(usize, usize)>,
    /// The cursor that acts for each target: the first it holds.
    pub(crate) actors: Vec<usize>,
    /// The target that holds the primary.
    pub(crate) held: usize,
}

/// Merge `targets`, each paired with the cursor it belongs to: targets that
/// meet become one (kernel `selections::merge`) and the first cursor of
/// each acts for it. The target of `primary` keeps the primary.
pub(crate) fn merge_targets(mut targets: Vec<((usize, usize), usize)>, primary: usize) -> Merged {
    // sorted by start; the primary leads ties
    targets.sort_by_key(|&((start, _), at)| (start, at != primary));
    let ranges: Vec<(usize, usize)> = targets.iter().map(|&(range, _)| range).collect();
    let held = targets
        .iter()
        .position(|&(_, at)| at == primary)
        .unwrap_or(0);
    let mut merged = vec![(0, 0); ranges.len()];
    let (count, held) = strop_kernel::selections::merge(&ranges, held, &mut merged);
    merged.truncate(count);
    // the cursor that acts for a merged target is the first it holds: the
    // inputs of target k start before target k + 1 does
    let mut actors = Vec::with_capacity(count);
    let mut next = 0;
    for k in 0..count {
        actors.push(targets[next].1);
        while next < targets.len() && merged.get(k + 1).is_none_or(|t| targets[next].0 .0 < t.0) {
            next += 1;
        }
    }
    Merged {
        targets: merged,
        actors,
        held,
    }
}

/// Run `run(editor, k, targets[k])` once per target, last first, as one
/// undo step, with the cursor alone at `actors[k]`; then place every cursor
/// where its run left it, moved by the runs above it, `held` as the
/// primary. Every edit run `k` makes lies inside target `k`, and it leaves
/// its cursor at or after the target's start.
pub(crate) fn each_target(
    editor: &mut Editor,
    merged: &Merged,
    mut run: impl FnMut(&mut Editor, usize, (usize, usize)),
) {
    let Merged {
        targets,
        actors,
        held,
    } = merged;
    let held = *held;
    debug_assert!(targets.len() == actors.len() && held < targets.len().max(1));
    if targets.is_empty() {
        return;
    }
    editor.step(editor.current(), |editor, _step| {
        // runs[k] = (start, end, new_len); landed[k]: past the run's start
        let mut runs = vec![(0, 0, 0); targets.len()];
        let mut landed = vec![0; targets.len()];
        for k in (0..targets.len()).rev() {
            let (start, end) = targets[k];
            editor.sels_mut().collapse_extras();
            editor.sels_mut().collapse_primary(actors[k]);
            let before = editor.buf().len_bytes();
            run(editor, k, targets[k]);
            let after = editor.buf().len_bytes();
            let new_len = (end - start + after).checked_sub(before);
            debug_assert!(
                new_len.is_some() && editor.head() >= start,
                "a run edits inside its target and lands at or after its start"
            );
            runs[k] = (start, end, new_len.unwrap_or(end - start));
            landed[k] = editor.head().saturating_sub(start);
        }
        let mut starts = vec![0; runs.len()];
        strop_kernel::selections::offsets(&runs, &mut starts);
        let heads: Vec<usize> = starts.iter().zip(&landed).map(|(s, p)| s + p).collect();
        editor.sels_mut().collapse_primary(heads[held]);
        editor.sels_mut().set_extras(
            heads
                .iter()
                .enumerate()
                .filter(|&(k, _)| k != held)
                .map(|(_, &at)| at),
        );
    });
}

/// Move every cursor to `to(editor, head)`, keeping which is primary;
/// cursors that meet merge.
pub(crate) fn move_each(editor: &mut Editor, to: impl Fn(&Editor, usize) -> usize) {
    let head = to(editor, editor.head());
    let extras: Vec<usize> = editor
        .extra_selections()
        .iter()
        .map(|selection| to(editor, selection.head))
        .collect();
    editor.set_head(head);
    editor.sels_mut().set_extras(extras);
}

/// A row declared one (§1) typed with several cursors: the other cursors
/// go first, and the message row says so.
pub(crate) fn at_primary(editor: &mut Editor, act: impl FnOnce(&mut Editor)) {
    let several = editor.sels().count();
    if several > 1 {
        editor.sels_mut().collapse_extras();
    }
    let before = editor.world.message.clone();
    act(editor);
    if several > 1 {
        let note = format!("1 of {several} cursors");
        editor.world.message = if editor.world.message == before || editor.world.message.is_empty()
        {
            note
        } else {
            format!("{} · {note}", editor.world.message)
        };
    }
}
