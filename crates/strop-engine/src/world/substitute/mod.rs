//! Pure `:substitute` specification, replacement template, and plan computation
//! (`#501`, RFC D3 `World`).

pub(crate) mod replace;

use strop_core::{Buffer, Range, Replacement};
use strop_grammar::{CompiledQuery, SearchMatch};

pub use crate::view::overlays::PreviewLine;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubstituteError {
    Incomplete(String),
    Invalid(String),
}

impl SubstituteError {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Incomplete(message) | Self::Invalid(message) => message,
        }
    }

    pub(crate) fn is_incomplete(&self) -> bool {
        matches!(self, Self::Incomplete(_))
    }
}

impl std::fmt::Display for SubstituteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

/// The flags after the replacement (`:help :s_flags`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Flags {
    /// `g`: every match on a line, not the first.
    pub global: bool,
    /// `c`: ask at each match.
    pub confirm: bool,
    /// `n`: count the matches, change nothing.
    pub count_only: bool,
    /// `e`: no match is not an error.
    pub quiet: bool,
    /// `i` (`Some(true)`) / `I` (`Some(false)`).
    pub case: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SubstituteSpec {
    /// Inclusive, zero-based lines.
    pub range: (usize, usize),
    pub query: CompiledQuery,
    /// The pattern as typed (messages, `:&`).
    pub pattern: String,
    /// The replacement string, `~` expanded, specials unparsed.
    pub replacement: String,
    pub flags: Flags,
    /// Byte spans a match must lie inside; empty means anywhere.
    pub within: Vec<(usize, usize)>,
}

/// Everything apply needs, plus each changed line as it will read.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SubstitutionPlan {
    pub edits: Vec<Replacement>,
    /// Ascending, one per source line a replacement starts on.
    pub lines: Vec<PreviewLine>,
    pub changed_lines: Vec<usize>,
    pub scope: (usize, usize),
}

/// A ready, revision-stamped substitution preview.
pub struct SubstitutionPreview<'a> {
    pub(crate) plan: &'a SubstitutionPlan,
    /// Changed lines above and below the view.
    pub(crate) above: usize,
    pub(crate) below: usize,
}

impl<'a> SubstitutionPreview<'a> {
    pub(crate) fn ranges(&self) -> impl Iterator<Item = Range> + '_ {
        self.plan.edits.iter().map(|edit| edit.range)
    }

    /// `line` as it will read, when a replacement starts on it.
    pub fn line(&self, line: usize) -> Option<&PreviewLine> {
        let at = self
            .plan
            .lines
            .binary_search_by_key(&line, |preview| preview.line)
            .ok()?;
        self.plan.lines.get(at)
    }

    /// Every changed line, sorted by line.
    pub(crate) fn lines(&self) -> &'a [PreviewLine] {
        &self.plan.lines
    }

    pub(crate) fn count(&self) -> usize {
        self.plan.edits.len()
    }

    pub fn changed_line_count(&self) -> usize {
        self.plan.changed_lines.len()
    }

    /// Changed lines out of view: above it, below it.
    pub fn offscreen(&self) -> (usize, usize) {
        (self.above, self.below)
    }

    /// Inclusive, zero-based source line bounds.
    pub fn scope(&self) -> (usize, usize) {
        self.plan.scope
    }

    /// `4 changes · 1 below`: what the command line's right side says.
    pub(crate) fn summary(&self) -> String {
        let count = self.count();
        let mut summary = format!("{count} change{}", if count == 1 { "" } else { "s" });
        if self.above > 0 {
            summary.push_str(&format!(" · {} above", self.above));
        }
        if self.below > 0 {
            summary.push_str(&format!(" · {} below", self.below));
        }
        summary
    }
}

/// Live Ex composition is explicit about work which is not a ready plan.
pub enum SubstitutePreviewState<'a> {
    Ready(SubstitutionPreview<'a>),
    Resolving,
    NoTarget,
    Incomplete(String),
    Invalid(String),
    Unavailable(String),
}

/// Compute replacements and their before/after diff against one immutable
/// buffer. No Editor, register, search history, undo, or mutation API is read.
pub(crate) fn plan(buf: &Buffer, spec: &SubstituteSpec) -> Result<SubstitutionPlan, String> {
    let (first, last) = spec.range;
    if first > last || last > buf.last_content_line() {
        return Err("substitution range is outside the source".into());
    }
    let start = buf.line_start(first);
    let end = buf.line_end(last);
    let template = replace::Template::parse(&spec.replacement);
    let mut edits = Vec::new();
    let mut previous_line = None;
    strop_grammar::search_visit_captures(buf, &spec.query, start, |hit: SearchMatch, groups| {
        let hit_start = hit.start.get();
        if hit_start > end && (!spec.query.is_project() || buf.line_of(hit_start) > last) {
            return std::ops::ControlFlow::Break(());
        }
        debug_assert!(hit_start >= start);
        if !spec.within.is_empty() {
            let after = spec.within.partition_point(|span| span.0 <= hit_start);
            if !after
                .checked_sub(1)
                .is_some_and(|index| hit.end.get() < spec.within[index].1)
            {
                return std::ops::ControlFlow::Continue(());
            }
        }
        if !spec.flags.global {
            let line = buf.line_of(hit_start);
            if previous_line == Some(line) {
                return std::ops::ControlFlow::Continue(());
            }
            previous_line = Some(line);
        }
        let text = template.expand(buf, hit, groups);
        if hit.is_empty() && text.is_empty() {
            return std::ops::ControlFlow::Continue(());
        }
        edits.push(Replacement::new(
            Range::charwise(hit_start, hit.end.get()),
            text,
        ));
        std::ops::ControlFlow::Continue(())
    })
    .map_err(|error| error.to_string())?;
    let changed_lines = changed_lines(buf, spec, &edits)?;
    Ok(SubstitutionPlan {
        lines: preview_lines(buf, &edits),
        edits,
        changed_lines,
        scope: spec.range,
    })
}

/// Every line the replacements reach, in order.
fn changed_lines(
    buf: &Buffer,
    spec: &SubstituteSpec,
    edits: &[Replacement],
) -> Result<Vec<usize>, String> {
    let mut changed_lines = Vec::new();
    for edit in edits {
        let first = buf.line_of(edit.range.start);
        if spec.query.is_project() && edit.range.end.get() > buf.line_end(first) {
            return Err("project match splits a CRLF line ending; type a Vim pattern".into());
        }
        let end = if edit.range.is_empty() {
            edit.range.end.get()
        } else {
            edit.range.end.get() - 1
        };
        let last = buf.line_of(end);
        for line in first..=last {
            if changed_lines.last() != Some(&line) {
                changed_lines.push(line);
            }
        }
    }
    Ok(changed_lines)
}

/// Each line a replacement starts on, as it will read.
fn preview_lines(buf: &Buffer, edits: &[Replacement]) -> Vec<PreviewLine> {
    let mut lines: Vec<PreviewLine> = Vec::new();
    let mut edits = edits.iter().peekable();
    while let Some(mut edit) = edits.next() {
        let line = buf.line_of(edit.range.start.get());
        let start = buf.line_start(line);
        let end = buf.line_end(line);
        let mut text = String::new();
        let mut added = Vec::new();
        let mut copied = start;
        loop {
            let from = edit.range.start.get().max(copied);
            text.push_str(&buf.text().byte_slice(copied..from.min(end)).to_string());
            let first = text.len();
            text.push_str(&edit.text.replace(['\r', '\n'], "↵"));
            if edit.range.end.get() > end {
                text.push('↵');
            }
            added.push((first, text.len()));
            copied = edit.range.end.get().max(copied);
            let Some(next) = edits.next_if(|next| buf.line_of(next.range.start.get()) == line)
            else {
                break;
            };
            edit = next;
        }
        if copied < end {
            text.push_str(&buf.text().byte_slice(copied..end).to_string());
        }
        lines.push(PreviewLine { line, text, added });
    }
    lines
}
