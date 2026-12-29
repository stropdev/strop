//! The status buffer's text and its typed row model, built together so
//! they can not disagree: line `n` of the buffer is `rows[n]`. Pure —
//! no editor, no git handle.

use strop_git::conflict::{side_label, Operation};
use strop_git::{
    DiffLine, FileDelta, Hunk, LineOrigin, LineStat, Section, StatusEntry, WorkingTree,
};

/// What one buffer line is. Indices point into the view's tree and
/// deltas; rendering and the key verbs both read rows, never the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusRow {
    Head,
    Tracking,
    Blank,
    /// "Nothing to commit" on a clean tree.
    Clean,
    Section(Section),
    /// `tree.entries[n]`.
    File(usize),
    /// An expanded file with no line diff to show (binary, mode-only).
    Note(usize),
    HunkHeader {
        entry: usize,
        hunk: usize,
    },
    Line {
        entry: usize,
        hunk: usize,
        line: usize,
    },
}

impl StatusRow {
    /// The entry this row belongs to, for file and diff rows.
    pub fn entry(self) -> Option<usize> {
        match self {
            StatusRow::File(entry)
            | StatusRow::Note(entry)
            | StatusRow::HunkHeader { entry, .. }
            | StatusRow::Line { entry, .. } => Some(entry),
            StatusRow::Head
            | StatusRow::Tracking
            | StatusRow::Blank
            | StatusRow::Clean
            | StatusRow::Section(_) => None,
        }
    }

    /// The hunk this row is part of, as `(entry, hunk)`.
    pub fn hunk(self) -> Option<(usize, usize)> {
        match self {
            StatusRow::HunkHeader { entry, hunk } | StatusRow::Line { entry, hunk, .. } => {
                Some((entry, hunk))
            }
            StatusRow::Head
            | StatusRow::Tracking
            | StatusRow::Blank
            | StatusRow::Clean
            | StatusRow::Section(_)
            | StatusRow::File(_)
            | StatusRow::Note(_) => None,
        }
    }
}

/// A status surface's payload: the last snapshot, which files the user
/// expanded, and the row model of the text currently in the buffer.
#[derive(Debug, Clone, Default)]
pub struct StatusView {
    pub tree: WorkingTree,
    /// Diffs of the expanded entries, as of `tree`.
    pub deltas: Vec<(StatusEntry, FileDelta)>,
    /// Lines added and removed per entry, `stats[n]` for
    /// `tree.entries[n]` (0100 §7). They land just after their snapshot,
    /// and are empty until then.
    pub stats: Vec<Option<LineStat>>,
    /// What `=` opened; carried into every refresh.
    pub expanded: Vec<StatusEntry>,
    pub rows: Vec<StatusRow>,
    /// One width across all expanded hunks, measured with the snapshot.
    rail: StatusRail,
    /// False until the first snapshot lands (the buffer says "loading").
    pub loaded: bool,
}

/// Old and new numbers inserted between the list gutter and the real
/// patch prefix. A missing side still occupies its column.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct StatusRail {
    pub digits: usize,
}

impl StatusRail {
    pub fn measured(largest: usize) -> Self {
        let digits = usize::try_from(largest.checked_ilog10().unwrap_or(0))
            .unwrap_or(0)
            .saturating_add(1)
            .max(3);
        Self { digits }
    }

    /// Drop both columns before the sign and 60 code cells stop fitting.
    pub fn fit(self, available: usize) -> Self {
        if available.saturating_sub(self.width()) > 60 {
            self
        } else {
            Self::default()
        }
    }

    pub fn width(self) -> usize {
        if self.digits == 0 {
            return 0;
        }
        self.digits.saturating_add(1).saturating_mul(2)
    }
}

impl StatusView {
    /// `available` excludes the list gutter and scrollbar. Drop both
    /// columns together before the sign and 60 code cells stop fitting.
    pub fn rail(&self, line: usize, available: usize) -> StatusRail {
        if matches!(self.row(line), Some(StatusRow::Line { .. })) {
            self.rail.fit(available)
        } else {
            StatusRail::default()
        }
    }

    pub fn row(&self, line: usize) -> Option<StatusRow> {
        self.rows.get(line).copied()
    }

    pub fn entry(&self, index: usize) -> Option<&StatusEntry> {
        self.tree.entries.get(index)
    }

    /// `+N -M` of entry `index`: none for a conflict, an untracked
    /// directory, or a file that moved under the read.
    pub fn stat(&self, index: usize) -> Option<LineStat> {
        self.stats.get(index).copied().flatten()
    }

    /// Replaces the line counts on a marked file, not part of the path
    /// in the underlying buffer (search, yank and open still see the name).
    pub fn conflict_fact(&self, index: usize) -> Option<String> {
        match self.entry(index)?.conflict_count {
            0 => None,
            1 => Some("1 conflict".into()),
            count => Some(format!("{count} conflicts")),
        }
    }

    pub fn delta(&self, entry: &StatusEntry) -> Option<&FileDelta> {
        self.deltas
            .iter()
            .find(|(owner, _)| owner == entry)
            .map(|(_, delta)| delta)
    }

    pub fn hunk(&self, entry: usize, hunk: usize) -> Option<&Hunk> {
        match self.delta(self.entry(entry)?)? {
            FileDelta::Hunks(hunks) => hunks.get(hunk),
            FileDelta::Binary => None,
        }
    }

    pub fn diff_line(&self, entry: usize, hunk: usize, line: usize) -> Option<&DiffLine> {
        self.hunk(entry, hunk)?.lines.get(line)
    }

    /// The changed byte range of a diff line's text against the line it
    /// pairs with, as the diff view emphasises it.
    pub fn emphasis(&self, entry: usize, hunk: usize, line: usize) -> Option<(usize, usize)> {
        crate::view::git::diff::line_emphasis(&self.hunk(entry, hunk)?.lines, line)
    }

    /// How many entries a section holds (its heading's count).
    pub fn count(&self, section: Section) -> usize {
        self.tree.section(section).count()
    }

    /// The first line showing `row`.
    pub fn line_of(&self, row: StatusRow) -> Option<usize> {
        self.rows.iter().position(|candidate| *candidate == row)
    }

    /// Install a snapshot: returns the buffer text for it. Expansions
    /// whose entry left the tree are dropped.
    pub fn install(&mut self, tree: WorkingTree, deltas: Vec<(StatusEntry, FileDelta)>) -> String {
        self.expanded.retain_mut(|entry| {
            let Some(current) = tree.entries.iter().find(|row| row.same_row(entry)) else {
                return false;
            };
            entry.clone_from(current);
            true
        });
        if self.tree != tree {
            // counts belong to the snapshot they were taken of
            self.stats.clear();
        }
        self.tree = tree;
        self.deltas = deltas;
        self.loaded = true;
        let (text, rows, rail) = build(&self.tree, &self.deltas);
        self.rail = rail;
        self.rows = rows;
        text
    }
}

fn origin_prefix(origin: LineOrigin) -> char {
    match origin {
        LineOrigin::Addition => '+',
        LineOrigin::Deletion => '-',
        LineOrigin::Context => ' ',
    }
}

fn head_line(tree: &WorkingTree) -> String {
    let Some(progress) = &tree.in_progress else {
        return format!("Head: {}", tree.head.as_deref().unwrap_or("(no branch)"));
    };
    let ours = side_label(&progress.ours);
    let theirs = side_label(&progress.theirs);
    let mut line = match progress.operation {
        Operation::Merge => format!("Merging {theirs} into {ours}"),
        Operation::Rebase => format!("Rebasing {theirs} onto {ours}"),
        Operation::CherryPick => format!("Cherry-picking {theirs} onto {ours}"),
        Operation::Revert => format!("Reverting {theirs} on {ours}"),
    };
    match tree.section(Section::Conflicts).count() {
        0 => {}
        1 => line.push_str(" · 1 file to resolve"),
        files => line.push_str(&format!(" · {files} files to resolve")),
    }
    line
}

/// The buffer text, one row per line and the rail measured over both sides.
fn build(
    tree: &WorkingTree,
    deltas: &[(StatusEntry, FileDelta)],
) -> (String, Vec<StatusRow>, StatusRail) {
    let mut largest = 0;
    let mut text = String::new();
    let mut rows = Vec::new();
    let mut push = |line: &str, row: StatusRow| {
        text.push_str(line);
        text.push('\n');
        rows.push(row);
    };
    push(&head_line(tree), StatusRow::Head);
    if let Some(tracking) = &tree.tracking {
        let mut line = format!("Upstream: {}", tracking.upstream);
        if tracking.ahead > 0 {
            line.push_str(&format!(", ahead {}", tracking.ahead));
        }
        if tracking.behind > 0 {
            line.push_str(&format!(", behind {}", tracking.behind));
        }
        push(&line, StatusRow::Tracking);
    }
    if tree.entries.is_empty() && tree.in_progress.is_none() {
        push("", StatusRow::Blank);
        push("Nothing to commit, working tree clean", StatusRow::Clean);
    }
    for section in Section::ALL {
        let members: Vec<(usize, &StatusEntry)> = tree
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.section == section)
            .collect();
        if members.is_empty() {
            continue;
        }
        push("", StatusRow::Blank);
        push(section.title(), StatusRow::Section(section));
        for (index, entry) in members {
            push(
                &format!(
                    "{} {}",
                    entry.change.letter(),
                    strop_core::workspace::directory::display_path(&entry.rel)
                ),
                StatusRow::File(index),
            );
            let Some((_, delta)) = deltas.iter().find(|(owner, _)| owner == entry) else {
                continue;
            };
            match delta {
                FileDelta::Binary => push("  binary file", StatusRow::Note(index)),
                FileDelta::Hunks(hunks) if hunks.is_empty() => {
                    push("  no line changes", StatusRow::Note(index))
                }
                FileDelta::Hunks(hunks) => {
                    for (at, hunk) in hunks.iter().enumerate() {
                        push(
                            &hunk.header(),
                            StatusRow::HunkHeader {
                                entry: index,
                                hunk: at,
                            },
                        );
                        for (line_at, line) in hunk.lines.iter().enumerate() {
                            largest = largest
                                .max(line.old_lineno.unwrap_or(0))
                                .max(line.new_lineno.unwrap_or(0));
                            push(
                                &format!("{}{}", origin_prefix(line.origin), line.text_str()),
                                StatusRow::Line {
                                    entry: index,
                                    hunk: at,
                                    line: line_at,
                                },
                            );
                        }
                    }
                }
            }
        }
    }
    (text, rows, StatusRail::measured(largest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_git::conflict::InProgress;
    use strop_git::{Change, Tracking};

    fn entry(section: Section, change: Change, rel: &str) -> StatusEntry {
        StatusEntry {
            section,
            change,
            rel: rel.into(),
            marker_line: None,
            conflict_count: 0,
        }
    }

    #[test]
    fn clean_tree_says_so() {
        let tree = WorkingTree {
            head: Some("main".into()),
            ..Default::default()
        };
        let (text, rows, _) = build(&tree, &[]);
        assert_eq!(
            text,
            "Head: main\n\nNothing to commit, working tree clean\n"
        );
        assert_eq!(
            rows,
            vec![StatusRow::Head, StatusRow::Blank, StatusRow::Clean]
        );
    }

    #[test]
    fn operation_head_counts_unmerged_files_not_blocks_until_staged() {
        for (operation, source, words) in [
            (Operation::Merge, "voided", "Merging voided into main"),
            (Operation::Rebase, "topic", "Rebasing topic onto main"),
            (
                Operation::CherryPick,
                "a1b2c3d",
                "Cherry-picking a1b2c3d onto main",
            ),
            (Operation::Revert, "a1b2c3d", "Reverting a1b2c3d on main"),
        ] {
            let mut marked = entry(Section::Conflicts, Change::Conflicted, "a");
            marked.marker_line = Some(3);
            marked.conflict_count = 3;
            let mut tree = WorkingTree {
                head: Some("deadbee".into()),
                in_progress: Some(InProgress {
                    operation,
                    ours: "main".into(),
                    theirs: source.into(),
                }),
                entries: vec![marked, entry(Section::Conflicts, Change::Conflicted, "b")],
                ..Default::default()
            };
            let mut view = StatusView::default();
            let text = view.install(tree.clone(), vec![]);
            assert_eq!(
                text,
                format!("{words} · 2 files to resolve\n\nConflicts\nU a\nU b\n")
            );
            assert_eq!(view.row(0), Some(StatusRow::Head));
            assert_eq!(view.conflict_fact(0).as_deref(), Some("3 conflicts"));
            tree.entries[1] = entry(Section::Staged, Change::Modified, "b");
            let text = view.install(tree.clone(), vec![]);
            assert!(text.starts_with(&format!("{words} · 1 file to resolve\n")));
            tree.entries.clear();
            let text = view.install(tree, vec![]);
            assert_eq!(text, format!("{words}\n"));
            assert_eq!(view.rows, [StatusRow::Head]);
        }
    }

    #[test]
    fn unsafe_labels_cannot_inject_a_status_row_or_terminal_controls() {
        for label in [
            "", "a\nb", "\x1b[2J", "\u{2028}", "\u{202e}", "\u{2066}", "\u{2069}",
        ] {
            let tree = WorkingTree {
                in_progress: Some(InProgress {
                    operation: Operation::Merge,
                    ours: label.into(),
                    theirs: label.into(),
                }),
                ..Default::default()
            };
            let (text, rows, _) = build(&tree, &[]);
            assert_eq!(text, "Merging (unknown) into (unknown)\n");
            assert_eq!(rows, [StatusRow::Head]);
        }
    }

    #[test]
    fn sections_come_in_order_with_inline_hunks() {
        let unstaged = entry(Section::Unstaged, Change::Modified, "src/lib.rs");
        let tree = WorkingTree {
            head: Some("main".into()),
            in_progress: None,
            tracking: Some(Tracking {
                upstream: "origin/main".into(),
                ahead: 2,
                behind: 0,
            }),
            entries: vec![
                entry(Section::Untracked, Change::Untracked, "notes.txt"),
                unstaged.clone(),
                entry(Section::Staged, Change::Added, "new.rs"),
            ],
        };
        let line = |origin, text: &str| DiffLine {
            origin,
            old_lineno: None,
            new_lineno: None,
            text: text.as_bytes().to_vec(),
            has_newline: true,
        };
        let hunk = Hunk::build(
            1,
            1,
            1,
            2,
            vec![
                line(LineOrigin::Context, "fn a() {}"),
                line(LineOrigin::Addition, "fn b() {}"),
            ],
        );
        let (text, rows, _) = build(&tree, &[(unstaged, FileDelta::Hunks(vec![hunk]))]);
        assert_eq!(
            text,
            "Head: main\n\
             Upstream: origin/main, ahead 2\n\
             \n\
             Staged\n\
             A new.rs\n\
             \n\
             Unstaged\n\
             M src/lib.rs\n\
             @@ -1,1 +1,2 @@\n \
             fn a() {}\n\
             +fn b() {}\n\
             \n\
             Untracked\n\
             ? notes.txt\n"
        );
        assert_eq!(rows.len(), text.lines().count());
        assert_eq!(rows[4], StatusRow::File(2));
        assert_eq!(rows[8], StatusRow::HunkHeader { entry: 1, hunk: 0 });
        assert_eq!(
            rows[10],
            StatusRow::Line {
                entry: 1,
                hunk: 0,
                line: 1
            }
        );
    }
}
