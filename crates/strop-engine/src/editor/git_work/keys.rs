//! The status buffer's own keys (0096 §2.1), fugitive's: `s` `S` `u` `-`
//! `=` `X` `cc` `ca` `enter` `]c` `[c`. Each acts on the row under the
//! cursor — a file, a hunk, or a whole section from its heading.
//!
//! Pure: a key, the view and the cursor line decide an [`Action`] as
//! data; the editor carries it out. No decision here touches git.

use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::Arc;

use strop_core::frontend_input::Key;
use strop_git::{Change, Hunk, Section, StatusEntry};

use super::{StatusRow, StatusView};
use crate::editor::git_memory::MutationOp;

#[cfg(test)]
mod tests;

/// A two-key sequence waiting for its second key.
pub(super) enum Step {
    /// `c` pressed: `c` commits, `a` amends.
    Commit,
    /// Only the next `s` on this file row can stage its markers.
    StageMarked { rel: PathBuf, prompt: String },
    /// `X` pressed: `y` runs the discard.
    Discard { rel: PathBuf, op: MutationOp },
}

/// What a key in the status buffer comes to.
pub(super) enum Action {
    /// Not a status key: the shared readonly path takes it (motions,
    /// search, yank, `q`).
    Pass,
    /// Nothing to do, and why.
    Say(String),
    /// Queue an index or working-tree mutation.
    Mutate {
        rel: PathBuf,
        op: MutationOp,
    },
    /// Ask first; `y` then runs the step.
    Ask {
        prompt: String,
        step: Step,
    },
    /// `c` or a guarded `s`: wait for the second key.
    Await(Step),
    Commit {
        amend: bool,
    },
    /// `=`: show or hide this entry's diff.
    ToggleDiff(StatusEntry),
    /// `enter`: open the entry, at this 1-based line when known.
    Open {
        entry: StatusEntry,
        line: Option<usize>,
    },
}

/// What the cursor row stands for.
enum Target {
    /// A file row, or every file under a section heading.
    Files(Vec<StatusEntry>),
    Hunk {
        entry: StatusEntry,
        hunk: Arc<Hunk>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    Stage,
    Unstage,
    Toggle,
}

const CONFIRM: &str = "y confirms, any other key cancels";
const UNSTAGED_ONLY: &str = "discard works on unstaged changes — u unstages first";
const NOTHING_HERE: &str = "no file or hunk here";

fn say(text: &str) -> Action {
    Action::Say(text.into())
}

fn name(entry: &StatusEntry) -> String {
    strop_core::workspace::directory::display_path(&entry.rel)
}

fn target(view: &StatusView, line: usize) -> Option<Target> {
    match view.row(line)? {
        StatusRow::Section(section) => {
            Some(Target::Files(view.tree.section(section).cloned().collect()))
        }
        StatusRow::File(index) | StatusRow::Note(index) => {
            Some(Target::Files(vec![view.entry(index)?.clone()]))
        }
        row => {
            let (entry, hunk) = row.hunk()?;
            Some(Target::Hunk {
                entry: view.entry(entry)?.clone(),
                hunk: Arc::new(view.hunk(entry, hunk)?.clone()),
            })
        }
    }
}

pub(super) enum Rows {
    Cursor(usize),
    Selection(RangeInclusive<usize>),
}

/// One key in the status buffer. A selection never spends or grants a
/// single-file override, even when it happens to contain only one row.
pub(super) fn decide(view: &StatusView, rows: Rows, key: Key, pending: Option<Step>) -> Action {
    let line = match rows {
        Rows::Cursor(line) => line,
        Rows::Selection(lines) => {
            return if key == Key::Char('s') {
                stage_rows(view, lines)
            } else {
                Action::Pass
            };
        }
    };
    let mut confirmed = None;
    match pending {
        Some(Step::Discard { rel, op }) => {
            return if key == Key::Char('y') {
                Action::Mutate { rel, op }
            } else {
                say("discard cancelled")
            };
        }
        Some(Step::Commit) => match key {
            Key::Char('c') => {
                return match view.tree.require_resolved() {
                    Ok(()) => Action::Commit { amend: false },
                    Err(error) => Action::Say(error.to_string()),
                }
            }
            Key::Char('a') => return Action::Commit { amend: true },
            _ => {}
        },
        Some(Step::StageMarked { rel, .. }) => confirmed = Some(rel),
        None => {}
    }
    match key {
        Key::Char('s') => stage(view, line, Move::Stage, confirmed),
        Key::Char('S') => stage_rows(view, 0..=view.rows.len().saturating_sub(1)),
        Key::Char('u') => stage(view, line, Move::Unstage, None),
        Key::Char('-') => stage(view, line, Move::Toggle, None),
        Key::Char('X') => discard(view, line),
        Key::Char('c') => Action::Await(Step::Commit),
        Key::Char('=') => match view
            .row(line)
            .and_then(StatusRow::entry)
            .and_then(|index| view.entry(index))
        {
            Some(entry) if entry.is_directory() => {
                say("a directory has no diff — enter browses it")
            }
            Some(entry) => Action::ToggleDiff(entry.clone()),
            None => say("no file here"),
        },
        Key::Enter => open(view, line),
        _ => Action::Pass,
    }
}

/// Work from file rows in display order, not Git's path order. Crossing a
/// heading doesn't select its entire section or duplicate expanded files.
fn stage_rows(view: &StatusView, lines: RangeInclusive<usize>) -> Action {
    let entries = lines
        .filter_map(|line| {
            let StatusRow::File(index) = view.row(line)? else {
                return None;
            };
            view.entry(index).cloned()
        })
        .collect();
    stage_files(entries, StageKey::Batch)
}

enum StageKey {
    /// Lowercase `s` on a file row, with any immediately preceding refusal.
    File(Option<PathBuf>),
    /// Section, Visual, stage all and toggle: never override.
    Batch,
}

fn stage_files(mut entries: Vec<StatusEntry>, key: StageKey) -> Action {
    if entries.is_empty() {
        return say(NOTHING_HERE);
    }
    debug_assert!(matches!(key, StageKey::Batch) || entries.len() == 1);
    let mut refused = None;
    entries.retain(|entry| {
        if entry.section == Section::Staged {
            return false;
        }
        let Some(line) = entry.marker_line else {
            return true;
        };
        if matches!(&key, StageKey::File(Some(rel)) if *rel == entry.rel) {
            return true;
        }
        refused.get_or_insert_with(|| {
            let prompt = format!(
                "{} still has a conflict at line {line}, so it is not staged",
                name(entry)
            );
            (entry.rel.clone(), prompt)
        });
        false
    });
    let skipped = match refused {
        Some((rel, prompt)) if matches!(key, StageKey::File(_)) => {
            return Action::Await(Step::StageMarked { rel, prompt });
        }
        Some((_, prompt)) => Some(prompt),
        None => None,
    };
    match entries.first() {
        Some(first) => Action::Mutate {
            rel: first.rel.clone(),
            op: MutationOp::StageFiles { entries, skipped },
        },
        None => skipped.map_or_else(|| say("already staged"), Action::Say),
    }
}

/// `s` / `u` / `-`.
fn stage(view: &StatusView, line: usize, wanted: Move, confirmed: Option<PathBuf>) -> Action {
    let Some(target) = target(view, line) else {
        return say(NOTHING_HERE);
    };
    let to_index = |staged: bool| match wanted {
        Move::Stage => true,
        Move::Unstage => false,
        Move::Toggle => !staged,
    };
    let refusal = |stage: bool| {
        say(if stage {
            "already staged"
        } else {
            "not staged"
        })
    };
    match target {
        Target::Files(entries) => {
            let staged = entries.iter().all(|entry| entry.section == Section::Staged);
            if to_index(staged) {
                let key = if wanted == Move::Stage
                    && matches!(view.row(line), Some(StatusRow::File(_)))
                {
                    StageKey::File(confirmed)
                } else {
                    StageKey::Batch
                };
                return stage_files(entries, key);
            }
            if !staged {
                return refusal(false);
            }
            let Some(first) = entries.first() else {
                return say(NOTHING_HERE);
            };
            Action::Mutate {
                rel: first.rel.clone(),
                op: MutationOp::UnstageFiles { entries },
            }
        }
        Target::Hunk { entry, hunk } => {
            let staged = entry.section == Section::Staged;
            let stage = to_index(staged);
            if stage == staged {
                refusal(stage)
            } else if entry.section == Section::Conflicts {
                say("resolve the conflict, then stage the file")
            } else if entry.section == Section::Untracked {
                // an untracked file is one all-new hunk: staging it is
                // adding the file, which keeps its mode
                stage_files(vec![entry], StageKey::Batch)
            } else {
                Action::Mutate {
                    rel: entry.rel,
                    op: if stage {
                        MutationOp::Stage { hunk }
                    } else {
                        MutationOp::Unstage { hunk }
                    },
                }
            }
        }
    }
}

/// `X`: arm a discard. Only unstaged work and untracked paths — a
/// staged or conflicted row says to unstage first.
fn discard(view: &StatusView, line: usize) -> Action {
    let Some(target) = target(view, line) else {
        return say(NOTHING_HERE);
    };
    let (prompt, rel, op) = match target {
        Target::Files(entries) => {
            if entries
                .iter()
                .any(|entry| matches!(entry.section, Section::Staged | Section::Conflicts))
            {
                return say(UNSTAGED_ONLY);
            }
            let prompt = match entries.as_slice() {
                [] => return say("nothing to discard"),
                [entry] if entry.section == Section::Untracked => {
                    format!("delete untracked {}?", name(entry))
                }
                [entry] => format!("discard changes to {}?", name(entry)),
                entries if entries[0].section == Section::Untracked => {
                    format!("delete {} untracked paths?", entries.len())
                }
                entries => format!("discard changes to {} files?", entries.len()),
            };
            let rel = entries[0].rel.clone();
            (prompt, rel, MutationOp::DiscardFiles { entries })
        }
        Target::Hunk { entry, hunk } => match entry.section {
            Section::Unstaged => (
                format!("discard this hunk of {}?", name(&entry)),
                entry.rel,
                MutationOp::DiscardHunk { hunk },
            ),
            Section::Untracked => (
                format!("delete untracked {}?", name(&entry)),
                entry.rel.clone(),
                MutationOp::DiscardFiles {
                    entries: vec![entry],
                },
            ),
            Section::Staged | Section::Conflicts => return say(UNSTAGED_ONLY),
        },
    };
    Action::Ask {
        prompt: format!("{prompt} {CONFIRM}"),
        step: Step::Discard { rel, op },
    }
}

/// `enter`: the file — at the diff row's line when there is one.
fn open(view: &StatusView, line: usize) -> Action {
    let Some(row) = view.row(line) else {
        return say("no file here");
    };
    let Some(entry) = row.entry().and_then(|index| view.entry(index)) else {
        return say("no file here");
    };
    if entry.change == Change::Deleted {
        return Action::Say(format!("{} is deleted", name(entry)));
    }
    let line = match row {
        StatusRow::HunkHeader { entry, hunk } => view.hunk(entry, hunk).map(|hunk| hunk.new_start),
        StatusRow::Line { entry, hunk, line } => view
            .diff_line(entry, hunk, line)
            .and_then(|line| line.new_lineno.or(line.old_lineno)),
        _ => None,
    };
    Action::Open {
        entry: entry.clone(),
        line,
    }
}

/// A count may run past the end: land on the last stop reached, then
/// report the boundary. Never iterate a (possibly saturated) count alone.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Movement {
    pub target: Option<usize>,
    pub boundary: Option<&'static str>,
}

fn step<T>(
    rows: &[T],
    line: usize,
    forward: bool,
    count: usize,
    stop: impl Fn(&T) -> bool,
    boundary: &'static str,
) -> Movement {
    let visit = |(index, row): (usize, &T)| stop(row).then_some(index);
    let mut target = None;
    let mut reached = 0usize;
    let land = |index| {
        target = Some(index);
        reached = reached.saturating_add(1);
    };
    let rows = rows.iter().enumerate();
    if forward {
        rows.skip(line.saturating_add(1))
            .filter_map(visit)
            .take(count)
            .for_each(land);
    } else {
        rows.take(line)
            .rev()
            .filter_map(visit)
            .take(count)
            .for_each(land);
    }
    Movement {
        target,
        boundary: (reached < count).then_some(boundary),
    }
}

/// Git status falls back to file rows only when no diff is expanded.
pub(super) fn status_step(view: &StatusView, line: usize, forward: bool, count: usize) -> Movement {
    let header = |row: &StatusRow| matches!(row, StatusRow::HunkHeader { .. });
    if view.rows.iter().any(header) {
        step(&view.rows, line, forward, count, header, "no more hunks")
    } else {
        step(
            &view.rows,
            line,
            forward,
            count,
            |row| matches!(row, StatusRow::File(_)),
            "no more files",
        )
    }
}

pub(super) fn review_step(
    rows: &[crate::editor::ReviewRow],
    line: usize,
    forward: bool,
    count: usize,
) -> Movement {
    step(
        rows,
        line,
        forward,
        count,
        |row| matches!(row, crate::editor::ReviewRow::SearchLine(diff) if diff.hunk_start),
        "no more hunks",
    )
}
