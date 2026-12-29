//! Pure unified multi-file `ExcerptSet` model (`#1180`, `#1194`, `#74`, `#85`,
//! `docs/specs/excerpt-set.md`, invariants `EXCERPT-1` and `EXCERPT-2`).
//!
//! Zero `Editor` references; line-span admission delegates to the proved
//! `strop_kernel::excerpt::admits` kernel predicate so seam headers and blank
//! separators stay structurally protected while excerpt body lines accept full
//! Vim edits and multi-cursor commands.

use std::ops::Range;

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::workspace::ResourceLocation;
use strop_core::Buffer;
use strop_lsp::ServerId;

/// Which multi-file workflow produced this `ExcerptSet` buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExcerptOrigin {
    SearchCollection,
    ReplacePreview,
    LspWorkspaceEdit,
    CtlStream,
}

impl ExcerptOrigin {
    pub const fn label(self) -> &'static str {
        match self {
            Self::SearchCollection => "search",
            Self::ReplacePreview => "replace",
            Self::LspWorkspaceEdit => "lsp edit",
            Self::CtlStream => "collect",
        }
    }
}

/// One contiguous editable excerpt hunk within a target file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExcerptHunk {
    /// 0-based half-open line range in the file's `base_revision`.
    pub source_lines: Range<usize>,
    /// 0-based half-open live line range inside the `ExcerptSet` buffer.
    pub buffer_lines: Range<usize>,
    /// Exact lines rendered into this hunk before user edits (e.g. pre-applied
    /// replacement lines for `ReplacePreview`, `#967`, or original lines for
    /// `SearchCollection`).
    pub initial_lines: Vec<String>,
    pub included: bool,
}

/// All excerpts belonging to one target file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileExcerpts {
    pub location: ResourceLocation,
    pub display_path: String,
    /// Open document ID when this file was already open at construction.
    pub document: Option<DocumentId>,
    /// Pinned open-buffer revision (`EXCERPT-1` conflict check).
    pub base_revision: Option<BufferRevision>,
    /// Exact pre-commit bytes of the target file (used for unopened disk
    /// verification and single-step cohort undo, `#85`).
    pub base_bytes: String,
    pub included: bool,
    /// 0-based line index of `[x] path  · N hunks` inside the buffer.
    pub seam_line: usize,
    pub hunks: Vec<ExcerptHunk>,
}

impl FileExcerpts {
    pub fn seam_text(&self) -> String {
        let mark = if self.included { 'x' } else { ' ' };
        let count = self.hunks.len();
        let noun = if count == 1 { "hunk" } else { "hunks" };
        if self.included {
            format!("[{mark}] {}  · {count} {noun}", self.display_path)
        } else {
            format!("[{mark}] {}  · skipped", self.display_path)
        }
    }
}

/// Planned atomic replacement for one target file produced by `:w`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCommitPlan {
    pub file_index: usize,
    pub location: ResourceLocation,
    pub display_path: String,
    pub document: Option<DocumentId>,
    pub base_revision: Option<BufferRevision>,
    pub base_bytes: String,
    pub next_bytes: String,
    pub hunks_applied: usize,
}

/// Pre-commit snapshot of one target file for single-step cohort undo (`EXCERPT-2`, `#85`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CohortFileSnapshot {
    pub file_index: usize,
    pub location: ResourceLocation,
    pub display_path: String,
    pub document: Option<DocumentId>,
    pub was_open: bool,
    pub before_bytes: String,
    pub after_bytes: String,
    pub after_revision: Option<BufferRevision>,
}

/// Evidence captured on atomic `:w` commit so `u` restores every open and
/// originally-closed file in one step (`EXCERPT-2`, `#85`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CohortReceipt {
    pub files: Vec<CohortFileSnapshot>,
    pub hunks_applied: usize,
}

/// Unified editable multi-file excerpt buffer (`#1180`, `#1194`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExcerptSet {
    pub origin: ExcerptOrigin,
    pub title: String,
    /// Present when opened from a server-initiated LSP `workspace/applyEdit` (`#74`).
    pub server_apply_edit: Option<(ServerId, u64)>,
    pub files: Vec<FileExcerpts>,
    pub last_cohort: Option<CohortReceipt>,
    pub last_undone: Option<CohortReceipt>,
    /// True while internal rendering / seam toggle writes to the buffer.
    pub internal_write: bool,
}

impl ExcerptSet {
    pub fn new(origin: ExcerptOrigin, title: impl Into<String>, files: Vec<FileExcerpts>) -> Self {
        Self {
            origin,
            title: title.into(),
            server_apply_edit: None,
            files,
            last_cohort: None,
            last_undone: None,
            internal_write: false,
        }
    }

    pub fn with_server_apply_edit(mut self, server: ServerId, request_id: u64) -> Self {
        self.server_apply_edit = Some((server, request_id));
        self
    }

    /// Number of currently included hunks (shown on `EXCERPT` bottom row as `:w apply N`).
    pub fn included_hunk_count(&self) -> usize {
        self.files
            .iter()
            .filter(|f| f.included)
            .map(|f| f.hunks.iter().filter(|h| h.included).count())
            .sum()
    }

    /// Render the buffer text and populate exact `seam_line` and `hunk.buffer_lines`.
    pub fn render_buffer_text(&mut self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for (fi, file) in self.files.iter_mut().enumerate() {
            if fi > 0 {
                lines.push(String::new());
            }
            file.seam_line = lines.len();
            lines.push(file.seam_text());
            for (hi, hunk) in file.hunks.iter_mut().enumerate() {
                if hi > 0 {
                    lines.push("···".to_owned());
                }
                let start_line = lines.len();
                if hunk.initial_lines.is_empty() {
                    lines.push(String::new());
                } else {
                    for line in &hunk.initial_lines {
                        lines.push(line.clone());
                    }
                }
                hunk.buffer_lines = start_line..lines.len();
            }
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }

    /// True if `line` (0-based) is a file seam header or separator (not editable body).
    pub fn is_protected_line(&self, line: usize) -> bool {
        !self
            .files
            .iter()
            .any(|f| f.hunks.iter().any(|h| h.buffer_lines.contains(&line)))
    }

    /// File index owning `line` (either its seam header or one of its hunks).
    pub fn file_at_line(&self, line: usize) -> Option<usize> {
        self.files.iter().position(|f| {
            f.seam_line == line || f.hunks.iter().any(|h| h.buffer_lines.contains(&line))
        })
    }

    /// Source `(file_index, 0-based source line)` for `gf` jump from `line`.
    pub fn source_line_at(&self, line: usize) -> Option<(usize, usize)> {
        for (fi, file) in self.files.iter().enumerate() {
            if file.seam_line == line {
                let first = file.hunks.first().map_or(0, |h| h.source_lines.start);
                return Some((fi, first));
            }
            for hunk in &file.hunks {
                if hunk.buffer_lines.contains(&line) {
                    let offset = line - hunk.buffer_lines.start;
                    let src = hunk
                        .source_lines
                        .start
                        .saturating_add(offset)
                        .min(hunk.source_lines.end.saturating_sub(1));
                    return Some((fi, src));
                }
            }
        }
        None
    }

    /// Check whether a user edit replacing `start..end` with `text` stays inside
    /// a single editable excerpt hunk via `strop_kernel::excerpt::admits` (`EXCERPT-1`).
    pub fn admits_edit(&self, buf: &Buffer, start: usize, end: usize, text: &str) -> bool {
        if self.internal_write {
            return true;
        }
        let keeps_terminator = text.is_empty() || text.ends_with('\n');
        for file in &self.files {
            for hunk in &file.hunks {
                if hunk.buffer_lines.is_empty() {
                    continue;
                }
                let view_start = buf.line_start(hunk.buffer_lines.start);
                let last_line = hunk.buffer_lines.end.saturating_sub(1);
                let view_end = if last_line + 1 < buf.len_lines() {
                    buf.line_start(last_line + 1)
                } else {
                    buf.len_bytes()
                };
                if strop_kernel::excerpt::admits(view_start, view_end, start, end, keeps_terminator)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Shift hunk and seam line indices after an admitted edit inside an excerpt
    /// changed the buffer's line count by `delta`.
    pub fn remap_lines_after_edit(&mut self, edit_line: usize, delta: isize) {
        if delta == 0 {
            return;
        }
        let shift = |n: usize| -> usize {
            if delta >= 0 {
                n.saturating_add(delta as usize)
            } else {
                n.saturating_sub(delta.unsigned_abs())
            }
        };
        for file in &mut self.files {
            if file.seam_line > edit_line {
                file.seam_line = shift(file.seam_line);
            }
            for hunk in &mut file.hunks {
                if hunk.buffer_lines.contains(&edit_line) {
                    hunk.buffer_lines.end =
                        shift(hunk.buffer_lines.end).max(hunk.buffer_lines.start + 1);
                } else if hunk.buffer_lines.start > edit_line {
                    hunk.buffer_lines.start = shift(hunk.buffer_lines.start);
                    hunk.buffer_lines.end = shift(hunk.buffer_lines.end);
                }
            }
        }
    }

    /// Toggle `included` for the file whose seam header sits on `line`.
    /// Returns `Some((seam_line, new_seam_text))` when `line` is a seam header.
    pub fn toggle_seam_at(&mut self, line: usize) -> Option<(usize, String)> {
        let file = self.files.iter_mut().find(|f| f.seam_line == line)?;
        file.included = !file.included;
        Some((file.seam_line, file.seam_text()))
    }

    /// Compute one atomic `FileCommitPlan` per included file whose live excerpt
    /// lines differ from `base_bytes` (`EXCERPT-1`, `#967`).
    pub fn compute_commit_plans(&self, buf: &Buffer) -> Vec<FileCommitPlan> {
        let mut plans = Vec::new();
        for (fi, file) in self.files.iter().enumerate() {
            if !file.included {
                continue;
            }
            let base_lines = split_lines_owned(&file.base_bytes);
            let had_trailing_nl = file.base_bytes.ends_with('\n');
            let mut next_lines = base_lines.clone();
            let mut hunks_applied = 0usize;

            // Apply hunks bottom-up so earlier source line indices stay exact.
            let mut hunks: Vec<&ExcerptHunk> = file.hunks.iter().filter(|h| h.included).collect();
            hunks.sort_by_key(|h| h.source_lines.start);
            for hunk in hunks.into_iter().rev() {
                let live_lines: Vec<String> = hunk
                    .buffer_lines
                    .clone()
                    .map(|l| buf.line_text(l))
                    .collect();
                let start = hunk.source_lines.start.min(next_lines.len());
                let end = hunk.source_lines.end.min(next_lines.len());
                if next_lines[start..end] != live_lines[..] {
                    next_lines.splice(start..end, live_lines);
                    hunks_applied += 1;
                }
            }
            if hunks_applied == 0 {
                continue;
            }
            let mut next_bytes = next_lines.join("\n");
            if had_trailing_nl || (!next_bytes.is_empty() && file.base_bytes.is_empty()) {
                next_bytes.push('\n');
            }
            if next_bytes != file.base_bytes {
                plans.push(FileCommitPlan {
                    file_index: fi,
                    location: file.location.clone(),
                    display_path: file.display_path.clone(),
                    document: file.document,
                    base_revision: file.base_revision,
                    base_bytes: file.base_bytes.clone(),
                    next_bytes,
                    hunks_applied,
                });
            }
        }
        plans
    }
}

/// A single byte replacement `(start, end, replacement)` inside one file.
pub type ByteEdit = (usize, usize, String);

/// Byte replacements grouped by target file.
pub type FileByteEdits = (ResourceLocation, Vec<ByteEdit>);

/// Split file text into logical lines without line terminators.
pub(crate) fn split_lines_owned(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let trimmed = text.strip_suffix('\n').unwrap_or(text);
    trimmed
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
        .collect()
}

/// Build an `ExcerptHunk` for a single file by applying byte replacements
/// `(start, end, replacement)` onto `base_bytes` up front (`#967` preview == commit).
pub(crate) fn hunks_from_byte_edits(
    base_bytes: &str,
    edits: &[ByteEdit],
    context: usize,
) -> Vec<ExcerptHunk> {
    if edits.is_empty() {
        return Vec::new();
    }
    let buf = Buffer::from_text(base_bytes);
    let total_lines = split_lines_owned(base_bytes).len().max(1);

    // Group edits into merged inclusive line windows with `context` lines around them.
    let mut windows: Vec<(usize, usize, Vec<ByteEdit>)> = Vec::new();
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|(s, e, _)| (*s, *e));
    for (s, e, rep) in sorted {
        let s_clamped = s.min(base_bytes.len());
        let e_clamped = e.min(base_bytes.len()).max(s_clamped);
        let first_line = buf.line_of(s_clamped);
        let last_line = if e_clamped > s_clamped {
            buf.line_of(e_clamped.saturating_sub(1))
        } else {
            first_line
        };
        let win_start = first_line.saturating_sub(context);
        let win_end = (last_line + 1 + context).min(total_lines);
        if let Some(last) = windows.last_mut() {
            if win_start <= last.1 {
                last.1 = last.1.max(win_end);
                last.2.push((s_clamped, e_clamped, rep));
                continue;
            }
        }
        windows.push((win_start, win_end, vec![(s_clamped, e_clamped, rep)]));
    }

    windows
        .into_iter()
        .map(|(win_start, win_end, win_edits)| {
            let span_start = buf.line_start(win_start);
            let span_end = if win_end < buf.len_lines() {
                buf.line_start(win_end)
            } else {
                base_bytes.len()
            };
            let mut preview = base_bytes[span_start..span_end].to_owned();
            for (s, e, rep) in win_edits.into_iter().rev() {
                let rel_s = s.saturating_sub(span_start).min(preview.len());
                let rel_e = e.saturating_sub(span_start).min(preview.len()).max(rel_s);
                preview.replace_range(rel_s..rel_e, &rep);
            }
            ExcerptHunk {
                source_lines: win_start..win_end,
                buffer_lines: 0..0,
                initial_lines: split_lines_owned(&preview),
                included: true,
            }
        })
        .collect()
}
