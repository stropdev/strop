//! Worker-built working/index hunk lookups. No per-row signs allocation or scan.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::sync::Arc;
use strop_git::{Hunk, Sign};
use strop_kernel::lines::{self, Region};

#[derive(Debug, Clone)]
pub struct HunkSet(Arc<HunkIndex>);
#[derive(Debug)]
struct HunkIndex {
    hunks: Vec<Arc<Hunk>>,
    rows: usize,
    /// 1-based row → (hunk index, sign); every key is in `1..=rows`.
    signs: BTreeMap<usize, (usize, Sign)>,
    additions: BTreeSet<usize>,
    /// Every hunk's change regions in order, when together they describe a
    /// diff (`strop_kernel::lines::coherent`); `None` maps no line.
    regions: Option<Vec<Region>>,
}
impl Default for HunkSet {
    fn default() -> Self {
        Self::empty().clone()
    }
}
impl HunkSet {
    pub(crate) fn empty() -> &'static Self {
        static EMPTY: std::sync::LazyLock<HunkSet> =
            std::sync::LazyLock::new(|| HunkSet::new(Vec::new(), 1));
        &EMPTY
    }

    /// Public fixture construction (the worker path stays
    /// crate-private by design): parsed hunks over a known row count.
    pub fn from_parts(hunks: Vec<Hunk>, rows: usize) -> Self {
        Self::new(hunks, rows)
    }

    /// Index `hunks` over a buffer of `rows` reachable rows
    /// (`last_content_line() + 1`: an empty buffer has one). A deletion at
    /// the end sits one past the last row, so every sign is clamped onto a
    /// row the caret can reach: sign and action share one key.
    pub(crate) fn new(hunks: Vec<Hunk>, rows: usize) -> Self {
        Self::build(hunks, rows, Some)
    }

    /// Index the HEAD → index edge's `hunks` over the buffer's rows. Their
    /// lines are index lines, so each sign and addition lands on the buffer
    /// row the unstaged regions (index → buffer) map it to (#293,
    /// `strop_kernel::lines::new_line`); a staged line an unstaged edit
    /// replaced has no row and no mark.
    pub(crate) fn staged(hunks: Vec<Hunk>, rows: usize, unstaged: &HunkSet) -> Self {
        match unstaged.line_map() {
            Some(map) => Self::build(hunks, rows, |line| lines::new_line(line, map)),
            None => Self::build(hunks, rows, |_| None),
        }
    }

    /// The same staged hunks re-indexed over `unstaged` (a deserialized
    /// set comes back in index rows).
    pub(crate) fn rebased(&self, unstaged: &HunkSet) -> Self {
        let hunks = self.0.hunks.iter().map(|hunk| Hunk::clone(hunk)).collect();
        Self::staged(hunks, self.0.rows, unstaged)
    }

    /// `row` places a 0-based new-side line of these hunks on a 0-based
    /// buffer row, or nowhere.
    fn build(hunks: Vec<Hunk>, rows: usize, row: impl Fn(usize) -> Option<usize>) -> Self {
        debug_assert!(rows >= 1, "a buffer always has a first row");
        let mut signs = BTreeMap::new();
        let mut additions = BTreeSet::new();
        let mut regions = Vec::new();
        for (index, hunk) in hunks.iter().enumerate() {
            let first = regions.len();
            hunk.regions(&mut regions);
            for region in &regions[first..] {
                for (line, sign) in Sign::of_region(region) {
                    if let Some(at) = row(line) {
                        signs
                            .entry(lines::sign_row(at, rows) + 1)
                            .or_insert((index, sign));
                    }
                }
                additions.extend(
                    (region.new..region.new + region.new_len)
                        .filter_map(|line| Some(row(line)? + 1)),
                );
            }
        }
        let coherent = lines::coherent(&regions);
        debug_assert!(coherent, "libgit2 hunks describe a diff: {regions:?}");
        Self(Arc::new(HunkIndex {
            hunks: hunks.into_iter().map(Arc::new).collect(),
            rows,
            signs,
            additions,
            regions: coherent.then_some(regions),
        }))
    }

    /// The change regions from the old side of this diff to the new, when
    /// they describe a diff: what the kernel's line maps walk.
    pub(crate) fn line_map(&self) -> Option<&[Region]> {
        self.0.regions.as_deref()
    }
    /// Allocation identity for frame-preparation stamps: every published set
    /// is a fresh allocation (the previous set is dropped only after the
    /// swap), so equal identities mean the same published hunks.
    pub(crate) fn identity(&self) -> usize {
        Arc::as_ptr(&self.0) as *const () as usize
    }
    /// Sparse changed-line iteration for the scrollbar overview
    /// (0064 §1): one item per signed line, never a full-file scan.
    pub(crate) fn sign_lines(&self) -> impl Iterator<Item = (usize, Sign)> + '_ {
        self.0.signs.iter().map(|(&line, &(_, sign))| (line, sign))
    }

    pub(crate) fn sign(&self, line: usize) -> Option<Sign> {
        self.0.signs.get(&line).map(|(_, sign)| *sign)
    }
    pub(crate) fn addition(&self, line: usize) -> bool {
        self.0.additions.contains(&line)
    }
    pub(crate) fn at_line(&self, line: usize) -> Option<usize> {
        self.0.signs.get(&line).map(|(index, _)| *index)
    }
    /// First reachable changed row of each hunk, without diff context.
    pub(super) fn first_signs(&self) -> impl Iterator<Item = usize> + '_ {
        let mut previous = None;
        self.0
            .signs
            .iter()
            .filter(move |&(_, &(index, _))| previous.replace(index) != Some(index))
            .map(|(&line, _)| line.saturating_sub(1))
    }

    pub(crate) fn next_line(&self, current: usize, forward: bool) -> Option<usize> {
        use std::ops::Bound::{Excluded, Unbounded};
        if forward {
            self.0
                .signs
                .range((Excluded(current), Unbounded))
                .next()
                .map(|(&line, _)| line)
        } else {
            self.0
                .signs
                .range(..current)
                .next_back()
                .map(|(&line, _)| line)
        }
    }
}
impl Deref for HunkSet {
    type Target = [Arc<Hunk>];
    fn deref(&self) -> &Self::Target {
        &self.0.hunks
    }
}
impl Serialize for HunkSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (&self.0.hunks, self.0.rows).serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for HunkSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (hunks, rows) = Deserialize::deserialize(deserializer)?;
        Ok(Self::new(hunks, rows))
    }
}

impl strop_paint::hunks::SignLines for HunkSet {
    fn each(&self, each: &mut dyn FnMut(usize, strop_paint::hunks::Sign)) {
        for (line, sign) in self.sign_lines() {
            each(line, crate::editor::git::paint_sign(sign));
        }
    }
}
