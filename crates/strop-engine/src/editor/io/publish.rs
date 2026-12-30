//! Publication of a completed read into the editor.
use super::{Editor, FileTarget, OpenDestination, OpenIntent, OpenKey, Opened};
use crate::editor::picker::walk::Visit;
use strop_core::id::DocumentId;
use strop_core::worker::{Completion, Failure, FailureKind, Outcome};
use strop_core::workspace::ResourceLocation;

impl Editor {
    pub(super) fn open_done(&mut self, completion: Completion<OpenKey, Opened>) {
        let request = completion.ticket.request;
        if !self.end_engine_ticket(request, &completion.outcome) {
            return;
        }
        if self.files.io.open.get(&request) != Some(&completion.ticket.key) {
            return;
        }
        let Some(key) = self.files.io.open.remove(&request) else {
            return;
        };
        let visit = self
            .files
            .io
            .navigation
            .take_if(|nav| nav.request == request)
            .and_then(|nav| nav.visit);
        if !self.open_fresh(&key, visit.as_ref()) {
            return;
        }
        match completion.outcome {
            Outcome::Success(opened) => publish(self, key, visit, opened),
            Outcome::Failed { failure, .. } => open_failed(self, key, visit, failure),
            Outcome::Cancelled(_) => {}
        }
    }
}

fn publish(editor: &mut Editor, key: OpenKey, visit: Option<Visit>, mut opened: Opened) {
    if matches!(key.intent, OpenIntent::Refresh) {
        editor.finish_refresh(key.origin, opened.document);
        return;
    }
    if matches!(key.intent, OpenIntent::Jump(_))
        && (opened.canonical != key.path || !opened.document.matches_target(&key.path))
    {
        editor.world.message = "jump target changed — reopen the list".into();
        return;
    }
    if !editor.cur().matches_target(&opened.canonical) {
        opened.document.set_return_point(editor.jump_record());
    }
    let existing = editor.existing_target(&opened.canonical);
    // A canonical alias may have been edited since the read.
    // Check the rope that will actually receive the cursor before
    // inserting a document or dropping the pristine scratch.
    let target = existing.map_or(&opened.document, |id| editor.doc(id));
    let admitted = match &visit {
        Some(visit) => visit.admits(target, &key.intent),
        None => !matches!(key.intent, OpenIntent::SearchHit(_)),
    };
    if !admitted {
        refuse_landing(editor, &key, visit);
        return;
    }
    if existing.is_some() && matches!(key.intent, OpenIntent::Symbol { buffer: None, .. }) {
        editor.world.message = "symbol target opened while loading — reopen the list".into();
        return;
    }
    let published = match existing {
        Some(id) => adopt_existing(editor, id, opened.document),
        None => admit(editor, &key, opened.document),
    };
    let Some(id) = published else {
        return;
    };
    editor.world.message.clear();
    let user_open = matches!(
        key.intent,
        OpenIntent::Switch { .. } | OpenIntent::Split { .. } | OpenIntent::Tab
    );
    editor.finish_open(id, key.intent, key.destination, visit);
    if editor.current() == id
        && matches!(&key.path, FileTarget::Local(_))
        && user_open
        && matches!(editor.cur().source, super::super::DocumentSource::File)
        && editor.buf().disk_stamp().is_none()
    {
        // Vim's `"name" [New]`: the path did not exist, so an
        // empty buffer was opened and only `:w` creates it.
        editor.world.message = format!("\"{}\" [new file]", editor.cur().label(&editor.world.cwd));
    }
}

/// The loaded text no longer holds what the request named: a walk moves on,
/// anything else says so.
fn refuse_landing(editor: &mut Editor, key: &OpenKey, visit: Option<Visit>) {
    if let Some(step) = visit.filter(Visit::can_skip) {
        step.next(editor);
    } else if matches!(key.intent, OpenIntent::SearchHit(_)) {
        editor.world.message = format!(
            "{}: search hit changed; refresh Search before opening it",
            key.path
        );
    } else {
        editor.world.message = "location changed — reopen the list".into();
    }
}

/// The document is already open; a directory view takes the new listing.
fn adopt_existing(
    editor: &mut Editor,
    id: DocumentId,
    loaded: crate::world::document::Document,
) -> Option<DocumentId> {
    if editor.doc(id).directory_metadata_ref().is_some() {
        if let Err(error) = editor.publish_source_snapshot(id, loaded) {
            editor.world.message = error.to_string();
            return None;
        }
    }
    Some(id)
}

/// A first remote open selects its exact directory (or file parent), never
/// one mutable root per endpoint.
fn workspace_root(document: &crate::world::document::Document) -> Option<ResourceLocation> {
    document
        .remote_metadata()
        .map(|source| {
            ResourceLocation::remote(
                source.file.endpoint().clone(),
                source
                    .file
                    .path()
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new("/"))
                    .to_path_buf(),
            )
        })
        .or_else(|| {
            document
                .directory_metadata_ref()
                .map(|directory| directory.location.clone())
        })
}

/// Make a freshly read document part of the world.
fn admit(
    editor: &mut Editor,
    key: &OpenKey,
    mut document: crate::world::document::Document,
) -> Option<DocumentId> {
    // Background loads never steal the view: the
    // pristine scratch stays until a foreground
    // open or the built collection replaces it.
    let takes_focus = !matches!(key.intent, OpenIntent::CollectionSource { .. });
    let root =
        workspace_root(&document).filter(|root| editor.world.workspaces.resolve(root).is_none());
    if let Some(root) = root {
        if editor.select_root(root).is_err() {
            identity_exhausted(editor, key);
            return None;
        }
    }
    // Identity admission is the last fallible
    // step (0056 AR13): no view/mru state moves early.
    if !takes_focus {
        // On loan until the user takes it (0101 §6.1).
        document.loan = Some(document.buf().revision());
    }
    let Ok(id) = editor.insert_document(document) else {
        identity_exhausted(editor, key);
        return None;
    };
    if takes_focus
        && key.destination == OpenDestination::Current
        && !matches!(key.intent, OpenIntent::Jump(_))
    {
        editor.drop_stale_scratch(id);
    }
    editor.world.generation += 1;
    editor.world.mru.push(id);
    Some(id)
}

fn identity_exhausted(editor: &mut Editor, key: &OpenKey) {
    if let OpenIntent::CollectionSource { owner } = key.intent {
        editor.collection_source_ready(owner);
    }
    editor.world.message = format!("open {}: identity space exhausted", key.path);
}

fn open_failed(editor: &mut Editor, key: OpenKey, visit: Option<Visit>, failure: Failure) {
    if matches!(failure.kind, FailureKind::Io | FailureKind::InvalidInput) {
        if let Some(step) = visit.filter(Visit::can_skip) {
            step.next(editor);
            return;
        }
    }
    if let OpenIntent::CollectionSource { owner } = key.intent {
        editor.collection_source_ready(owner);
    }
    if let Some(source) = editor
        .world
        .docs
        .get_mut(key.origin)
        .and_then(|doc| doc.directory_metadata_mut())
    {
        source.stale = Some(failure.message.clone());
    }
    editor.world.message = format!("open {}: {}", key.path, failure.message);
}
