//! `:s///c`: ask at each match. An accepted match is applied at once, so
//! the text under the question is the text as it will be. As in Neovim,
//! the whole confirmation is one undo step. Remaining matches are scanned
//! incrementally in bounded steps over an O(1) snapshot of the starting
//! buffer so a large file shows the first question immediately.

use std::collections::VecDeque;
use std::fmt;
use std::ops::ControlFlow;

use crate::view::EchoKind;
use strop_core::frontend_input::Key;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::{Buffer, Range, Replacement};

use super::replace::Template;
use super::{SubstituteSpec, SubstitutionPlan};
use crate::editor::ex::*;
use crate::editor::Editor;
use crate::world::status::Notice;
use crate::world::transact::Step;

/// Cap on how many matches we count ahead: above this, show `N of 1000+`.
const COUNT_LIMIT: usize = 1000;
/// Maximum lines scanned in one bounded lookahead step between questions.
const LOOKAHEAD_LINES: usize = 256;
/// Maximum display cells for either side of `replace <old> with <new>?`.
const SNIPPET_CELLS: usize = 32;
/// Byte cap read from the buffer before clipping, so a huge match never
/// materializes megabytes of rope text just to format the question.
const SNIPPET_SCAN_BYTES: usize = 256;

/// Incremental, bounded match scanner over the immutable buffer snapshot
/// captured when `:s///c` started.
struct Scanner {
    snapshot: Buffer,
    spec: SubstituteSpec,
    template: Template,
    /// `snapshot.line_end(spec.range.1)` — last byte a match may start at
    /// (except a project anchor on a CRLF last line).
    range_end: usize,
    /// Exclusive byte bound of `spec.range`: `line_start(last + 1)` or EOF.
    range_stop: usize,
    /// Next byte offset in `snapshot` to resume scanning from.
    cursor: usize,
    /// Line of the last emitted match (when `!spec.flags.global`).
    previous_line: Option<usize>,
    /// True once no more matches exist in `spec.range`.
    done: bool,
    /// Farthest zero-based line touched by the scan so far.
    farthest_line: Option<usize>,
}

impl fmt::Debug for Scanner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scanner")
            .field("range", &self.spec.range)
            .field("cursor", &self.cursor)
            .field("done", &self.done)
            .field("farthest_line", &self.farthest_line)
            .finish()
    }
}

impl Scanner {
    fn new(snapshot: Buffer, spec: SubstituteSpec) -> Result<Self, String> {
        let (first, last) = spec.range;
        if first > last || last > snapshot.last_content_line() {
            return Err("substitution range is outside the source".into());
        }
        let cursor = snapshot.line_start(first);
        let range_end = snapshot.line_end(last);
        let range_stop = if last < snapshot.last_content_line() {
            snapshot.line_start(last.saturating_add(1))
        } else {
            snapshot.len_bytes()
        };
        let template = Template::parse(&spec.replacement);
        Ok(Self {
            snapshot,
            spec,
            template,
            range_end,
            range_stop,
            cursor,
            previous_line: None,
            done: false,
            farthest_line: None,
        })
    }

    fn scan_window(
        &mut self,
        stop_at: usize,
        max_matches: usize,
        out: &mut VecDeque<Replacement>,
    ) -> Result<(), String> {
        if self.done || max_matches == 0 {
            return Ok(());
        }
        let stop_at = stop_at.min(self.range_stop);
        let len = self.snapshot.len_bytes();
        let end_bound = if self.range_stop < len {
            self.range_stop
        } else {
            len.saturating_add(1)
        };
        if self.cursor >= end_bound {
            self.done = true;
            return Ok(());
        }
        let mut error: Option<String> = None;
        let mut added = 0usize;
        let mut hit_range_end = false;
        let mut previous_line = self.previous_line;
        let start_cursor = self.cursor;
        let next = strop_grammar::search_visit_captures_until(
            &self.snapshot,
            &self.spec.query,
            self.cursor,
            stop_at,
            |hit, groups| {
                let hit_start = hit.start.get();
                if !self.spec.query.is_project() && hit_start > self.range_end {
                    hit_range_end = true;
                    return ControlFlow::Break(());
                }
                if !self.spec.within.is_empty() {
                    let after = self.spec.within.partition_point(|span| span.0 <= hit_start);
                    if !after
                        .checked_sub(1)
                        .and_then(|index| self.spec.within.get(index))
                        .is_some_and(|span| hit.end.get() < span.1)
                    {
                        return ControlFlow::Continue(());
                    }
                }
                let line = self.snapshot.line_of(hit_start);
                if !self.spec.flags.global {
                    if previous_line == Some(line) {
                        return ControlFlow::Continue(());
                    }
                    previous_line = Some(line);
                }
                if self.spec.query.is_project() && hit.end.get() > self.snapshot.line_end(line) {
                    error =
                        Some("project match splits a CRLF line ending; type a Vim pattern".into());
                    return ControlFlow::Break(());
                }
                let text = self.template.expand(&self.snapshot, hit, groups);
                if hit.is_empty() && text.is_empty() {
                    return ControlFlow::Continue(());
                }
                out.push_back(Replacement::new(
                    Range::charwise(hit_start, hit.end.get()),
                    text,
                ));
                added = added.saturating_add(1);
                if added >= max_matches {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        )
        .map_err(|err| err.to_string())?;
        self.previous_line = previous_line;
        if let Some(error) = error {
            self.done = true;
            return Err(error);
        }
        self.cursor = next;
        let reached_byte = next.saturating_sub(1).max(start_cursor).min(len);
        let touched = self.snapshot.line_of(reached_byte).min(self.spec.range.1);
        self.farthest_line = Some(self.farthest_line.map_or(touched, |prev| prev.max(touched)));
        if hit_range_end || next >= end_bound {
            self.done = true;
        }
        Ok(())
    }

    fn find_next(&mut self, out: &mut VecDeque<Replacement>) -> Result<(), String> {
        self.scan_window(self.range_stop, 1, out)
    }

    fn lookahead(
        &mut self,
        out: &mut VecDeque<Replacement>,
        seen: usize,
        capped: &mut bool,
    ) -> Result<(), String> {
        if self.done || *capped {
            return Ok(());
        }
        let discovered = seen.saturating_add(out.len());
        let cap_plus_one = COUNT_LIMIT.saturating_add(1);
        if discovered >= cap_plus_one {
            *capped = true;
            return Ok(());
        }
        let len = self.snapshot.len_bytes();
        let current_line = self.snapshot.line_of(self.cursor.min(len));
        let limit_line = current_line
            .saturating_add(LOOKAHEAD_LINES.saturating_sub(1))
            .min(self.spec.range.1);
        let stop_at = if limit_line < self.spec.range.1 {
            self.snapshot
                .line_start(limit_line.saturating_add(1))
                .min(self.range_stop)
        } else {
            self.range_stop
        };
        let budget = cap_plus_one.saturating_sub(discovered);
        self.scan_window(stop_at, budget, out)?;
        if !self.done && seen.saturating_add(out.len()) >= cap_plus_one {
            *capped = true;
        }
        Ok(())
    }

    fn drain_all(&mut self, out: &mut VecDeque<Replacement>) -> Result<(), String> {
        while !self.done {
            self.scan_window(self.range_stop, usize::MAX, out)?;
        }
        Ok(())
    }

    #[cfg(test)]
    fn lines_scanned(&self) -> usize {
        self.farthest_line.map_or(0, |line| {
            line.saturating_sub(self.spec.range.0).saturating_add(1)
        })
    }
}

/// An open confirmation: the matches not yet answered, in the
/// coordinates of the buffer as it was when the plan was made.
#[derive(Debug)]
pub(crate) struct Confirm {
    document: DocumentId,
    /// The revision the next answer applies to; anything else moved the
    /// text under the plan.
    revision: BufferRevision,
    remaining: VecDeque<Replacement>,
    /// Present when confirmation scans incrementally instead of from a
    /// pre-computed plan.
    scanner: Option<Scanner>,
    /// How far accepted replacements have shifted what follows.
    delta: isize,
    /// Matches already answered (`y` or `n`).
    seen: usize,
    replaced: usize,
    /// True once bounded lookahead proved more than [`COUNT_LIMIT`] matches.
    capped: bool,
    /// Where the last accepted replacement starts, as the text is now.
    last: Option<usize>,
    /// The undo step the session owns: every accepted replacement is in it.
    step: Step,
}

/// How a confirmation ended; it decides where the cursor rests.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// `a`: like an unconfirmed `:s`, the last changed line's first
    /// non-blank.
    All,
    /// `l`, or `y` at the last match: the changed line's first column.
    Replaced,
    /// `q`, Esc, or `n` at the last match: where the question left it.
    Stopped,
}

impl Confirm {
    /// The match being asked about, where it is now.
    fn current(&self) -> Option<Range> {
        let edit = self.remaining.front()?;
        Some(Range::charwise(
            edit.range.start.get().saturating_add_signed(self.delta),
            edit.range.end.get().saturating_add_signed(self.delta),
        ))
    }

    /// Right-aligned progress label: `3 of 7`, `3`, or `3 of 1000+`.
    fn progress(&self) -> String {
        let position = self.seen.saturating_add(1);
        let known_total = self.scanner.as_ref().is_none_or(|scanner| scanner.done);
        if known_total {
            let total = self.seen.saturating_add(self.remaining.len());
            format!("{position} of {total}")
        } else if self.capped && position <= COUNT_LIMIT {
            format!("{position} of {COUNT_LIMIT}+")
        } else {
            position.to_string()
        }
    }
}

pub(crate) fn begin_confirm(editor: &mut Editor, plan: SubstitutionPlan) {
    editor.push_jump();
    let document = editor.current();
    let step = editor.open_step(document);
    editor.cmdline.ex.confirm = Some(Confirm {
        document,
        step,
        revision: editor.buf().revision(),
        remaining: plan.edits.into(),
        scanner: None,
        delta: 0,
        seen: 0,
        replaced: 0,
        capped: false,
        last: None,
    });
    present_confirm(editor);
}

/// Start `:s///c` without scanning the whole file: find the first match
/// and take one bounded lookahead step.
pub(crate) fn begin_confirm_spec(editor: &mut Editor, spec: SubstituteSpec) -> ExResult {
    let quiet = spec.flags.quiet;
    let pattern = spec.pattern.clone();
    let snapshot = Buffer::from_snapshot(editor.buf().snapshot());
    let mut scanner =
        Scanner::new(snapshot, spec).map_err(|error| format!("substitution failed: {error}"))?;
    let mut remaining = VecDeque::new();
    scanner
        .find_next(&mut remaining)
        .map_err(|error| format!("substitution failed: {error}"))?;
    if remaining.is_empty() {
        if !quiet {
            return Err(format!("pattern not found: {pattern}"));
        }
        return Ok(());
    }
    let mut capped = false;
    scanner
        .lookahead(&mut remaining, 0, &mut capped)
        .map_err(|error| format!("substitution failed: {error}"))?;
    editor.push_jump();
    let document = editor.current();
    let step = editor.open_step(document);
    editor.cmdline.ex.confirm = Some(Confirm {
        document,
        step,
        revision: editor.buf().revision(),
        remaining,
        scanner: Some(scanner),
        delta: 0,
        seen: 0,
        replaced: 0,
        capped,
        last: None,
    });
    present_confirm(editor);
    Ok(())
}

/// The match a `:s///c` question is about (painted while it waits).
pub(crate) fn confirm_range(editor: &Editor) -> Option<Range> {
    let confirm = editor.cmdline.ex.confirm.as_ref()?;
    (confirm.document == editor.current())
        .then(|| confirm.current())
        .flatten()
}

/// Inline `old→new` preview for an active single-line `:s///c` match (#1191).
pub(crate) fn confirm_preview(editor: &Editor) -> Option<crate::view::overlays::ConfirmPreview> {
    let confirm = editor.cmdline.ex.confirm.as_ref()?;
    if confirm.document != editor.current() {
        return None;
    }
    let range = confirm.current()?;
    let edit = confirm.remaining.front()?;
    let buf = editor.buf();
    let start = range.start.get().min(buf.len_bytes());
    let end = range.end.get().min(buf.len_bytes());
    if start > end {
        return None;
    }
    let line = buf.line_of(start);
    if buf.line_of(end) != line {
        return None;
    }
    let line_start = buf.line_start(line);
    let line_end = buf.line_end(line);
    if line_end.saturating_sub(line_start) > 4096 {
        return None;
    }
    let prefix = buf.slice_string(Range::charwise(line_start, start));
    let old = buf.slice_string(Range::charwise(start, end));
    let suffix = buf.slice_string(Range::charwise(end, line_end));
    let new = edit.text.replace("\r\n", "↵").replace(['\r', '\n'], "↵");
    let mut text = String::with_capacity(prefix.len() + old.len() + 3 + new.len() + suffix.len());
    text.push_str(&prefix);
    let old_start = text.len();
    text.push_str(&old);
    let old_end = text.len();
    text.push('→');
    let arrow_end = text.len();
    text.push_str(&new);
    let new_end = text.len();
    text.push_str(&suffix);
    Some(crate::view::overlays::ConfirmPreview {
        line,
        text,
        old: (old_start, old_end),
        arrow: (old_end, arrow_end),
        new: (arrow_end, new_end),
    })
}

pub(crate) fn confirm_active(editor: &Editor) -> bool {
    editor.cmdline.ex.confirm.is_some()
}

#[cfg(test)]
pub(crate) fn confirm_lines_scanned(editor: &Editor) -> Option<usize> {
    let confirm = editor.cmdline.ex.confirm.as_ref()?;
    Some(confirm.scanner.as_ref().map_or(0, Scanner::lines_scanned))
}

fn format_question(buf: &Buffer, range: Range, replacement: &str) -> String {
    let matched = matched_snippet(buf, range);
    let next = format_snippet(replacement, false);
    if matched.is_empty() {
        format!("insert {next}?")
    } else if next.is_empty() {
        format!("delete {matched}?")
    } else {
        format!("replace {matched} with {next}?")
    }
}

fn matched_snippet(buf: &Buffer, range: Range) -> String {
    let start = range.start.get().min(buf.len_bytes());
    let end = range.end.get().min(buf.len_bytes());
    if start >= end {
        return String::new();
    }
    let cap = start.saturating_add(SNIPPET_SCAN_BYTES);
    let truncated = end > cap;
    let slice_end = if truncated {
        buf.clamp_boundary(cap).max(start)
    } else {
        end
    };
    let raw = buf.slice_string(Range::charwise(start, slice_end));
    format_snippet(&raw, truncated)
}

fn format_snippet(raw: &str, truncated: bool) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut single_line = raw.replace("\r\n", "↵").replace(['\r', '\n'], "↵");
    if truncated {
        single_line.push(' ');
    }
    let clipped = crate::view::clip::clip_end(&single_line, SNIPPET_CELLS);
    if truncated && !clipped.ends_with('…') {
        let mut out = clipped.trim_end_matches(' ').to_owned();
        out.push('…');
        out
    } else {
        clipped.into_owned()
    }
}

/// Put the cursor on the match in front and ask.
fn present_confirm(editor: &mut Editor) {
    let Some(confirm) = editor.cmdline.ex.confirm.as_ref() else {
        return;
    };
    let (Some(range), Some(edit)) = (confirm.current(), confirm.remaining.front()) else {
        return;
    };
    let question = format_question(editor.buf(), range, &edit.text);
    let right = confirm.progress();
    editor.set_head(range.start.get());
    editor.scroll_to_cursor(editor.view_rows());
    editor.say(Notice {
        kind: EchoKind::Question,
        text: question,
        hints: Vec::new(),
        right: Some(right),
        second: None,
    });
}

fn signed_growth(added: usize, removed: usize) -> isize {
    let added = isize::try_from(added).unwrap_or(isize::MAX);
    let removed = isize::try_from(removed).unwrap_or(isize::MAX);
    added.saturating_sub(removed)
}

/// Replace the match in front. False when the text moved under the
/// plan.
fn confirm_replace(editor: &mut Editor) -> bool {
    let Some(confirm) = editor.cmdline.ex.confirm.as_mut() else {
        return false;
    };
    let (Some(range), Some(edit)) = (confirm.current(), confirm.remaining.pop_front()) else {
        return false;
    };
    let (document, revision) = (confirm.document, confirm.revision);
    let grown = signed_growth(edit.text.len(), edit.range.len());
    let applied = editor.apply(
        document,
        revision,
        vec![Replacement::new(range, edit.text)],
        true,
    );
    let (Ok(committed), Some(confirm)) = (applied, editor.cmdline.ex.confirm.as_mut()) else {
        return false;
    };
    confirm.revision = committed.revision;
    confirm.delta = confirm.delta.saturating_add(grown);
    confirm.seen = confirm.seen.saturating_add(1);
    confirm.replaced = confirm.replaced.saturating_add(1);
    confirm.last = Some(range.start.get());
    true
}

/// Replace every remaining match (queued and unscanned) in one batch.
fn confirm_replace_all(editor: &mut Editor) -> Result<bool, String> {
    let Some(confirm) = editor.cmdline.ex.confirm.as_mut() else {
        return Ok(false);
    };
    if let Some(scanner) = confirm.scanner.as_mut() {
        scanner.drain_all(&mut confirm.remaining)?;
    }
    let mut edits = Vec::with_capacity(confirm.remaining.len());
    let mut batch_delta = 0isize;
    let mut last = confirm.last;
    while let Some(edit) = confirm.remaining.pop_front() {
        let start = edit.range.start.get().saturating_add_signed(confirm.delta);
        let end = edit.range.end.get().saturating_add_signed(confirm.delta);
        let grown = signed_growth(edit.text.len(), edit.range.len());
        last = Some(start.saturating_add_signed(batch_delta));
        batch_delta = batch_delta.saturating_add(grown);
        edits.push(Replacement::new(Range::charwise(start, end), edit.text));
    }
    if edits.is_empty() {
        return Ok(true);
    }
    let count = edits.len();
    let (document, revision) = (confirm.document, confirm.revision);
    let applied = editor.apply(document, revision, edits, true);
    let (Ok(committed), Some(confirm)) = (applied, editor.cmdline.ex.confirm.as_mut()) else {
        return Ok(false);
    };
    confirm.revision = committed.revision;
    confirm.delta = confirm.delta.saturating_add(batch_delta);
    confirm.seen = confirm.seen.saturating_add(count);
    confirm.replaced = confirm.replaced.saturating_add(count);
    confirm.last = last;
    Ok(true)
}

/// Ensure the next match is queued if one exists, then take one bounded
/// lookahead step so progress stays responsive on large files.
fn advance_confirm(editor: &mut Editor) -> Result<(), String> {
    let Some(confirm) = editor.cmdline.ex.confirm.as_mut() else {
        return Ok(());
    };
    let Some(scanner) = confirm.scanner.as_mut() else {
        return Ok(());
    };
    if confirm.remaining.is_empty() {
        scanner.find_next(&mut confirm.remaining)?;
    }
    if !confirm.remaining.is_empty() {
        scanner.lookahead(&mut confirm.remaining, confirm.seen, &mut confirm.capped)?;
    }
    Ok(())
}

fn finish_confirm(editor: &mut Editor, ending: Ending) {
    let Some(confirm) = editor.cmdline.ex.confirm.take() else {
        return;
    };
    editor.close_step(confirm.step);
    if editor.current() == confirm.document {
        match (ending, confirm.last) {
            (Ending::All, Some(last)) => ex_land(editor, editor.buf().line_of(last)),
            (Ending::Replaced, Some(last)) => {
                editor.set_head(editor.buf().line_start(editor.buf().line_of(last)));
            }
            (Ending::All | Ending::Replaced, None) | (Ending::Stopped, _) => {}
        }
        editor.clamp_cursor();
    }
    editor.world.message = format!(
        "{} substitution{}",
        confirm.replaced,
        if confirm.replaced == 1 { "" } else { "s" }
    );
}

fn stop_failed(editor: &mut Editor, error: String) {
    finish_confirm(editor, Ending::Stopped);
    editor.fail(format!("substitution failed: {error}"));
}

fn stop_changed(editor: &mut Editor) {
    finish_confirm(editor, Ending::Stopped);
    editor.world.message = "substitute stopped: the buffer changed".into();
}

/// One answer: `y` replace, `n` skip, `a` all the rest, `l` this one
/// and stop, `q` / Esc stop. Any other key asks again.
pub(crate) fn feed_confirm(editor: &mut Editor, key: Key) {
    debug_assert!(
        editor.cmdline.ex.confirm.is_some(),
        "only an open confirmation can own input"
    );
    let valid = editor.cmdline.ex.confirm.as_ref().is_some_and(|confirm| {
        confirm.document == editor.current() && confirm.revision == editor.buf().revision()
    });
    if !valid {
        if let Some(confirm) = editor.cmdline.ex.confirm.take() {
            editor.close_step(confirm.step);
        }
        editor.world.message = "substitute stopped: the buffer changed".into();
        return;
    }
    if key == Key::Char('y') {
        if !confirm_replace(editor) {
            stop_changed(editor);
            return;
        }
        if let Err(error) = advance_confirm(editor) {
            stop_failed(editor, error);
            return;
        }
        if confirm_range(editor).is_none() {
            finish_confirm(editor, Ending::Replaced);
        } else {
            present_confirm(editor);
        }
    } else if key == Key::Char('n') {
        if let Some(confirm) = editor.cmdline.ex.confirm.as_mut() {
            if confirm.remaining.pop_front().is_some() {
                confirm.seen = confirm.seen.saturating_add(1);
            }
        }
        if let Err(error) = advance_confirm(editor) {
            stop_failed(editor, error);
            return;
        }
        if confirm_range(editor).is_none() {
            finish_confirm(editor, Ending::Stopped);
        } else {
            present_confirm(editor);
        }
    } else if key == Key::Char('a') {
        match confirm_replace_all(editor) {
            Ok(true) => finish_confirm(editor, Ending::All),
            Ok(false) => stop_changed(editor),
            Err(error) => stop_failed(editor, error),
        }
    } else if key == Key::Char('l') {
        if confirm_replace(editor) {
            finish_confirm(editor, Ending::Replaced);
        } else {
            stop_changed(editor);
        }
    } else if matches!(key, Key::Char('q') | Key::Esc) {
        finish_confirm(editor, Ending::Stopped);
    } else {
        present_confirm(editor);
    }
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
