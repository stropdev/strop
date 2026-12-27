//! Readable undo-tree rows (#1049) and relative revision ages (#1067).
//! Pure functions over `History` and a read-only `Rope`; no clock reads
//! and no mutation of the document's live rope (`EDIT-1`).

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{validate, Edit, EditKind, History};
use crate::layout::printable_grapheme;

/// Display cell ceiling for one revision's change summary.
const SUMMARY_MAX_CELLS: usize = 40;
/// Maximum byte window scanned when trimming unchanged prefix/suffix bytes.
const WINDOW_TRIM_LIMIT: usize = 4_096;
/// Maximum bytes copied from a rope slice to build a 40-cell summary.
const SUMMARY_SLICE_BYTES: usize = 256;

/// How far a revision sits from the current position in the undo tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distance {
    Here,
    Undos(usize),
    Redos(usize),
    Side,
}

impl Distance {
    pub fn label(self) -> String {
        match self {
            Self::Here => "here".into(),
            Self::Undos(1) => "1 undo".into(),
            Self::Undos(n) => format!("{n} undos"),
            Self::Redos(1) => "1 redo".into(),
            Self::Redos(n) => format!("{n} redos"),
            Self::Side => "side branch".into(),
        }
    }
}

/// One row of the undo-tree browser (`Space u`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionRow {
    pub index: usize,
    pub parent: usize,
    /// Depth in the tree (root = 0) — the browser indents by it.
    pub depth: usize,
    /// Distance from the current revision, computed purely from the tree.
    pub distance: Distance,
    /// 1-based line number of the first line touched by this revision, in
    /// the text of that revision.
    pub line: usize,
    /// Short description of the change, e.g. `+ "foo"` / `- "bar"`.
    pub summary: String,
    /// Wall-clock unix seconds when this revision was committed, when known.
    pub at: Option<u64>,
    pub is_current: bool,
    /// True when the revision's parent has an earlier child in the tree —
    /// this revision forked off a branch.
    pub branches: bool,
}

/// Relative age of `at` as seen at `now` (both unix seconds).
/// Pure: reads no clock. A future timestamp (clock moved back) shows `"just now"`.
pub fn age(now: u64, at: u64) -> String {
    let Some(elapsed) = now.checked_sub(at) else {
        return "just now".into();
    };
    if elapsed < 60 {
        return "just now".into();
    }
    if elapsed < 3_600 {
        return format!("{} min ago", elapsed.div_euclid(60));
    }
    if elapsed < 86_400 {
        return format!("{} hr ago", elapsed.div_euclid(3_600));
    }
    utc_date(at)
}

/// `YYYY-MM-DD` (UTC) for unix seconds, via Howard Hinnant's civil-date map.
fn utc_date(seconds: u64) -> String {
    let days = i64::try_from(seconds.div_euclid(86_400)).unwrap_or(0);
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era
        .saturating_sub(day_of_era.div_euclid(1_460))
        .saturating_add(day_of_era.div_euclid(36_524))
        .saturating_sub(day_of_era.div_euclid(146_096)))
    .div_euclid(365);
    let day_of_year = day_of_era.saturating_sub(
        year_of_era
            .saturating_mul(365)
            .saturating_add(year_of_era.div_euclid(4))
            .saturating_sub(year_of_era.div_euclid(100)),
    );
    let month_index = day_of_year
        .saturating_mul(5)
        .saturating_add(2)
        .div_euclid(153);
    let day = day_of_year
        .saturating_sub(
            month_index
                .saturating_mul(153)
                .saturating_add(2)
                .div_euclid(5),
        )
        .saturating_add(1);
    let month = if month_index < 10 {
        month_index.saturating_add(3)
    } else {
        month_index.saturating_sub(9)
    };
    let year = year_of_era
        .saturating_add(era.saturating_mul(400))
        .saturating_add(i64::from(month <= 2));
    format!("{year:04}-{month:02}-{day:02}")
}

impl History {
    /// The revision tree, newest-first, for the undo-tree browser.
    /// Walks copy-on-write clones of `text` so line numbers and summaries
    /// reflect each revision's own text without mutating the live buffer.
    pub fn tree_rows(&self, text: &Rope) -> Vec<RevisionRow> {
        let count = self.revisions.len();
        let mut depths = vec![0usize; count];
        for i in 1..count {
            let parent = self.revisions.get(i).map_or(0, |rev| rev.parent);
            let next = depths.get(parent).copied().unwrap_or(0).saturating_add(1);
            if let Some(slot) = depths.get_mut(i) {
                *slot = next;
            }
        }
        let distances = self.distances();
        let states = self.revision_states(text);
        let mut out: Vec<RevisionRow> = (1..count)
            .rev()
            .filter_map(|i| {
                let rev = self.revisions.get(i)?;
                let (line, summary) = match states.as_deref() {
                    Some(states) => match (states.get(rev.parent), states.get(i)) {
                        (Some(before), Some(after)) => {
                            summarize_with_states(before, after, &rev.redo)
                        }
                        _ => (1, summarize_fallback(&rev.redo)),
                    },
                    None => (1, summarize_fallback(&rev.redo)),
                };
                let branches = self
                    .revisions
                    .get(1..i)
                    .is_some_and(|prior| prior.iter().any(|r| r.parent == rev.parent));
                Some(RevisionRow {
                    index: i,
                    parent: rev.parent,
                    depth: depths.get(i).copied().unwrap_or(0),
                    distance: distances.get(i).copied().unwrap_or(Distance::Side),
                    line,
                    summary,
                    at: rev.at,
                    is_current: i == self.current,
                    branches,
                })
            })
            .collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.index));
        out
    }

    /// Reconstruct the text at revision `target` without mutating `self` or
    /// `current`. Uses a copy-on-write clone of `current` (`EDIT-1`).
    pub fn text_at(&self, current: &Rope, target: usize) -> Option<Rope> {
        if target >= self.revisions.len() {
            return None;
        }
        let mut text = current.clone();
        if let Some((undo, _)) = &self.pending {
            if !undo.is_empty() {
                validate::apply(&mut text, undo.iter().rev()).ok()?;
            }
        }
        if target == self.current {
            return Some(text);
        }
        let mut anc_cur = Vec::new();
        let mut at = self.current;
        loop {
            anc_cur.push(at);
            if at == 0 {
                break;
            }
            let parent = self.revisions.get(at)?.parent;
            if parent >= at {
                return None;
            }
            at = parent;
        }
        let mut up_path = Vec::new();
        let mut t = target;
        while !anc_cur.contains(&t) {
            up_path.push(t);
            let parent = self.revisions.get(t)?.parent;
            if parent >= t {
                return None;
            }
            t = parent;
        }
        let fork = t;
        let mut c = self.current;
        while c != fork {
            let rev = self.revisions.get(c)?;
            validate::apply(&mut text, rev.undo.iter().rev()).ok()?;
            c = rev.parent;
        }
        for &r in up_path.iter().rev() {
            let rev = self.revisions.get(r)?;
            validate::apply(&mut text, rev.redo.iter()).ok()?;
        }
        Some(text)
    }

    fn distances(&self) -> Vec<Distance> {
        let mut out = vec![Distance::Side; self.revisions.len()];
        let Some(slot) = out.get_mut(self.current) else {
            return out;
        };
        *slot = Distance::Here;
        let mut at = self.current;
        let mut steps = 0usize;
        while at != 0 {
            let Some(parent) = self.revisions.get(at).map(|rev| rev.parent) else {
                break;
            };
            if parent >= at {
                break;
            }
            steps = steps.saturating_add(1);
            if let Some(slot) = out.get_mut(parent) {
                *slot = Distance::Undos(steps);
            }
            at = parent;
        }
        let mut at = self.current;
        let mut steps = 0usize;
        while let Some(child) = self.revisions.get(at).and_then(|rev| rev.last_child) {
            if child <= at || child >= self.revisions.len() {
                break;
            }
            steps = steps.saturating_add(1);
            if let Some(slot) = out.get_mut(child) {
                *slot = Distance::Redos(steps);
            }
            at = child;
        }
        out
    }

    fn revision_states(&self, current_text: &Rope) -> Option<Vec<Rope>> {
        let mut root = current_text.clone();
        if let Some((undo, _)) = &self.pending {
            if !undo.is_empty() {
                validate::apply(&mut root, undo.iter().rev()).ok()?;
            }
        }
        let mut at = self.current;
        for _ in 0..self.revisions.len() {
            if at == 0 {
                break;
            }
            let rev = self.revisions.get(at)?;
            validate::apply(&mut root, rev.undo.iter().rev()).ok()?;
            at = rev.parent;
        }
        let mut states = Vec::with_capacity(self.revisions.len());
        states.push(root);
        for rev in self.revisions.iter().skip(1) {
            let mut child = states.get(rev.parent)?.clone();
            validate::apply(&mut child, rev.redo.iter()).ok()?;
            states.push(child);
        }
        Some(states)
    }
}

/// Bounding `(start, old_end, new_end)` byte window of a sequence of redo edits.
fn edit_window(redo: &[Edit]) -> Option<(usize, usize, usize)> {
    let first = redo.first()?;
    let mut start = first.at;
    let (mut old_end, mut cur_end) = match first.kind {
        EditKind::Insert => (first.at, first.at.saturating_add(first.text.len())),
        EditKind::Delete => (first.at.saturating_add(first.text.len()), first.at),
    };
    for edit in redo.iter().skip(1) {
        let e_start = edit.at;
        let (e_old_end, e_new_end) = match edit.kind {
            EditKind::Insert => (edit.at, edit.at.saturating_add(edit.text.len())),
            EditKind::Delete => (edit.at.saturating_add(edit.text.len()), edit.at),
        };
        if e_start < start {
            start = e_start;
        }
        if e_old_end > cur_end {
            let extra = e_old_end.saturating_sub(cur_end);
            old_end = old_end.saturating_add(extra);
            cur_end = e_old_end;
        }
        let removed = e_old_end.saturating_sub(e_start);
        let inserted = e_new_end.saturating_sub(e_start);
        cur_end = cur_end.saturating_sub(removed).saturating_add(inserted);
    }
    Some((start, old_end, cur_end))
}

fn summarize_with_states(parent: &Rope, child: &Rope, redo: &[Edit]) -> (usize, String) {
    let Some((start, old_end, cur_end)) = edit_window(redo) else {
        return (1, "(empty)".into());
    };
    let mut old_start = start.min(parent.len_bytes());
    let mut old_end = old_end.min(parent.len_bytes()).max(old_start);
    let mut new_start = start.min(child.len_bytes());
    let mut new_end = cur_end.min(child.len_bytes()).max(new_start);

    // Trim matching leading characters inside the window.
    let mut trimmed = 0usize;
    {
        let mut p_chars = parent.byte_slice(old_start..old_end).chars();
        let mut c_chars = child.byte_slice(new_start..new_end).chars();
        while trimmed < WINDOW_TRIM_LIMIT {
            let (Some(a), Some(b)) = (p_chars.next(), c_chars.next()) else {
                break;
            };
            if a != b {
                break;
            }
            let len = a.len_utf8();
            old_start = old_start.saturating_add(len);
            new_start = new_start.saturating_add(len);
            trimmed = trimmed.saturating_add(len);
        }
    }
    // Trim matching trailing characters when the window is small.
    if old_end.saturating_sub(old_start) <= WINDOW_TRIM_LIMIT
        && new_end.saturating_sub(new_start) <= WINDOW_TRIM_LIMIT
    {
        let p_slice = parent.byte_slice(old_start..old_end);
        let c_slice = child.byte_slice(new_start..new_end);
        let mut p_chars = p_slice.chars_at(p_slice.len_chars());
        let mut c_chars = c_slice.chars_at(c_slice.len_chars());
        while old_end > old_start && new_end > new_start {
            let (Some(a), Some(b)) = (p_chars.prev(), c_chars.prev()) else {
                break;
            };
            if a != b {
                break;
            }
            let len = a.len_utf8();
            old_end = old_end.saturating_sub(len);
            new_end = new_end.saturating_sub(len);
        }
    }
    // Align a pure line-opening insertion (`\nfoo` before an existing `\n`)
    // onto the newly opened line (`foo\n`), so line numbers and summaries match.
    if old_start == old_end && new_end > new_start {
        shift_newline_boundary(child, &mut new_start, &mut new_end);
    } else if new_start == new_end && old_end > old_start {
        shift_newline_boundary(parent, &mut old_start, &mut old_end);
    }

    if new_end > new_start {
        let line = child
            .byte_to_line(new_start.min(child.len_bytes()))
            .saturating_add(1);
        let (snippet, cut) = bounded_slice(child, new_start, new_end);
        (line, format!("+ \"{}\"", clip_summary(&snippet, cut)))
    } else if old_end > old_start {
        let line_byte =
            if parent.get_byte(old_start) == Some(b'\n') && old_end > old_start.saturating_add(1) {
                old_start.saturating_add(1)
            } else {
                old_start
            };
        let line = parent
            .byte_to_line(line_byte.min(parent.len_bytes()))
            .saturating_add(1);
        let (snippet, cut) = bounded_slice(parent, old_start, old_end);
        (line, format!("- \"{}\"", clip_summary(&snippet, cut)))
    } else {
        let line = child
            .byte_to_line(new_start.min(child.len_bytes()))
            .saturating_add(1);
        (line, "(empty)".into())
    }
}

fn shift_newline_boundary(rope: &Rope, start: &mut usize, end: &mut usize) {
    if rope.get_byte(*start) == Some(b'\r')
        && rope.get_byte(start.saturating_add(1)) == Some(b'\n')
        && rope.get_byte(*end) == Some(b'\r')
        && rope.get_byte(end.saturating_add(1)) == Some(b'\n')
    {
        *start = start.saturating_add(2);
        *end = end.saturating_add(2);
    } else if rope.get_byte(*start) == Some(b'\n') && rope.get_byte(*end) == Some(b'\n') {
        *start = start.saturating_add(1);
        *end = end.saturating_add(1);
    }
}

fn bounded_slice(rope: &Rope, start: usize, end: usize) -> (String, bool) {
    let limit = start.saturating_add(SUMMARY_SLICE_BYTES).min(end);
    let mut stop = limit;
    while stop > start && !is_char_boundary(rope, stop) {
        stop = stop.saturating_sub(1);
    }
    (rope.byte_slice(start..stop).to_string(), stop < end)
}

fn is_char_boundary(rope: &Rope, byte: usize) -> bool {
    if byte == 0 || byte == rope.len_bytes() {
        return true;
    }
    byte < rope.len_bytes() && (rope.byte(byte) & 0xC0) != 0x80
}

fn summarize_fallback(redo: &[Edit]) -> String {
    match redo.first() {
        Some(edit) => {
            let sign = match edit.kind {
                EditKind::Insert => "+",
                EditKind::Delete => "-",
            };
            format!("{sign} \"{}\"", clip_summary(&edit.text, false))
        }
        None => "(empty)".into(),
    }
}

fn clip_summary(text: &str, input_truncated: bool) -> String {
    let mut out = String::new();
    let mut width = 0usize;
    let mut cut_at = 0usize;
    let mut overflowed = false;
    for grapheme in text.graphemes(true) {
        let shown = match grapheme {
            "\r\n" | "\n" | "\r" => "↵",
            "\t" => " ",
            other => printable_grapheme(other),
        };
        let cells = UnicodeWidthStr::width(shown);
        if width.saturating_add(cells) > SUMMARY_MAX_CELLS {
            overflowed = true;
            break;
        }
        out.push_str(shown);
        width = width.saturating_add(cells);
        if width <= SUMMARY_MAX_CELLS.saturating_sub(1) {
            cut_at = out.len();
        }
    }
    if overflowed || input_truncated {
        out.truncate(cut_at);
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(at: usize, text: &str, kind: EditKind) -> Edit {
        Edit {
            at,
            text: text.into(),
            kind,
        }
    }

    fn apply_step(h: &mut History, rope: &mut Rope, at_byte: usize, text: &str, time: Option<u64>) {
        let step = h.open_step();
        let redo = edit(at_byte, text, EditKind::Insert);
        h.record(edit(at_byte, text, EditKind::Delete), redo.clone());
        validate::apply(rope, std::iter::once(&redo)).unwrap();
        let _ = h.close_step(step, time);
    }

    #[test]
    fn age_formats_every_bucket_and_clamps_future_times() {
        assert_eq!(age(1_000, 1_000), "just now");
        assert_eq!(age(1_059, 1_000), "just now");
        assert_eq!(age(900, 1_000), "just now");
        assert_eq!(age(0, u64::MAX), "just now");
        assert_eq!(age(1_060, 1_000), "1 min ago");
        assert_eq!(age(1_600, 1_000), "10 min ago");
        assert_eq!(age(4_599, 1_000), "59 min ago");
        assert_eq!(age(4_600, 1_000), "1 hr ago");
        assert_eq!(age(87_399, 1_000), "23 hr ago");
        assert_eq!(age(86_400, 0), "1970-01-01");
        assert_eq!(age(951_782_400 + 86_400, 951_782_400), "2000-02-29");
        assert_eq!(age(1_766_188_800 + 86_400, 1_766_188_800), "2025-12-20");
    }

    #[test]
    fn distance_describes_ancestors_redos_and_side_branches() {
        // Tree: 0 -> 1 -> 2 (side), 1 -> 3 -> 4
        let mut h = History::default();
        let mut rope = Rope::from_str("base\n");
        apply_step(&mut h, &mut rope, 5, "one\n", Some(100));
        apply_step(&mut h, &mut rope, 9, "two\n", Some(200));
        let ops = h.undo_ops().unwrap();
        validate::apply(&mut rope, ops.iter()).unwrap();
        apply_step(&mut h, &mut rope, 9, "three\n", Some(300));
        apply_step(&mut h, &mut rope, 15, "four\n", Some(400));

        // Standing on #4: #4 here, #3 1 undo, #2 side branch, #1 2 undos
        let at4: Vec<_> = h
            .tree_rows(&rope)
            .into_iter()
            .map(|r| (r.index, r.distance, r.distance.label(), r.line, r.at))
            .collect();
        assert_eq!(
            at4,
            vec![
                (4, Distance::Here, "here".into(), 4, Some(400)),
                (3, Distance::Undos(1), "1 undo".into(), 3, Some(300)),
                (2, Distance::Side, "side branch".into(), 3, Some(200)),
                (1, Distance::Undos(2), "2 undos".into(), 2, Some(100)),
            ]
        );

        // Undo twice to #1: #3 is 1 redo, #4 is 2 redos, #2 stays side branch
        for _ in 0..2 {
            let ops = h.undo_ops().unwrap();
            validate::apply(&mut rope, ops.iter()).unwrap();
        }
        let at1: Vec<_> = h
            .tree_rows(&rope)
            .into_iter()
            .map(|r| (r.index, r.distance, r.distance.label()))
            .collect();
        assert_eq!(
            at1,
            vec![
                (4, Distance::Redos(2), "2 redos".into()),
                (3, Distance::Redos(1), "1 redo".into()),
                (2, Distance::Side, "side branch".into()),
                (1, Distance::Here, "here".into()),
            ]
        );

        // Undo to root (0): #1 is 1 redo, #3 is 2 redos, #4 is 3 redos, #2 is side
        let ops = h.undo_ops().unwrap();
        validate::apply(&mut rope, ops.iter()).unwrap();
        let at0: Vec<_> = h
            .tree_rows(&rope)
            .into_iter()
            .map(|r| (r.index, r.distance, r.is_current))
            .collect();
        assert_eq!(
            at0,
            vec![
                (4, Distance::Redos(3), false),
                (3, Distance::Redos(2), false),
                (2, Distance::Side, false),
                (1, Distance::Redos(1), false),
            ]
        );
        // History travel never changed any revision's timestamp
        let times: Vec<_> = h.tree_rows(&rope).into_iter().map(|r| r.at).collect();
        assert_eq!(times, vec![Some(400), Some(300), Some(200), Some(100)]);
    }

    #[test]
    fn text_at_reconstructs_every_revision_without_mutating_history() {
        let mut h = History::default();
        let mut rope = Rope::from_str("base\n");
        apply_step(&mut h, &mut rope, 5, "one\n", Some(10));
        apply_step(&mut h, &mut rope, 9, "two\n", Some(20));
        let ops = h.undo_ops().unwrap();
        validate::apply(&mut rope, ops.iter()).unwrap();
        apply_step(&mut h, &mut rope, 9, "three\n", Some(30));

        assert_eq!(h.text_at(&rope, 0).unwrap().to_string(), "base\n");
        assert_eq!(h.text_at(&rope, 1).unwrap().to_string(), "base\none\n");
        assert_eq!(h.text_at(&rope, 2).unwrap().to_string(), "base\none\ntwo\n");
        assert_eq!(
            h.text_at(&rope, 3).unwrap().to_string(),
            "base\none\nthree\n"
        );
        assert!(h.text_at(&rope, 4).is_none());
        assert_eq!(h.committed_position(), Some(3));
    }

    #[test]
    fn summary_clips_at_40_cells_and_coalesces_typing() {
        let mut h = History::default();
        let mut rope = Rope::from_str("");
        let step = h.open_step();
        for (i, ch) in "hello".chars().enumerate() {
            let s = ch.to_string();
            let redo = edit(i, &s, EditKind::Insert);
            h.record(edit(i, &s, EditKind::Delete), redo.clone());
            validate::apply(&mut rope, std::iter::once(&redo)).unwrap();
        }
        let _ = h.close_step(step, Some(1));
        assert_eq!(h.tree_rows(&rope)[0].summary, "+ \"hello\"");

        // Exactly 40 cells fits without ellipsis; 41 cells clips to 39 + '…'
        let exact = "é".repeat(40);
        let mut h = History::default();
        let mut r = Rope::from_str("");
        apply_step(&mut h, &mut r, 0, &exact, None);
        assert_eq!(h.tree_rows(&r)[0].summary, format!("+ \"{exact}\""));

        let over = "é".repeat(41);
        let mut h = History::default();
        let mut r = Rope::from_str("");
        apply_step(&mut h, &mut r, 0, &over, None);
        assert_eq!(
            h.tree_rows(&r)[0].summary,
            format!("+ \"{}…\"", "é".repeat(39))
        );

        // Wide glyphs clip cleanly on grapheme boundaries within 40 cells
        let wide = "界".repeat(21);
        let mut h = History::default();
        let mut r = Rope::from_str("");
        apply_step(&mut h, &mut r, 0, &wide, None);
        assert_eq!(
            h.tree_rows(&r)[0].summary,
            format!("+ \"{}…\"", "界".repeat(19))
        );
    }

    #[test]
    fn serialized_history_without_at_loads_with_none_and_snapshot_preserves_at() {
        let mut h = History::default();
        let mut rope = Rope::from_str("a\n");
        apply_step(&mut h, &mut rope, 2, "b\n", Some(1_700_000_000));
        let snap = h.snapshot(10, 1024);
        assert_eq!(snap.tree_rows(&rope)[0].at, Some(1_700_000_000));

        // Strip `at` fields to simulate an older session file
        let mut value = serde_json::to_value(&snap).unwrap();
        for rev in value["revisions"].as_array_mut().unwrap() {
            rev.as_object_mut().unwrap().remove("at");
        }
        let legacy: History = serde_json::from_value(value).unwrap();
        legacy.validate_for(&rope).unwrap();
        assert_eq!(legacy.tree_rows(&rope)[0].at, None);
    }

    #[test]
    fn clock_moving_backwards_never_changes_tree_order() {
        let mut h = History::default();
        let mut rope = Rope::from_str("");
        apply_step(&mut h, &mut rope, 0, "first\n", Some(2_000));
        apply_step(&mut h, &mut rope, 6, "second\n", Some(1_000));
        let rows = h.tree_rows(&rope);
        assert_eq!(rows[0].index, 2);
        assert_eq!(rows[0].at, Some(1_000));
        assert_eq!(rows[1].index, 1);
        assert_eq!(rows[1].at, Some(2_000));
        assert_eq!(age(1_500, rows[1].at.unwrap()), "just now");
    }
}
