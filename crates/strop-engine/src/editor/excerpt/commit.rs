//! Atomic revision-checked commit and single-step cross-file cohort undo/redo
//! for unified `ExcerptSet` buffers (`EXCERPT-1`, `EXCERPT-2`, `EXCERPT-3`, `#85`).

use std::path::PathBuf;

use sha2::Digest;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::CancelToken;
use strop_core::workspace::operation::{
    CopyVersion, OperationIntent, OperationKind, StepOutcome, StorePolicy,
};
use strop_core::workspace::ResourceLocation;
use strop_core::{DiskStamp, Range, Replacement, SaveReceipt};
use strop_lsp::ServerId;

use super::super::transact::{Change, Origin, Travel};
use super::super::Editor;
use crate::reducers::collect::excerpt_set::{CohortFileSnapshot, CohortReceipt, FileCommitPlan};

/// `:w` on an `ExcerptSet` buffer (`EXCERPT-1`, `EXCERPT-2`, `EXCERPT-3`, `#85`).
/// Verifies EVERY target file's revision/disk baseline before mutating ANY file.
pub(crate) fn commit_excerpt_set(editor: &mut Editor, close: bool) {
    let doc = editor.current();
    let (plans, server_apply) = {
        let Some(set) = editor.collect.excerpts.get(&doc) else {
            return;
        };
        (
            set.compute_commit_plans(editor.doc(doc).buf()),
            set.server_apply_edit,
        )
    };
    if plans.is_empty() {
        reject_server_apply(editor, doc, server_apply, "no included changes to apply");
        editor.world.message = "excerpt: no included changes to apply".into();
        return;
    }
    if let Err(conflict) = verify_commit_plans(editor, &plans) {
        reject_server_apply(editor, doc, server_apply, &conflict);
        editor.world.message = format!("excerpt commit aborted — {conflict}");
        return;
    }
    let mut snapshots = Vec::with_capacity(plans.len());
    let mut total_hunks = 0usize;
    for plan in plans {
        match apply_single_plan(editor, &plan) {
            Ok(snapshot) => {
                total_hunks += plan.hunks_applied;
                snapshots.push(snapshot);
            }
            Err(error) => {
                reject_server_apply(editor, doc, server_apply, &error);
                editor.world.message = format!("excerpt write failed — {error}");
                return;
            }
        }
    }
    let file_count = snapshots.len();
    if let Some(set) = editor.collect.excerpts.get_mut(&doc) {
        for snap in &snapshots {
            if let Some(file) = set.files.get_mut(snap.file_index) {
                file.base_bytes = snap.after_bytes.clone();
                file.base_revision = snap.after_revision;
            }
        }
        set.server_apply_edit = None;
        set.last_cohort = Some(CohortReceipt {
            files: snapshots,
            hunks_applied: total_hunks,
        });
        set.last_undone = None;
    }
    if let Some((server, req_id)) = server_apply {
        reply_apply_edit(editor, server, req_id, true, None);
    }
    editor.world.message =
        format!("applied {total_hunks} hunk(s) across {file_count} file(s) — u undoes cohort");
    if close {
        editor.close_pane_or_buffer(true);
    }
}

/// `u` on a committed `ExcerptSet` restores every open and originally-closed
/// file in one atomic step without stranding ghost buffers (`EXCERPT-2`, `#85`).
pub(crate) fn undo_excerpt_cohort(editor: &mut Editor) -> bool {
    let doc = editor.current();
    let Some(receipt) = editor
        .collect
        .excerpts
        .get(&doc)
        .and_then(|set| set.last_cohort.clone())
    else {
        return false;
    };
    if let Err(conflict) = verify_cohort_state(editor, &receipt.files, true) {
        editor.world.message = format!("excerpt undo refused — {conflict}");
        return true;
    }
    let mut updated_revs: Vec<(usize, Option<BufferRevision>, String)> = Vec::new();
    for snap in &receipt.files {
        let rev = match restore_snapshot(editor, snap, true) {
            Ok(rev) => rev,
            Err(error) => {
                editor.world.message = format!("excerpt undo failed — {error}");
                return true;
            }
        };
        updated_revs.push((snap.file_index, rev, snap.before_bytes.clone()));
    }
    let count = receipt.files.len();
    if let Some(set) = editor.collect.excerpts.get_mut(&doc) {
        for (fi, rev, bytes) in updated_revs {
            if let Some(file) = set.files.get_mut(fi) {
                file.base_revision = rev;
                file.base_bytes = bytes;
            }
        }
        set.last_undone = set.last_cohort.take();
    }
    editor.world.message = format!("undid cohort across {count} file(s) — Ctrl-R redoes");
    true
}

/// `Ctrl-R` on an undone `ExcerptSet` re-applies the cohort in one step (`EXCERPT-2`).
pub(crate) fn redo_excerpt_cohort(editor: &mut Editor) -> bool {
    let doc = editor.current();
    let Some(mut receipt) = editor
        .collect
        .excerpts
        .get(&doc)
        .and_then(|set| set.last_undone.clone())
    else {
        return false;
    };
    if let Err(conflict) = verify_cohort_state(editor, &receipt.files, false) {
        editor.world.message = format!("excerpt redo refused — {conflict}");
        return true;
    }
    let mut updated_revs: Vec<(usize, Option<BufferRevision>, String)> = Vec::new();
    for snap in &mut receipt.files {
        let rev = match restore_snapshot(editor, snap, false) {
            Ok(rev) => rev,
            Err(error) => {
                editor.world.message = format!("excerpt redo failed — {error}");
                return true;
            }
        };
        snap.after_revision = rev;
        updated_revs.push((snap.file_index, rev, snap.after_bytes.clone()));
    }
    let count = receipt.files.len();
    if let Some(set) = editor.collect.excerpts.get_mut(&doc) {
        for (fi, rev, bytes) in updated_revs {
            if let Some(file) = set.files.get_mut(fi) {
                file.base_revision = rev;
                file.base_bytes = bytes;
            }
        }
        set.last_undone = None;
        set.last_cohort = Some(receipt);
    }
    editor.world.message = format!("redid cohort across {count} file(s)");
    true
}

pub(super) fn snapshot_target(
    editor: &Editor,
    location: &ResourceLocation,
) -> Result<(Option<DocumentId>, Option<BufferRevision>, String), String> {
    if let Some(doc_id) = find_open_document(editor, location) {
        let buf = editor.doc(doc_id).buf();
        return Ok((Some(doc_id), Some(buf.revision()), buf.text().to_string()));
    }
    let bytes = read_local_bytes(editor, location)?;
    Ok((None, None, bytes))
}

pub(super) fn display_path_for(editor: &Editor, location: &ResourceLocation) -> String {
    if let Some(path) = location.local_path() {
        if let Ok(rel) = path.strip_prefix(&editor.world.cwd) {
            return rel.display().to_string();
        }
        return path.display().to_string();
    }
    location.label()
}

pub(super) fn reply_apply_edit(
    editor: &Editor,
    server: ServerId,
    request_id: u64,
    applied: bool,
    failure_reason: Option<String>,
) {
    if let Some(client) = editor.lsp_live_client(server) {
        client.reply_apply_edit(request_id, applied, failure_reason);
    }
}

fn reject_server_apply(
    editor: &mut Editor,
    doc: DocumentId,
    server_apply: Option<(ServerId, u64)>,
    reason: &str,
) {
    if let Some((server, req_id)) = server_apply {
        if let Some(set) = editor.collect.excerpts.get_mut(&doc) {
            set.server_apply_edit = None;
        }
        reply_apply_edit(editor, server, req_id, false, Some(reason.to_owned()));
    }
}

fn find_open_document(editor: &Editor, location: &ResourceLocation) -> Option<DocumentId> {
    for (id, doc) in editor.world.docs.iter() {
        if let Some(target) = doc
            .file_target(&editor.world.cwd)
            .and_then(|t| t.resource_location())
        {
            if &target == location {
                return Some(id);
            }
        }
        if let Some(local_path) = location.local_path() {
            if doc
                .buf()
                .path
                .as_deref()
                .is_some_and(|p| editor.world.cwd.join(p) == local_path)
            {
                return Some(id);
            }
        }
    }
    None
}

fn read_local_bytes(editor: &Editor, location: &ResourceLocation) -> Result<String, String> {
    if location.local_path().is_none() {
        return Err(format!(
            "remote target {} cannot be read synchronously",
            location.label()
        ));
    }
    let (cancel, _handle) = CancelToken::standalone();
    let read = editor
        .files
        .filesystem
        .local()
        .read(&cancel, location, strop_core::fs::Limits::DOCUMENT)
        .map_err(|e| format!("read {}: {e}", location.label()))?
        .ok_or_else(|| format!("target missing on disk: {}", location.label()))?;
    Ok(read.rope.to_string())
}

fn write_local_bytes(
    editor: &Editor,
    location: &ResourceLocation,
    content: &str,
) -> Result<(PathBuf, Option<DiskStamp>), String> {
    let Some(path) = location.local_path() else {
        return Err(format!(
            "remote target {} is unsupported in synchronous excerpt store",
            location.label()
        ));
    };
    let local = editor.files.filesystem.local();
    let canonical = local
        .canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf());
    let digest: [u8; 32] = sha2::Sha256::digest(content.as_bytes()).into();
    let intent = OperationIntent {
        kind: OperationKind::Store,
        source: None,
        destination: Some(ResourceLocation::local(canonical.clone())),
        copy_version: CopyVersion::Stored,
        expected_content: Some(digest),
        store: Some(StorePolicy {
            baseline: None,
            baseline_object: None,
            baseline_attributes: None,
            baseline_content: None,
            force: true,
            expect_absent: false,
            displayed: None,
        }),
    };
    let (cancel, _handle) = CancelToken::standalone();
    let prepared = local
        .prepare_store(&cancel, intent, &editor.files.filesystem.environment)
        .map_err(|e| format!("prepare write {}: {e}", location.label()))?;
    let receipt = local.apply_store(&cancel, prepared, ropey::Rope::from_str(content));
    match receipt.outcome {
        StepOutcome::Committed {
            destination_after, ..
        } => {
            let stamp = destination_after
                .as_ref()
                .and_then(super::super::io::open::disk_stamp)
                .map(|s| DiskStamp {
                    content: Some(digest),
                    ..s
                });
            Ok((canonical, stamp))
        }
        StepOutcome::Refused(failure) => Err(format!("write {}: {failure}", location.label())),
        StepOutcome::Cancelled { .. } => Err(format!("write {}: cancelled", location.label())),
        StepOutcome::Unconfirmed { detail, .. } => {
            Err(format!("write {} unconfirmed: {detail}", location.label()))
        }
    }
}

fn verify_commit_plans(editor: &Editor, plans: &[FileCommitPlan]) -> Result<(), String> {
    for plan in plans {
        if let Some(doc_id) = plan.document {
            let Some(doc) = editor.world.docs.get(doc_id) else {
                return Err(format!("{} was closed before commit", plan.display_path));
            };
            if doc.buf().readonly {
                return Err(format!("{} is read-only", plan.display_path));
            }
            if Some(doc.buf().revision()) != plan.base_revision {
                return Err(format!(
                    "{} changed since excerpt was built (revision conflict)",
                    plan.display_path
                ));
            }
        } else {
            let current = read_local_bytes(editor, &plan.location)?;
            if current != plan.base_bytes {
                return Err(format!(
                    "{} changed on disk since excerpt was built",
                    plan.display_path
                ));
            }
        }
    }
    Ok(())
}

fn apply_single_plan(
    editor: &mut Editor,
    plan: &FileCommitPlan,
) -> Result<CohortFileSnapshot, String> {
    let after_revision = if let Some(doc_id) = plan.document {
        let base_rev = plan
            .base_revision
            .ok_or_else(|| format!("missing base revision for {}", plan.display_path))?;
        let end = editor.doc(doc_id).buf().len_bytes();
        let committed = editor
            .apply(
                doc_id,
                base_rev,
                vec![Replacement::new(
                    Range::charwise(0, end),
                    plan.next_bytes.clone(),
                )],
                false,
            )
            .map_err(|e| format!("apply {}: {e}", plan.display_path))?;
        sync_open_doc_to_disk(editor, doc_id, &plan.location, &plan.next_bytes)?;
        Some(committed.revision)
    } else {
        write_local_bytes(editor, &plan.location, &plan.next_bytes)?;
        None
    };
    Ok(CohortFileSnapshot {
        file_index: plan.file_index,
        location: plan.location.clone(),
        display_path: plan.display_path.clone(),
        document: plan.document,
        was_open: plan.document.is_some(),
        before_bytes: plan.base_bytes.clone(),
        after_bytes: plan.next_bytes.clone(),
        after_revision,
    })
}

fn sync_open_doc_to_disk(
    editor: &mut Editor,
    doc_id: DocumentId,
    location: &ResourceLocation,
    content: &str,
) -> Result<(), String> {
    let Some(path) = location.local_path() else {
        return Ok(());
    };
    let origin = editor.doc(doc_id).buf().path.clone();
    if origin.is_none() {
        return Ok(());
    }
    let (canonical, stamp) = write_local_bytes(editor, location, content)?;
    let rev = editor.doc(doc_id).buf().revision();
    let receipt = SaveReceipt::from_store(origin, path.to_path_buf(), canonical, rev, stamp);
    if let Some(doc) = editor.world.docs.get_mut(doc_id) {
        doc.meta().accept_save(receipt);
        doc.external_change = None;
    }
    Ok(())
}

fn verify_cohort_state(
    editor: &Editor,
    snapshots: &[CohortFileSnapshot],
    expect_after: bool,
) -> Result<(), String> {
    for snap in snapshots {
        if let Some(doc_id) = snap.document {
            let Some(doc) = editor.world.docs.get(doc_id) else {
                return Err(format!("{} was closed", snap.display_path));
            };
            let expected = if expect_after {
                &snap.after_bytes
            } else {
                &snap.before_bytes
            };
            if doc.buf().text() != expected.as_str() {
                return Err(format!("{} has newer edits", snap.display_path));
            }
        } else {
            let current = read_local_bytes(editor, &snap.location)?;
            let expected = if expect_after {
                &snap.after_bytes
            } else {
                &snap.before_bytes
            };
            if current != *expected {
                return Err(format!("{} changed on disk", snap.display_path));
            }
        }
    }
    Ok(())
}

fn restore_snapshot(
    editor: &mut Editor,
    snap: &CohortFileSnapshot,
    undo: bool,
) -> Result<Option<BufferRevision>, String> {
    let target_bytes = if undo {
        &snap.before_bytes
    } else {
        &snap.after_bytes
    };
    if let Some(doc_id) = snap.document {
        let base_rev = editor.doc(doc_id).buf().revision();
        let travel = if undo { Travel::Undo } else { Travel::Redo };
        let committed = editor
            .transact(doc_id, base_rev, Change::Travel(travel), Origin::History)
            .map_err(|e| format!("history restore {}: {e}", snap.display_path))?;
        sync_open_doc_to_disk(editor, doc_id, &snap.location, target_bytes)?;
        Ok(Some(committed.revision))
    } else {
        write_local_bytes(editor, &snap.location, target_bytes)?;
        Ok(None)
    }
}
