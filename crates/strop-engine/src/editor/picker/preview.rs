//! Picker preview: bounded worker-prepared ropes; open documents use their live
//! snapshots. Syntax belongs to the display-analysis actor, not the UI. Reads run as
//! worker requests — registration precedes launch, every miss is a
//! typed failure (never an empty success), and a failure never poisons
//! the path forever.

use std::path::Path;

use strop_core::worker::{self, CancelReason, FailureKind, Load, Outcome, Ticket};
use strop_picker::Payload;

use super::super::Editor;
use super::{PreviewKey, PreviewSource, PreviewTitle};
use crate::effect::{Class, Effect, FsJob, Job, Port, Reply, Scope};

/// Live delivery already owns a rope. Replay reconstructs the same pure snapshot
/// from the recorded text; no parser or filesystem access crosses this boundary.
#[derive(Debug, Clone)]
pub struct PreparedPreview {
    pub rope: ropey::Rope,
}
impl From<String> for PreparedPreview {
    fn from(text: String) -> Self {
        Self {
            rope: ropey::Rope::from_str(&text),
        }
    }
}
impl serde::Serialize for PreparedPreview {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.rope)
    }
}
impl<'de> serde::Deserialize<'de> for PreparedPreview {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

/// One exact witness check per source revision/dataset/selected hit. Replacement
/// typing and repaints must not compare a megabyte source line again.
pub(super) struct WitnessCheck {
    item: usize,
    dataset: u64,
    document: Option<(strop_core::id::DocumentId, strop_core::id::BufferRevision)>,
    path: Option<strop_core::workspace::ResourceLocation>,
    range: Option<strop_core::Range>,
}

/// A Search hit's preview range no longer witnessed by its source.
const SOURCE_CHANGED: &str = "source changed — refresh Search";

/// How the selected Search hit's range resolves in a preview source: an
/// answer, or a fresh witness check the `&mut` preparation path caches.
enum RangeResolution {
    Answer(Option<strop_core::Range>),
    Checked(WitnessCheck),
}

impl WitnessCheck {
    fn answer(&self) -> Result<Option<strop_core::Range>, &'static str> {
        self.range.map(Some).ok_or(SOURCE_CHANGED)
    }
}

/// What the selected picker item previews, resolved without side
/// effects. `resource` is the location the selection reads, when it
/// reads one: in-flight reads of any other location are superseded.
struct PreviewPlan {
    resource: Option<strop_core::workspace::ResourceLocation>,
    preview: Option<(PreviewTitle, Option<usize>, PreviewSource)>,
}

impl Editor {
    pub(super) fn selected_preview_path(&self) -> Option<strop_core::workspace::ResourceLocation> {
        let item = self.picker.as_ref()?.picker.current()?;
        self.preview_item_source(item).map(|(path, _)| path)
    }

    /// Readonly paint query: the same resolution as [`Self::picker_preview`],
    /// but an uncached read reports loading instead of registering and
    /// launching it. Preparation calls [`Self::picker_preview`] first.
    /// Lines the wheel scrolled the current item's preview from where it
    /// opens; another item opens at its own place.
    pub(crate) fn picker_preview_shift(&self) -> isize {
        let Some(glue) = self.picker.as_ref() else {
            return 0;
        };
        let item = glue
            .picker
            .rows
            .get(glue.picker.selected)
            .map(|row| row.item);
        match glue.preview_scroll.of {
            Some(of) if Some(of) == item => glue.preview_scroll.lines,
            _ => 0,
        }
    }

    /// Scroll the current item's preview `lines` down or up, stopping at the
    /// first line and the last. Returns whether there is a preview.
    pub(crate) fn scroll_picker_preview(
        &mut self,
        down: bool,
        lines: usize,
        visible: usize,
    ) -> bool {
        let Some((_, focus, source)) = self.picker_preview_cached() else {
            return false;
        };
        let rope = match source {
            PreviewSource::Buffer(document) => {
                self.docs.get(document).map(|doc| doc.buf().snapshot())
            }
            PreviewSource::Cached(path) => {
                self.previews().get(&path).map(|entry| entry.rope.clone())
            }
            PreviewSource::Loading | PreviewSource::Failed(_) | PreviewSource::Cancelled(_) => None,
        };
        let Some(rope) = rope else {
            return false;
        };
        // the shifted window's start is kept on the source, so the shift
        // never grows past it
        let top = crate::view::geometry::preview_window(&rope, focus, visible).start;
        let last = crate::view::geometry::preview_source_lines(&rope).saturating_sub(1);
        let lowest = isize::try_from(top).map_or(isize::MIN, isize::saturating_neg);
        let highest = isize::try_from(last.saturating_sub(top)).unwrap_or(isize::MAX);
        let step = isize::try_from(lines).unwrap_or(isize::MAX);
        let step = if down { step } else { step.saturating_neg() };
        let shift = self
            .picker_preview_shift()
            .saturating_add(step)
            .clamp(lowest, highest);
        if let Some(glue) = self.picker.as_mut() {
            let of = glue
                .picker
                .rows
                .get(glue.picker.selected)
                .map(|row| row.item);
            glue.preview_scroll = Scrolled { of, lines: shift };
        }
        true
    }

    pub(crate) fn picker_preview_cached(
        &self,
    ) -> Option<(PreviewTitle, Option<usize>, PreviewSource)> {
        self.preview_plan()?.preview
    }

    /// Preparation query: resolves like [`Self::picker_preview_cached`],
    /// supersedes other in-flight reads, and launches the bounded read a
    /// loading preview needs.
    pub(crate) fn picker_preview(
        &mut self,
    ) -> Option<(PreviewTitle, Option<usize>, PreviewSource)> {
        let picker = self.picker.as_ref()?.id;
        let plan = self.preview_plan()?;
        self.cancel_other_previews(picker, plan.resource.as_ref());
        match (plan.preview, plan.resource) {
            (Some((title, focus_line, PreviewSource::Loading)), Some(full)) => {
                if self.preview_ready(&full) {
                    Some((title, focus_line, PreviewSource::Cached(full)))
                } else {
                    Some((title, focus_line, PreviewSource::Loading))
                }
            }
            (preview, _) => preview,
        }
    }

    /// `None` without a picker or a current item; otherwise the plan.
    fn preview_plan(&self) -> Option<PreviewPlan> {
        let item = self.picker.as_ref()?.picker.current()?;
        let document = |document: strop_core::id::DocumentId, offset: Option<usize>| {
            let doc = self.docs.get(document)?;
            let line =
                offset.map(|offset| doc.buf().line_of(offset.min(doc.buf().len_bytes())) + 1);
            let title = document_title(doc, &self.cwd);
            Some((title, line, PreviewSource::Buffer(document)))
        };
        let (full, focus_line) = match &item.payload {
            Payload::Buffer(id) => {
                return Some(PreviewPlan {
                    resource: None,
                    preview: self
                        .docs
                        .get(*id)
                        .and_then(|_| document(*id, Some(self.buffer_landing(*id)))),
                })
            }
            Payload::Jump {
                document: id,
                offset,
            } if self.docs.get(*id).is_some() => {
                return Some(PreviewPlan {
                    resource: None,
                    preview: document(*id, Some(*offset)),
                });
            }
            _ => match self.preview_item_source(item) {
                Some(source) => source,
                None => {
                    return Some(PreviewPlan {
                        resource: None,
                        preview: None,
                    })
                }
            },
        };
        // 0050: the header identifies the file; the renderer makes the
        // path workspace-relative and keeps the authority its own segment.
        let title = PreviewTitle::of(&full);
        let source = match crate::files::FileTarget::from_location(&full) {
            Err(error) => PreviewSource::Failed(error.to_string()),
            Ok(target) => match self
                .docs
                .iter()
                .find(|(_, document)| document.matches_target(&target))
            {
                Some((document, _)) => PreviewSource::Buffer(document),
                None => match self.preview_loads.get(&full) {
                    Some(Load::Failed { failure, .. }) => {
                        PreviewSource::Failed(failure.message.clone())
                    }
                    Some(Load::Cancelled { reason, .. }) => PreviewSource::Cancelled(*reason),
                    _ if self.preview_load_ready(&full) => PreviewSource::Cached(full.clone()),
                    _ => PreviewSource::Loading,
                },
            },
        };
        Some(PreviewPlan {
            preview: Some((title, focus_line, source)),
            resource: Some(full),
        })
    }

    /// The cache serves only a preview this picker instance owns (0050):
    /// a respawned search never paints the previous instance's rows.
    fn preview_load_ready(&self, full: &strop_core::workspace::ResourceLocation) -> bool {
        let Some(picker) = self.picker.as_ref().map(|glue| glue.id) else {
            return false;
        };
        let key = PreviewKey {
            picker,
            path: full.clone(),
        };
        self.view.previews.contains_key(full)
            && matches!(
                self.preview_loads.get(full),
                Some(Load::Ready(owner)) if *owner == key
            )
    }

    /// The resource a file-backed item previews, with its focus line.
    /// Live document jumps already preview the actual buffer.
    fn preview_item_source(
        &self,
        item: &strop_picker::Item,
    ) -> Option<(strop_core::workspace::ResourceLocation, Option<usize>)> {
        match &item.payload {
            Payload::WorkspaceRoot(_)
            | Payload::RemoteDirectory(_)
            | Payload::RemoteConnect(_)
            | Payload::Buffer(_)
            | Payload::Action(_)
            | Payload::ProjectStatus(_)
            | Payload::IndentChoice(_)
            | Payload::ThemeChoice(_)
            | Payload::Branch(_) => None,
            Payload::Jump { document, offset } => {
                let entry = self.view().jumps.closed_jump(*document, *offset)?;
                Some((
                    entry.target.resource_location()?,
                    Some(entry.line.saturating_add(1)),
                ))
            }
            Payload::File(path) => Some((
                strop_core::workspace::ResourceLocation::local(self.picker_path(path)),
                None,
            )),
            Payload::Grep { location, line, .. } => Some((location.clone(), Some(*line))),
            Payload::Symbol { location, line, .. } => {
                Some((location.clone(), Some(line.get() + 1)))
            }
            Payload::Remote {
                endpoint,
                path,
                line,
                ..
            } => Some((
                strop_core::workspace::ResourceLocation::remote(endpoint.clone(), path.clone()),
                Some(*line),
            )),
        }
    }

    /// Readonly paint query: cached witness or a fresh checked range
    /// without writing the witness cache back (preparation owns that).
    pub(crate) fn picker_preview_range_cached(
        &self,
        source: &PreviewSource,
    ) -> Result<Option<strop_core::Range>, &'static str> {
        match self.resolve_preview_range(source)? {
            RangeResolution::Answer(range) => Ok(range),
            RangeResolution::Checked(check) => check.answer(),
        }
    }

    /// Preparation query: as [`Self::picker_preview_range_cached`], and a
    /// fresh check is kept as the witness for later frames.
    pub fn picker_preview_range(
        &mut self,
        source: &PreviewSource,
    ) -> Result<Option<strop_core::Range>, &'static str> {
        match self.resolve_preview_range(source)? {
            RangeResolution::Answer(range) => Ok(range),
            RangeResolution::Checked(check) => {
                let answer = check.answer();
                if let Some(glue) = self.picker.as_mut() {
                    glue.preview_witness = Some(check);
                }
                answer
            }
        }
    }

    fn resolve_preview_range(
        &self,
        source: &PreviewSource,
    ) -> Result<RangeResolution, &'static str> {
        let none = Ok(RangeResolution::Answer(None));
        let Some(glue) = self
            .picker
            .as_ref()
            .filter(|glue| glue.picker.kind == strop_picker::Kind::Search)
        else {
            return none;
        };
        let Some(context) = glue.search.as_ref() else {
            return none;
        };
        let Some(row) = glue.picker.rows.get(glue.picker.selected) else {
            return none;
        };
        let Payload::Grep {
            location,
            line,
            col,
            match_len,
            line_text,
        } = &glue.picker.items[row.item].payload
        else {
            return none;
        };
        let target = crate::files::FileTarget::from_location(location)
            .map_err(|_invalid| "invalid source identity")?;
        let (rope, document, path) = match source {
            PreviewSource::Buffer(id) => {
                let Some(doc) = self.docs.get(*id) else {
                    return Err("source closed — refresh Search");
                };
                if !doc.matches_target(&target) {
                    return Err("preview source belongs to another resource");
                }
                (doc.buf().text(), Some((*id, doc.buf().revision())), None)
            }
            PreviewSource::Cached(path) => {
                if path != location {
                    return Err("preview source belongs to another resource");
                }
                let Some(entry) = self.view.previews.get(path) else {
                    return none;
                };
                (&entry.rope, None, Some(path))
            }
            _ => return none,
        };
        if let Some(cached) = glue.preview_witness.as_ref().filter(|cached| {
            cached.item == row.item
                && cached.dataset == context.stamp.dataset
                && witness_document_current(&cached.document, &document)
                && cached.path.as_ref() == path
        }) {
            return cached.answer().map(RangeResolution::Answer);
        }
        let range = super::checked_hit_range(
            rope,
            &super::ReplacementHit {
                line: *line,
                col: *col,
                match_len: *match_len,
                text: line_text.clone(),
            },
        );
        Ok(RangeResolution::Checked(WitnessCheck {
            item: row.item,
            dataset: context.stamp.dataset,
            document,
            path: path.cloned(),
            range,
        }))
    }
}

/// StaleAcceptsNever (0063 §6.6): a cached witness stands only while
/// the source document is still observed at the revision the witness
/// was checked against — the verified kernel's revision decision; a
/// moved source recomputes (and refuses when the hit no longer
/// witnesses) instead of consuming stale evidence.
/// A preview the wheel scrolled: the item it belongs to and how far.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Scrolled {
    pub(crate) of: Option<usize>,
    pub(crate) lines: isize,
}

fn witness_document_current(
    cached: &Option<(strop_core::id::DocumentId, strop_core::id::BufferRevision)>,
    current: &Option<(strop_core::id::DocumentId, strop_core::id::BufferRevision)>,
) -> bool {
    match (cached, current) {
        (None, None) => true,
        (Some((cached_id, cached_rev)), Some((id, rev))) => {
            cached_id == id
                && strop_core::searchguard::revision_is_current(cached_rev.get(), rev.get())
        }
        _ => false,
    }
}

/// A document's header: its file (remote authority split out) or its
/// label when it has none — a scratch buffer, a terminal.
fn document_title(doc: &crate::editor::Document, cwd: &Path) -> PreviewTitle {
    if let Some(remote) = doc.remote_metadata() {
        return PreviewTitle::remote(remote.file.endpoint(), remote.file.path());
    }
    match doc.buf().path.as_deref() {
        Some(path) if matches!(&doc.source, crate::editor::DocumentSource::File) => {
            PreviewTitle::local(strop_core::workspace::directory::display_path(path))
        }
        _ => PreviewTitle::local(doc.label(cwd)),
    }
}

impl Editor {
    fn cancel_other_previews(
        &mut self,
        picker: super::PickerId,
        current: Option<&strop_core::workspace::ResourceLocation>,
    ) {
        let stale: Vec<_> = self
            .preview_loads
            .iter()
            .filter_map(|(path, load)| match load {
                Load::Running(ticket) if ticket.key.picker == picker && current != Some(path) => {
                    Some((path.clone(), ticket.request))
                }
                _ => None,
            })
            .collect();
        for (path, request) in stale {
            self.preview_loads.remove(&path);
            self.scheduler.cancel(request, CancelReason::Superseded);
        }
    }

    /// True when the preview is cached. Otherwise registers an owned
    /// request for this picker instance (cancelling any stale one) and
    /// launches the bounded read; the next tick picks the result up.
    fn preview_ready(&mut self, path: &strop_core::workspace::ResourceLocation) -> bool {
        let Some(picker) = self.picker.as_ref().map(|glue| glue.id) else {
            return false;
        };
        self.cancel_other_previews(picker, Some(path));
        let key = PreviewKey {
            picker,
            path: path.clone(),
        };
        if self.view.previews.contains_key(path)
            && matches!(self.preview_loads.get(path), Some(Load::Ready(owner)) if owner == &key)
        {
            return true;
        }
        // a request from this instance — running, failed or cancelled —
        // owns the path: frames never silently retry
        if self
            .preview_loads
            .get(path)
            .is_some_and(|load| load.covers(&key))
        {
            return false;
        }
        // a stale Running ticket (older instance) must not block
        if let Some(Load::Running(old)) = self.preview_loads.get(path).cloned() {
            self.scheduler.cancel(old.request, CancelReason::Superseded);
        }
        let issued = match self.scheduler.issue(Scope::Session, Class::Read) {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return false;
            }
        };
        let request = issued.id;
        self.scheduler.admitted.previews += 1;
        // registration precedes launch — replay mode stops at the tape and
        // only the recorded outcome populates the cache
        self.preview_loads.insert(
            path.clone(),
            Load::Running(Ticket {
                request,
                key: key.clone(),
            }),
        );
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({
                "service":"preview","request":request.get(),
                "picker":picker.0.get(),"location":path,
            })
        });
        self.scheduler.launch(
            Effect::Launch {
                ticket: issued,
                job: Job::Fs(FsJob::PreviewRead {
                    location: path.clone(),
                }),
            },
            &self.tape,
        );
        false
    }
}

/// Runs the scheduler's jobs in this process.
pub(crate) struct LocalPort {
    client: strop_core::remote::RemoteClient,
    local: parking_lot::RwLock<crate::editor::namespace::LocalFs>,
    sources: super::sources::Sources,
    rankers: super::rankers::Rankers,
}
impl LocalPort {
    pub(crate) fn new(client: strop_core::remote::RemoteClient) -> Self {
        Self {
            client,
            local: parking_lot::RwLock::new(crate::editor::namespace::LocalFs::default()),
            sources: Default::default(),
            rankers: Default::default(),
        }
    }
}
impl Port for LocalPort {
    fn stream(
        &self,
        job: Job,
        sink: strop_picker::SourceSink,
    ) -> Result<worker::CancelHandle, worker::Failure> {
        self.sources.stream(job, sink)
    }
    fn set_picker_io(&self, io: std::sync::Arc<dyn strop_picker::io::PickerIo>) {
        self.sources.install(io);
    }
    fn set_local_fs(&self, fs: std::sync::Arc<dyn strop_core::fs::LocalFsPort>) {
        *self.local.write() = crate::editor::namespace::LocalFs::new(fs);
    }
    fn picker_io(&self) -> Option<std::sync::Arc<dyn strop_picker::io::PickerIo>> {
        self.sources.io()
    }
    fn watching(&self, root: &std::path::Path, watching: bool) {
        self.sources.watching(root, watching);
    }
    fn retire_root(&self, root: &std::path::Path) {
        self.sources.retire_root(root);
    }
    fn invalidate(&self, root: &std::path::Path, paths: &[std::path::PathBuf], rescan: bool) {
        self.sources.invalidate(root, paths, rescan);
    }
    fn inventory_root(&self, root: &std::path::Path) -> Option<strop_picker::InventoryRoot> {
        self.sources.inventory_root(root)
    }
    fn disk_shard(
        &self,
        root: &strop_picker::InventoryRoot,
        path: &std::path::Path,
    ) -> Option<std::sync::Arc<strop_picker::DiskShard>> {
        self.sources.disk_shard(root, path)
    }
    fn close(&self) {
        self.sources.close();
    }
    fn rank_start(
        &self,
        picker: crate::effect::PickerId,
        sink: crate::effect::RankSink,
    ) -> std::io::Result<()> {
        self.rankers.start(picker, sink)
    }
    fn rank_submit(
        &self,
        picker: crate::effect::PickerId,
        ticket: worker::Ticket<crate::effect::RankKey>,
        filter: strop_picker::FilterRequest,
    ) -> std::io::Result<()> {
        self.rankers.submit(picker, ticket, filter)
    }
    fn rank_cancel_pending(&self, picker: crate::effect::PickerId) {
        self.rankers.cancel_pending(picker);
    }
    fn rank_drop(&self, picker: crate::effect::PickerId) {
        self.rankers.release(picker);
    }
    fn rank_retire(
        &self,
        picker: crate::effect::PickerId,
        model: strop_picker::Picker,
    ) -> std::io::Result<()> {
        self.rankers.retire(picker, model)
    }

    fn run(&self, job: Job, token: &worker::CancelToken) -> Outcome<Reply> {
        match job {
            Job::Fs(FsJob::PreviewRead { location }) => {
                let local = self.local.read().clone();
                Reply::preview(read_resource_preview(
                    &location,
                    &local,
                    &self.client,
                    token,
                ))
            }
            Job::Search(_) => Outcome::failed(FailureKind::Unavailable, "a search streams"),
            Job::Rank(_) => Outcome::failed(
                FailureKind::Unavailable,
                "a ranking pass is an actor message",
            ),
            Job::Engine(_) => Outcome::failed(
                FailureKind::Unavailable,
                "an engine job starts its own worker",
            ),
        }
    }
}

fn read_resource_preview(
    location: &strop_core::workspace::ResourceLocation,
    local: &crate::editor::namespace::LocalFs,
    client: &strop_core::remote::RemoteClient,
    token: &worker::CancelToken,
) -> Outcome<PreparedPreview> {
    match crate::files::FileTarget::from_location(location) {
        Ok(crate::files::FileTarget::Local(path)) => read_preview_with(local, &path, token),
        Ok(crate::files::FileTarget::Remote(remote)) => {
            match client.read(&remote, 512 * 1024, token) {
                Ok(snapshot) => Outcome::Success(PreparedPreview {
                    rope: snapshot.buffer.text().clone(),
                }),
                Err(error) if error.kind() == strop_core::remote::RemoteFailureKind::TooLarge => {
                    Outcome::failed(FailureKind::Unavailable, "preview too large")
                }
                Err(_) if token.is_cancelled() => Outcome::Cancelled(CancelReason::Superseded),
                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
            }
        }
        Err(error) => Outcome::failed(FailureKind::Protocol, error.to_string()),
    }
}

/// The bounded preview read: at most 512 KiB, real files only, valid
/// UTF-8 — every miss is a typed failure, never an empty success. The
/// read goes through the port, which keeps the cap even if the file grows
/// after it was opened.
#[cfg(test)]
pub(crate) fn read_preview(path: &Path, token: &worker::CancelToken) -> Outcome<PreparedPreview> {
    let local = crate::editor::namespace::LocalFs::default();
    read_preview_with(&local, path, token)
}

fn read_preview_with(
    local: &crate::editor::namespace::LocalFs,
    path: &Path,
    token: &worker::CancelToken,
) -> Outcome<PreparedPreview> {
    let location = strop_core::workspace::ResourceLocation::local(path.to_path_buf());
    match local.read(token, &location, strop_core::fs::Limits::PREVIEW) {
        Ok(Some(read)) => Outcome::Success(PreparedPreview { rope: read.rope }),
        // ENOENT: a path that vanished reads as the OS says it, as before
        Ok(None) => Outcome::failed(
            FailureKind::Io,
            std::io::Error::from_raw_os_error(2).to_string(),
        ),
        Err(error) if error.kind == strop_core::workspace::operation::FsFailureKind::Cancelled => {
            Outcome::Cancelled(CancelReason::Superseded)
        }
        Err(error)
            if error.kind == strop_core::workspace::operation::FsFailureKind::Unsupported =>
        {
            Outcome::failed(FailureKind::Unavailable, error.detail)
        }
        Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
    }
}

#[cfg(test)]
mod tests;
