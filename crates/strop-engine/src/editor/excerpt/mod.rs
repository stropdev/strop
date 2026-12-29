//! Unified multi-file `ExcerptSet` buffer engine operations (`#1180`, `#1194`,
//! `#74`, `#85`, `docs/specs/excerpt-set.md`).
//!
//! Implemented as free functions taking `&mut Editor` / `&Editor` to keep
//! `Editor` impl blocks bounded and modular. All disk reads and atomic stores
//! go through `editor.files.filesystem.local()` (`LocalFsPort`) so `strop-engine`
//! stays strictly `effects = []` in `tauten.toml`.

mod commit;
#[cfg(test)]
mod tests;

pub(crate) use commit::{commit_excerpt_set, redo_excerpt_cohort, undo_excerpt_cohort};
use commit::{display_path_for, reply_apply_edit, snapshot_target};

use std::collections::BTreeMap;
use std::path::PathBuf;

use strop_core::id::{DocumentId, LineIndex};
use strop_core::workspace::ResourceLocation;
use strop_core::{Buffer, Range};
use strop_lsp::{PositionEncoding, ServerEdit, ServerId};

use super::collections::ExcerptRefusal;
use super::document::Document;
use super::Editor;
use crate::reducers::collect::excerpt_set::{hunks_from_byte_edits, split_lines_owned};
pub use crate::reducers::collect::excerpt_set::{
    ByteEdit, CohortFileSnapshot, CohortReceipt, ExcerptHunk, ExcerptOrigin, ExcerptSet,
    FileByteEdits, FileCommitPlan, FileExcerpts,
};
use crate::view::rows::collection::{CollectionRow, CollectionRowInfo};

/// Open an already-built `ExcerptSet` in an editable output buffer and focus it.
pub fn open_excerpt_set(editor: &mut Editor, mut set: ExcerptSet) -> Result<DocumentId, String> {
    if set.files.is_empty() {
        return Err("nothing to review: no excerpt files".into());
    }
    let text = set.render_buffer_text();
    let name = format!("excerpt: {}", set.title);
    let mut document = Document::output(Buffer::from_text(""));
    document.meta().clear_readonly();
    document.meta().set_name(Some(name));
    if !editor.world.docs.is_empty() {
        let origin = editor.jump_record();
        document.set_return_point(origin);
    }
    let id = editor
        .insert_document(document)
        .map_err(|_| "document identity space exhausted".to_owned())?;
    let hunks = set.included_hunk_count();
    let files = set.files.len();
    let first_body_line = set
        .files
        .first()
        .and_then(|f| f.hunks.first())
        .map_or(0, |h| h.buffer_lines.start);
    set.internal_write = true;
    editor.collect.excerpts.insert(id, set);
    let replaced = editor.replace_system(id, &text);
    if let Some(entry) = editor.collect.excerpts.get_mut(&id) {
        entry.internal_write = false;
    }
    replaced.map_err(|e| format!("excerpt render failed: {e}"))?;
    editor.drop_stale_scratch(id);
    editor.push_jump();
    editor.switch_to(id);
    let head = editor.buf().line_start(first_body_line);
    editor.set_head(head);
    editor.clamp_cursor();
    editor.place_jump_target();
    editor.world.message = format!(
        "excerpt: {hunks} hunk(s) in {files} file(s) — :w apply, x toggle skip, gf open, q discard"
    );
    Ok(id)
}

/// Build and open a unified `ExcerptSet` for project replace / code-action /
/// multi-file byte-edit plans with replacement text pre-applied (`#967`).
pub fn open_replace_excerpt_set(
    editor: &mut Editor,
    title: impl Into<String>,
    file_edits: Vec<FileByteEdits>,
    context: usize,
) -> Result<DocumentId, String> {
    let files = build_files_from_byte_edits(editor, file_edits, context)?;
    let set = ExcerptSet::new(ExcerptOrigin::ReplacePreview, title, files);
    open_excerpt_set(editor, set)
}

/// Build and open a unified `ExcerptSet` from search or `ctl collect` line hits
/// `(location, 0-based line)`.
pub fn open_search_excerpt_set(
    editor: &mut Editor,
    origin: ExcerptOrigin,
    title: impl Into<String>,
    hits: Vec<(ResourceLocation, usize)>,
    context: usize,
) -> Result<DocumentId, String> {
    let mut grouped: BTreeMap<PathBuf, (ResourceLocation, Vec<usize>)> = BTreeMap::new();
    for (location, line) in hits {
        grouped
            .entry(location.path.clone())
            .or_insert_with(|| (location, Vec::new()))
            .1
            .push(line);
    }
    let mut files = Vec::new();
    for (_, (location, mut lines)) in grouped {
        lines.sort_unstable();
        lines.dedup();
        let (doc_id, base_revision, base_bytes) = snapshot_target(editor, &location)?;
        let all_lines = split_lines_owned(&base_bytes);
        let total = all_lines.len().max(1);
        let hunks = build_line_window_hunks(&all_lines, &lines, total, context);
        if hunks.is_empty() {
            continue;
        }
        files.push(FileExcerpts {
            display_path: display_path_for(editor, &location),
            location,
            document: doc_id,
            base_revision,
            base_bytes,
            included: true,
            seam_line: 0,
            hunks,
        });
    }
    let set = ExcerptSet::new(origin, title, files);
    open_excerpt_set(editor, set)
}

/// Handle server-initiated LSP `workspace/applyEdit` (`#74`, `EXCERPT-3`).
/// Routes every server edit through ONE `ExcerptSet` review buffer and replies
/// with the user's real decision on `:w` (apply) or `q` / refusal (reject).
pub(crate) fn open_server_apply_edit(
    editor: &mut Editor,
    server: ServerId,
    request_id: u64,
    encoding: PositionEncoding,
    label: Option<String>,
    edits: Vec<(ResourceLocation, Vec<ServerEdit>)>,
) {
    if edits.is_empty() {
        reply_apply_edit(
            editor,
            server,
            request_id,
            false,
            Some("workspace/applyEdit contained no edits".into()),
        );
        editor.world.message = "lsp: workspace/applyEdit had no edits".into();
        return;
    }
    let resolved_files = match resolve_server_apply_files(editor, encoding, edits) {
        Ok(files) => files,
        Err(reason) => {
            reply_apply_edit(editor, server, request_id, false, Some(reason.clone()));
            editor.world.message = format!("lsp: workspace/applyEdit refused — {reason}");
            return;
        }
    };
    let title = label.unwrap_or_else(|| "lsp workspace/applyEdit".into());
    let set = ExcerptSet::new(ExcerptOrigin::LspWorkspaceEdit, title, resolved_files)
        .with_server_apply_edit(server, request_id);
    if let Err(reason) = open_excerpt_set(editor, set) {
        reply_apply_edit(editor, server, request_id, false, Some(reason.clone()));
        editor.world.message = format!("lsp: workspace/applyEdit refused — {reason}");
    }
}

/// Included hunk count when `doc` is an `ExcerptSet` buffer (drives the
/// `EXCERPT` bottom key row, `#1194`).
pub(crate) fn active_included_hunks(editor: &Editor, doc: DocumentId) -> Option<usize> {
    editor
        .collect
        .excerpts
        .get(&doc)
        .map(ExcerptSet::included_hunk_count)
}

/// Check whether a user edit to `doc` stays inside an editable excerpt body
/// (`EXCERPT-1` via `strop_kernel::excerpt::admits`).
pub(crate) fn admit_edit(
    editor: &Editor,
    doc: DocumentId,
    start: usize,
    end: usize,
    text: &str,
) -> Result<(), ExcerptRefusal> {
    let Some(set) = editor.collect.excerpts.get(&doc) else {
        return Ok(());
    };
    let buf = editor.doc(doc).buf();
    if set.admits_edit(buf, start, end, text) {
        Ok(())
    } else {
        Err(ExcerptRefusal::Chrome)
    }
}

/// Remap live hunk & seam line indices after an admitted user edit changed
/// lines inside an `ExcerptSet` buffer.
pub(crate) fn remap_after_edit(
    editor: &mut Editor,
    doc: DocumentId,
    changes: &[strop_core::Change],
) {
    let Some(set) = editor.collect.excerpts.get_mut(&doc) else {
        return;
    };
    if set.internal_write {
        return;
    }
    for change in changes {
        let delta = change.edit.new_end_point.0 as isize - change.edit.old_end_point.0 as isize;
        set.remap_lines_after_edit(change.edit.start_point.0, delta);
    }
}

/// `x` on a file seam header toggles `[x]` ↔ `[ ]` and updates the `:w apply N`
/// count (`#1194`). Returns `false` on excerpt body lines so normal Vim `x`
/// still deletes characters inside editable excerpts.
pub(crate) fn toggle_skip_at_cursor(editor: &mut Editor) -> bool {
    let doc = editor.current();
    let line = editor.buf().line_of(editor.head());
    let updated = {
        let Some(set) = editor.collect.excerpts.get_mut(&doc) else {
            return false;
        };
        set.toggle_seam_at(line)
    };
    let Some((seam_line, new_text)) = updated else {
        return false;
    };
    let start = editor.buf().line_start(seam_line);
    let end = editor.buf().line_end(seam_line);
    if let Some(set) = editor.collect.excerpts.get_mut(&doc) {
        set.internal_write = true;
    }
    let _ = editor.generate(doc, Range::charwise(start, end), &new_text);
    if let Some(set) = editor.collect.excerpts.get_mut(&doc) {
        set.internal_write = false;
        let hunks = set.included_hunk_count();
        editor.world.message = format!("excerpt: {hunks} hunk(s) selected for :w apply");
    }
    true
}

/// `gf` inside an `ExcerptSet` opens or jumps to the target file at the exact
/// source line (`#1194`).
pub(crate) fn jump_to_source_at_cursor(editor: &mut Editor) {
    let doc = editor.current();
    let line = editor.buf().line_of(editor.head());
    let target = editor.collect.excerpts.get(&doc).and_then(|set| {
        let (fi, src_line) = set.source_line_at(line)?;
        let file = set.files.get(fi)?;
        Some((file.document, file.location.clone(), src_line))
    });
    let Some((open_doc, location, src_line)) = target else {
        editor.world.message = "no file under cursor".into();
        return;
    };
    if let Some(target_doc) = open_doc.filter(|id| editor.world.docs.get(*id).is_some()) {
        editor.push_jump();
        editor.switch_to(target_doc);
        let max_line = editor.buf().last_content_line();
        let at = editor.buf().line_start(src_line.min(max_line));
        editor.set_head(at);
        editor.clamp_cursor();
        editor.place_jump_target();
        return;
    }
    if let Some(path) = location.local_path() {
        editor.request_open(
            path.to_path_buf(),
            super::io::OpenIntent::AtLine {
                line: LineIndex::new(src_line),
                readonly: false,
            },
        );
    } else {
        editor.world.message = format!("cannot open remote target {}", location.label());
    }
}

/// `q` discards an `ExcerptSet` buffer, replying `applied: false` to any
/// pending LSP `workspace/applyEdit` request (`#74`).
pub(crate) fn discard_excerpt_set(editor: &mut Editor) {
    let doc = editor.current();
    forget_excerpt_set(editor, doc, "discarded by user");
    editor.close_pane_or_buffer(true);
}

/// Clean up `ExcerptSet` state when a buffer closes for any reason.
pub(crate) fn forget_excerpt_set(editor: &mut Editor, doc: DocumentId, reason: &str) {
    if let Some(set) = editor.collect.excerpts.remove(&doc) {
        if let Some((server, req_id)) = set.server_apply_edit {
            reply_apply_edit(editor, server, req_id, false, Some(reason.to_owned()));
        }
    }
}

/// Typed row role for `strop-view` rendering (`#1194`).
pub(crate) fn row_info(editor: &Editor, doc: DocumentId, line: usize) -> Option<CollectionRowInfo> {
    let set = editor.collect.excerpts.get(&doc)?;
    let caret_line = if doc == editor.current() {
        editor.buf().line_of(editor.head())
    } else {
        usize::MAX
    };
    let active_file = set.file_at_line(caret_line);
    let line_file = set.file_at_line(line);
    let block_active = active_file.is_some() && active_file == line_file;

    if let Some(file) = set.files.iter().find(|f| f.seam_line == line) {
        return Some(CollectionRowInfo {
            kind: CollectionRow::ExcerptSeam {
                included: file.included,
            },
            source: None,
            source_matches: Vec::new(),
            block_active,
            hits: file.hunks.len(),
            source_dirty: file
                .document
                .and_then(|id| editor.world.docs.get(id))
                .is_some_and(|d| d.buf().is_dirty()),
            source_readonly: file
                .document
                .and_then(|id| editor.world.docs.get(id))
                .is_some_and(|d| d.buf().readonly),
        });
    }
    let kind = if set
        .files
        .iter()
        .any(|f| f.hunks.iter().any(|h| h.buffer_lines.contains(&line)))
    {
        CollectionRow::Body
    } else if editor.doc(doc).buf().line_text(line) == "···" {
        CollectionRow::Gap
    } else {
        CollectionRow::Blank
    };
    Some(CollectionRowInfo {
        kind,
        source: None,
        source_matches: Vec::new(),
        block_active,
        hits: 0,
        source_dirty: false,
        source_readonly: false,
    })
}

/// 1-based source line number for `ExcerptSet` body rows (`None` for seam/gap/blank chrome).
pub(crate) fn source_lineno(
    editor: &Editor,
    doc: DocumentId,
    line: usize,
) -> Option<Option<usize>> {
    let set = editor.collect.excerpts.get(&doc)?;
    for file in &set.files {
        for hunk in &file.hunks {
            if hunk.buffer_lines.contains(&line) {
                let offset = line - hunk.buffer_lines.start;
                return Some(Some(hunk.source_lines.start + offset + 1));
            }
        }
    }
    Some(None)
}

fn resolve_server_apply_files(
    editor: &Editor,
    encoding: PositionEncoding,
    edits: Vec<(ResourceLocation, Vec<ServerEdit>)>,
) -> Result<Vec<FileExcerpts>, String> {
    let mut resolved = Vec::new();
    for (location, server_edits) in edits {
        let (doc_id, base_revision, base_bytes) = snapshot_target(editor, &location)
            .map_err(|_| format!("cannot read target {}", location.label()))?;
        let buf = Buffer::from_text(&base_bytes);
        let mut byte_edits = Vec::with_capacity(server_edits.len());
        for edit in &server_edits {
            let start = strop_lsp::checked_byte_offset(buf.text(), edit.start, encoding)
                .map_err(|_| format!("out-of-range edit start in {}", location.label()))?;
            let end = strop_lsp::checked_byte_offset(buf.text(), edit.end, encoding)
                .map_err(|_| format!("out-of-range edit end in {}", location.label()))?;
            if start > end {
                return Err(format!("inverted edit range in {}", location.label()));
            }
            byte_edits.push((start.get(), end.get(), edit.new_text.clone()));
        }
        let hunks = hunks_from_byte_edits(&base_bytes, &byte_edits, 1);
        if hunks.is_empty() {
            continue;
        }
        resolved.push(FileExcerpts {
            display_path: display_path_for(editor, &location),
            location,
            document: doc_id,
            base_revision,
            base_bytes,
            included: true,
            seam_line: 0,
            hunks,
        });
    }
    Ok(resolved)
}

fn build_files_from_byte_edits(
    editor: &Editor,
    file_edits: Vec<FileByteEdits>,
    context: usize,
) -> Result<Vec<FileExcerpts>, String> {
    let mut files = Vec::new();
    for (location, edits) in file_edits {
        let (doc_id, base_revision, base_bytes) = snapshot_target(editor, &location)?;
        let hunks = hunks_from_byte_edits(&base_bytes, &edits, context);
        if hunks.is_empty() {
            continue;
        }
        files.push(FileExcerpts {
            display_path: display_path_for(editor, &location),
            location,
            document: doc_id,
            base_revision,
            base_bytes,
            included: true,
            seam_line: 0,
            hunks,
        });
    }
    Ok(files)
}

fn build_line_window_hunks(
    all_lines: &[String],
    hit_lines: &[usize],
    total: usize,
    context: usize,
) -> Vec<ExcerptHunk> {
    let mut windows: Vec<(usize, usize)> = Vec::new();
    for &line in hit_lines {
        let start = line.saturating_sub(context);
        let end = (line + 1 + context).min(total);
        if let Some(last) = windows.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        windows.push((start, end));
    }
    windows
        .into_iter()
        .map(|(start, end)| {
            let slice_end = end.min(all_lines.len());
            let slice_start = start.min(slice_end);
            ExcerptHunk {
                source_lines: start..end,
                buffer_lines: 0..0,
                initial_lines: all_lines[slice_start..slice_end].to_vec(),
                included: true,
            }
        })
        .collect()
}
