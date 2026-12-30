//! Review text and row roles from the same validated replacements as apply.
//! Only affected lines plus context are materialized, never an entire source.
use super::{ReviewRow, CONTEXT};
use crate::view::rows::review::SearchLine;
use std::ops::Range;
use strop_core::id::BufferRevision;
use strop_core::{Buffer, EditError, Replacement};

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ReviewBuffer {
    pub text: String,
    pub rows: Vec<ReviewRow>,
}
impl ReviewBuffer {
    pub(crate) fn line(&mut self, text: &str, role: ReviewRow) {
        self.text.push_str(text);
        self.text.push('\n');
        self.rows
            .extend(std::iter::repeat_n(role, text.split('\n').count()));
    }

    pub(crate) fn append(&mut self, other: Self) {
        self.text.push_str(&other.text);
        self.rows.extend(other.rows);
    }
}

struct EditLines {
    first: usize,
    last: usize,
    edits: Range<usize>,
}
struct ChangedLines<'a> {
    first: usize,
    last: usize,
    edits: &'a [Replacement],
    added: String,
}

impl ChangedLines<'_> {
    fn removed_count(&self) -> usize {
        self.last.saturating_sub(self.first).saturating_add(1)
    }

    fn added_count(&self) -> usize {
        self.added.lines().count()
    }
}

/// All edits sharing a source line contribute to the same pair of rows.
fn changed_lines<'a>(
    buffer: &Buffer,
    edits: &'a [Replacement],
) -> Result<Vec<ChangedLines<'a>>, EditError> {
    let last_line = buffer.last_content_line();
    let mut groups: Vec<EditLines> = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        let first = buffer.line_of(edit.range.start).min(last_line);
        let end = if edit.range.is_empty() {
            edit.range.end.get()
        } else {
            edit.range.end.get() - 1
        };
        let last = buffer.line_of(end).min(last_line);
        if let Some(group) = groups.last_mut().filter(|group| first <= group.last) {
            group.last = group.last.max(last);
            group.edits.end = index + 1;
        } else {
            groups.push(EditLines {
                first,
                last,
                edits: index..index + 1,
            });
        }
    }
    let mut changed = Vec::with_capacity(groups.len());
    for group in groups {
        let start = buffer.line_start(group.first);
        let end = if group.last + 1 < buffer.len_lines() {
            buffer.line_start(group.last + 1)
        } else {
            buffer.len_bytes()
        };
        let mut added = buffer.text().byte_slice(start..end).to_string();
        let edits = edits.get(group.edits).ok_or(EditError::InvalidRange)?;
        for edit in edits.iter().rev() {
            added.replace_range(
                edit.range.start.get() - start..edit.range.end.get() - start,
                &edit.text,
            );
        }
        changed.push(ChangedLines {
            first: group.first,
            last: group.last,
            edits,
            added,
        });
    }
    Ok(changed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Unified,
    Search,
}

/// The `-` rows of one change; only the hunk's first row starts it.
fn removed_rows(
    view: &mut ReviewBuffer,
    format: Format,
    buffer: &Buffer,
    change: &ChangedLines<'_>,
    emphasis: &[Range<usize>],
    hunk_start: &mut bool,
) {
    for line in change.first..=change.last {
        let text = buffer.line_text(line);
        let role = match format {
            Format::Unified => ReviewRow::Removed,
            Format::Search => ReviewRow::SearchLine(SearchLine {
                old: Some(line.saturating_add(1)),
                new: None,
                hunk_start: *hunk_start,
                emphasis: on_line(emphasis, buffer.line_start(line), text.len()),
            }),
        };
        view.line(&format!("-{text}"), role);
        *hunk_start = false;
    }
}

/// The `+` rows of one change, numbered from `new`; returns the next number.
fn added_rows(
    view: &mut ReviewBuffer,
    format: Format,
    change: &ChangedLines<'_>,
    emphasis: &[Range<usize>],
    mut new: usize,
) -> usize {
    let mut offset = 0usize;
    for raw in change.added.split_terminator('\n') {
        let text = raw.strip_suffix('\r').unwrap_or(raw);
        let role = match format {
            Format::Unified => ReviewRow::Added,
            Format::Search => ReviewRow::SearchLine(SearchLine {
                old: None,
                new: Some(new),
                hunk_start: false,
                emphasis: on_line(emphasis, offset, text.len()),
            }),
        };
        view.line(&format!("+{text}"), role);
        offset = offset.saturating_add(raw.len()).saturating_add(1);
        new = new.saturating_add(1);
    }
    new
}

pub(super) fn file_diff(
    format: Format,
    label: &str,
    buffer: &Buffer,
    revision: BufferRevision,
    edits: &[Replacement],
) -> Result<ReviewBuffer, EditError> {
    let edits = buffer.admit_replacements(revision, edits.to_vec())?;
    let edits = edits.as_slice();
    let mut view = ReviewBuffer::default();
    let label: String = label
        .chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect();
    let context = match format {
        Format::Unified => CONTEXT,
        Format::Search => 1,
    };
    let last_line = buffer.last_content_line();
    let changed = changed_lines(buffer, edits)?;
    match format {
        Format::Unified => {
            view.line(&format!("--- a/{label}"), ReviewRow::File);
            view.line(&format!("+++ b/{label}"), ReviewRow::File);
        }
        Format::Search => view.line(
            &label,
            ReviewRow::SearchFile {
                added: changed.iter().map(ChangedLines::added_count).sum(),
                deleted: changed.iter().map(ChangedLines::removed_count).sum(),
            },
        ),
    }
    let mut old_end = 0;
    let mut new_end = 0usize;
    for window in windows(&changed, context, last_line) {
        let Window { first, last, edits } = window;
        let changes = changed.get(edits).ok_or(EditError::InvalidRange)?;
        debug_assert!(first >= old_end, "context windows do not overlap");
        let mut new = new_end
            .saturating_add(first.saturating_sub(old_end))
            .saturating_add(1);
        if format == Format::Unified {
            view.hunk_header(first, last, new, changes);
        }
        let mut cursor = first;
        let mut hunk_start = true;
        for change in changes {
            for line in cursor..change.first {
                view.context(format, buffer, line, new);
                new = new.saturating_add(1);
            }
            let spans = if format == Format::Search {
                Emphasis::new(buffer.line_start(change.first), change.edits)
            } else {
                Emphasis::default()
            };
            removed_rows(
                &mut view,
                format,
                buffer,
                change,
                &spans.old,
                &mut hunk_start,
            );
            new = added_rows(&mut view, format, change, &spans.new, new);
            cursor = change.last + 1;
        }
        for line in cursor..=last {
            view.context(format, buffer, line, new);
            new = new.saturating_add(1);
        }
        old_end = last.saturating_add(1);
        new_end = new.saturating_sub(1);
    }
    Ok(view)
}

struct Window {
    first: usize,
    last: usize,
    edits: Range<usize>,
}

/// Merge even touching context ranges: a hunk stop belongs to a whole
/// window, not to each of the atomic edits it contains.
fn windows(changed: &[ChangedLines<'_>], context: usize, last_line: usize) -> Vec<Window> {
    let mut windows: Vec<Window> = Vec::new();
    for (index, change) in changed.iter().enumerate() {
        let first = change.first.saturating_sub(context);
        let last = change.last.saturating_add(context).min(last_line);
        let end = index.saturating_add(1);
        if let Some(window) = windows
            .last_mut()
            .filter(|w| first <= w.last.saturating_add(1))
        {
            window.last = window.last.max(last);
            window.edits.end = end;
        } else {
            windows.push(Window {
                first,
                last,
                edits: index..end,
            });
        }
    }
    windows
}

impl ReviewBuffer {
    fn hunk_header(&mut self, first: usize, last: usize, new: usize, changes: &[ChangedLines<'_>]) {
        let removed: usize = changes.iter().map(ChangedLines::removed_count).sum();
        let added: usize = changes.iter().map(ChangedLines::added_count).sum();
        let count = last.saturating_add(1).saturating_sub(first);
        debug_assert!(
            removed <= count,
            "validated edits have disjoint line groups"
        );
        let start = first.saturating_add(1);
        let after = count.saturating_sub(removed).saturating_add(added);
        self.line(
            &format!("@@ -{start},{count} +{new},{after} @@"),
            ReviewRow::Hunk,
        );
    }

    fn context(&mut self, format: Format, buffer: &Buffer, line: usize, new: usize) {
        let role = match format {
            Format::Unified => ReviewRow::Context,
            Format::Search => ReviewRow::SearchLine(SearchLine {
                old: Some(line.saturating_add(1)),
                new: Some(new),
                hunk_start: false,
                emphasis: Vec::new(),
            }),
        };
        self.line(&format!(" {}", buffer.line_text(line)), role);
    }
}

/// Old spans address the source; new spans address the assembled group.
/// Retain each edit separately even when both lines share a long prefix.
#[derive(Default)]
struct Emphasis {
    old: Vec<Range<usize>>,
    new: Vec<Range<usize>>,
}

impl Emphasis {
    fn new(mut source: usize, edits: &[Replacement]) -> Self {
        let mut spans = Self::default();
        let mut output = 0usize;
        for edit in edits {
            let old = edit.range.start.get()..edit.range.end.get();
            debug_assert!(old.start >= source, "the admitted edits are disjoint");
            output = output.saturating_add(old.start.saturating_sub(source));
            source = old.end;
            let end = output.saturating_add(edit.text.len());
            if !old.is_empty() {
                spans.old.push(old);
            }
            if output < end {
                spans.new.push(output..end);
            }
            output = end;
        }
        spans
    }
}

/// Intersect with visible line bytes and account for the real diff prefix.
fn on_line(spans: &[Range<usize>], start: usize, len: usize) -> Vec<Range<usize>> {
    let end = start.saturating_add(len);
    let first = spans.partition_point(|span| span.end <= start);
    spans
        .iter()
        .skip(first)
        .take_while(|span| span.start < end)
        .map(|span| {
            let from = span.start.saturating_sub(start).saturating_add(1);
            let to = span.end.min(end).saturating_sub(start).saturating_add(1);
            from..to
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_rows_keep_each_hit_and_number_both_sides() {
        let source = "before\r\n界 foo + foo\r\nafter\r\n";
        let buffer = Buffer::from_text(source);
        let edits = source
            .match_indices("foo")
            .map(|(start, hit)| {
                Replacement::new(strop_core::Range::charwise(start, start + hit.len()), "é")
            })
            .collect::<Vec<_>>();
        let diff = file_diff(
            Format::Search,
            "src/a.rs",
            &buffer,
            buffer.revision(),
            &edits,
        )
        .unwrap();
        assert_eq!(
            diff.text,
            "src/a.rs\n before\n-界 foo + foo\n+界 é + é\n after\n"
        );
        let [ReviewRow::SearchFile {
            added: 1,
            deleted: 1,
        }, ReviewRow::SearchLine(before), ReviewRow::SearchLine(old), ReviewRow::SearchLine(new), ReviewRow::SearchLine(after)] =
            diff.rows.as_slice()
        else {
            panic!("expected one pair with context, got {:?}", diff.rows);
        };
        assert_eq!((before.old, before.new), (Some(1), Some(1)));
        assert_eq!((old.old, old.new), (Some(2), None));
        assert_eq!((new.old, new.new), (None, Some(2)));
        assert_eq!((after.old, after.new), (Some(3), Some(3)));
        assert_eq!(old.emphasis, [5..8, 11..14]);
        assert_eq!(new.emphasis, [5..7, 10..12]);
        assert!(old.hunk_start && !before.hunk_start && !new.hunk_start && !after.hunk_start);
    }

    #[test]
    fn new_line_numbers_follow_prior_hunks_and_ignore_hidden_context() {
        let buffer = Buffer::from_text("hit\na\nb\nc\nhit");
        let edits = [
            Replacement::new(strop_core::Range::charwise(0, 3), "one\ntwo"),
            Replacement::new(strop_core::Range::charwise(10, 13), ""),
        ];
        let diff = file_diff(Format::Search, "a", &buffer, buffer.revision(), &edits).unwrap();
        assert_eq!(diff.text, "a\n-hit\n+one\n+two\n a\n c\n-hit\n");
        let numbered = diff
            .rows
            .iter()
            .filter_map(|row| match row {
                ReviewRow::SearchLine(line) => Some((line.old, line.new, line.hunk_start)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            numbered,
            [
                (Some(1), None, true),
                (None, Some(1), false),
                (None, Some(2), false),
                (Some(2), Some(3), false),
                (Some(4), Some(5), false),
                (Some(5), None, true),
            ]
        );
    }
}
