//! Worker-built Git display data. UI clones share immutable text and indexes;
//! replay records source data and reconstructs the same checked projection.
use std::ops::Deref;
use std::sync::Arc;

use ropey::Rope;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use strop_git::{DiffLine, Hunk, LineOrigin};

/// One canonical row projection shared by rendering and source navigation.
pub enum DiffRow<'a> {
    /// Row 0: the file's heading.
    Heading,
    HunkHeader(&'a Hunk),
    Line(&'a DiffLine),
}

#[derive(Debug, Clone)]
pub struct PreparedDiff(Arc<DiffData>);

#[derive(Debug)]
struct DiffData {
    label: String,
    hunks: Vec<Arc<Hunk>>,
    text: Rope,
    starts: Vec<usize>,
    emphasis: Vec<Option<(usize, usize)>>,
    added: usize,
    deleted: usize,
    gutter_width: usize,
}

impl PreparedDiff {
    pub fn new(label: String, hunks: Vec<Hunk>) -> Self {
        let (added, deleted) = hunk_stats(&hunks);
        let text = Rope::from_str(&diff_surface_text(&label, &hunks));
        let mut starts = Vec::with_capacity(hunks.len());
        let mut emphasis = vec![None]; // heading row
        let mut max_lineno = 0;
        for hunk in &hunks {
            starts.push(emphasis.len());
            emphasis.push(None); // hunk header
            let base = emphasis.len();
            emphasis.resize(base.saturating_add(hunk.lines.len()), None);
            if let Some(rows) = emphasis.get_mut(base..) {
                prepare_emphasis(&hunk.lines, rows);
            }
            for line in &hunk.lines {
                max_lineno = max_lineno
                    .max(line.old_lineno.unwrap_or(0))
                    .max(line.new_lineno.unwrap_or(0));
            }
        }
        let digits = usize::try_from(max_lineno.checked_ilog10().unwrap_or(0))
            .unwrap_or(0)
            .saturating_add(1)
            .max(3);
        Self(Arc::new(DiffData {
            label,
            hunks: hunks.into_iter().map(Arc::new).collect(),
            text,
            starts,
            emphasis,
            added,
            deleted,
            gutter_width: digits
                .saturating_mul(2)
                .saturating_add(2)
                .saturating_add(crate::view::geometry::NUMBER_GAP),
        }))
    }

    pub fn label(&self) -> &str {
        &self.0.label
    }
    pub fn text(&self) -> Rope {
        self.0.text.clone()
    }
    pub fn added(&self) -> usize {
        self.0.added
    }
    pub fn deleted(&self) -> usize {
        self.0.deleted
    }
    pub fn gutter_width(&self) -> usize {
        self.0.gutter_width
    }
    pub fn emphasis(&self, row: usize) -> Option<(usize, usize)> {
        self.0.emphasis.get(row).copied().flatten()
    }
    pub fn row(&self, row: usize) -> Option<DiffRow<'_>> {
        if row == 0 {
            return Some(DiffRow::Heading);
        }
        let index = self
            .0
            .starts
            .partition_point(|start| *start <= row)
            .checked_sub(1)?;
        let hunk = self.0.hunks.get(index)?;
        let relative = row.checked_sub(*self.0.starts.get(index)?)?;
        match relative.checked_sub(1) {
            None => Some(DiffRow::HunkHeader(hunk)),
            Some(line) => hunk.lines.get(line).map(DiffRow::Line),
        }
    }
}

impl Deref for PreparedDiff {
    type Target = [Arc<Hunk>];
    fn deref(&self) -> &Self::Target {
        &self.0.hunks
    }
}
impl<'a> IntoIterator for &'a PreparedDiff {
    type Item = &'a Arc<Hunk>;
    type IntoIter = std::slice::Iter<'a, Arc<Hunk>>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl Serialize for PreparedDiff {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (&self.0.label, &self.0.hunks).serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for PreparedDiff {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (label, hunks) = Deserialize::deserialize(deserializer)?;
        Ok(Self::new(label, hunks))
    }
}

/// The index one past the run of `origin` lines starting at `from`.
fn run_end(lines: &[DiffLine], from: usize, origin: LineOrigin) -> usize {
    let run = lines
        .iter()
        .skip(from)
        .take_while(|line| line.origin == origin)
        .count();
    from.saturating_add(run)
}

/// The index of the first line of the run of `origin` lines that ends
/// just before `end`.
fn run_start(lines: &[DiffLine], end: usize, origin: LineOrigin) -> usize {
    let run = lines
        .iter()
        .take(end)
        .rev()
        .take_while(|line| line.origin == origin)
        .count();
    end.saturating_sub(run)
}

// Pair whole deletion/addition runs once, rather than rescanning a run for
// every visible row. Each range belongs to its own side's UTF-8 byte domain.
fn prepare_emphasis(lines: &[DiffLine], output: &mut [Option<(usize, usize)>]) {
    let mut at = 0usize;
    while let Some(line) = lines.get(at) {
        if line.origin != LineOrigin::Deletion {
            at = at.saturating_add(1);
            continue;
        }
        let deleted = at;
        at = run_end(lines, at, LineOrigin::Deletion);
        let added = at;
        at = run_end(lines, at, LineOrigin::Addition);
        let pairs = added.saturating_sub(deleted).min(at.saturating_sub(added));
        for offset in 0..pairs {
            let (old, new) = (deleted.saturating_add(offset), added.saturating_add(offset));
            let (Some(left), Some(right)) = (lines.get(old), lines.get(new)) else {
                continue;
            };
            let (left, right) = (left.text_str(), right.text_str());
            if let Some(slot) = output.get_mut(old) {
                *slot = Some(changed_range(&left, &right));
            }
            if let Some(slot) = output.get_mut(new) {
                *slot = Some(changed_range(&right, &left));
            }
        }
    }
}

/// The changed byte range of one line of a hunk, paired as
/// `prepare_emphasis` pairs whole runs: the n-th deletion of a run with
/// the n-th addition of the run right after it. For the status buffer,
/// which emphasises only the rows on screen.
pub fn line_emphasis(lines: &[DiffLine], at: usize) -> Option<(usize, usize)> {
    let origin = lines.get(at)?.origin;
    let pair = match origin {
        LineOrigin::Context => return None,
        LineOrigin::Deletion => {
            let start = run_start(lines, at, LineOrigin::Deletion);
            let added = run_end(lines, at, LineOrigin::Deletion);
            let pair = added.saturating_add(at.saturating_sub(start));
            lines
                .get(added..=pair)?
                .iter()
                .all(|line| line.origin == LineOrigin::Addition)
                .then_some(pair)?
        }
        LineOrigin::Addition => {
            let start = run_start(lines, at, LineOrigin::Addition);
            let deleted = run_start(lines, start, LineOrigin::Deletion);
            let pair = deleted.saturating_add(at.saturating_sub(start));
            (pair < start).then_some(pair)?
        }
    };
    Some(changed_range(
        &lines.get(at)?.text_str(),
        &lines.get(pair)?.text_str(),
    ))
}

fn changed_range(a: &str, b: &str) -> (usize, usize) {
    let prefix: usize = a
        .chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = a
        .get(prefix..)
        .unwrap_or_default()
        .chars()
        .rev()
        .zip(b.get(prefix..).unwrap_or_default().chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(c, _)| c.len_utf8())
        .sum();
    (prefix, a.len().saturating_sub(suffix))
}

/// Added/deleted counts across hunks.
pub fn hunk_stats(hunks: &[Hunk]) -> (usize, usize) {
    hunks.iter().fold((0, 0), |(a, d), h| {
        let adds = h
            .lines
            .iter()
            .filter(|l| l.origin == LineOrigin::Addition)
            .count();
        let dels = h
            .lines
            .iter()
            .filter(|l| l.origin == LineOrigin::Deletion)
            .count();
        (a.saturating_add(adds), d.saturating_add(dels))
    })
}

/// The buffer text a diff surface shows: the heading row (its label, the
/// file; the `+N -M` beside it is drawn, 0100 §3.8), then per hunk a
/// header row and unprefixed content rows — exactly the rendered
/// layout (0010 §2).
pub fn diff_surface_text(label: &str, hunks: &[Hunk]) -> String {
    let mut text = format!("{label}\n");
    for hunk in hunks {
        text.push_str(&hunk.header());
        text.push('\n');
        for line in &hunk.lines {
            text.push_str(&line.text_str());
            text.push('\n');
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_spans_use_each_sides_unicode_offsets() {
        let lines = vec![
            DiffLine {
                origin: LineOrigin::Deletion,
                old_lineno: Some(4),
                new_lineno: None,
                text: "a界z".into(),
                has_newline: true,
            },
            DiffLine {
                origin: LineOrigin::Addition,
                old_lineno: None,
                new_lineno: Some(4),
                text: "aééz".into(),
                has_newline: true,
            },
        ];
        let mut spans = vec![None; 2];
        prepare_emphasis(&lines, &mut spans);
        assert_eq!(
            &lines[0].text_str()[spans[0].unwrap().0..spans[0].unwrap().1],
            "界"
        );
        assert_eq!(
            &lines[1].text_str()[spans[1].unwrap().0..spans[1].unwrap().1],
            "éé"
        );
    }

    #[test]
    fn one_lines_emphasis_agrees_with_the_whole_hunks() {
        let line = |origin, text: &str| DiffLine {
            origin,
            old_lineno: None,
            new_lineno: None,
            text: text.into(),
            has_newline: true,
        };
        use LineOrigin::{Addition as A, Context as C, Deletion as D};
        let lines = vec![
            line(C, "keep"),
            line(D, "value one"),
            line(D, "value two"),
            line(A, "value 1"),
            line(A, "value 2"),
            line(A, "value 3"),
            line(C, "keep"),
            line(A, "lone"),
            line(D, "gone"),
            line(D, "gone too"),
            line(A, "back"),
        ];
        let mut whole = vec![None; lines.len()];
        prepare_emphasis(&lines, &mut whole);
        for (at, expected) in whole.iter().enumerate() {
            assert_eq!(line_emphasis(&lines, at), *expected, "line {at}");
        }
    }
}
