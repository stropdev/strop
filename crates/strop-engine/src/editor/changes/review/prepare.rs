//! Replacement preparation is a finite owned job: group the included dataset,
//! read unopened local sources, validate witnesses and prepare exact diff rows.
//! Publication installs real buffers and refuses observations that moved meanwhile.
use super::{render, ReviewBuffer, ReviewRow};
use crate::editor::changes::{ChangePlan, ChangeProducer, PlannedDocument};
use crate::editor::io::Opened;
use crate::editor::picker::search::{SearchScope, SearchStamp};
use crate::editor::picker::{checked_hit_range, ReplacementHit};
use crate::editor::{Document, Editor};
use crate::files::FileTarget;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{self, CancelReason, Completion, Outcome, Ticket};
use strop_core::workspace::ResourceLocation;
use strop_core::{Buffer, Replacement};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PreparationKey {
    pub(crate) stamp: SearchStamp,
    scope: SearchScope,
    proposal_epoch: usize,
    versions: Vec<(DocumentId, BufferRevision)>,
}
/// The preparation job's way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct ReviewTx(
    pub(crate) crate::effect::EngineSender<crate::editor::events::EngineEvent>,
);
impl ReviewTx {
    pub(crate) fn deliver(&self, completion: Completion<PreparationKey, PreparedReview>) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            crate::editor::events::EngineEvent::Review(Box::new(completion)),
        )
    }
}
pub(crate) struct Preparation {
    pub ticket: Ticket<PreparationKey>,
    pub focus_ready: bool,
    pub focus_epoch: u64,
}
struct Snapshot {
    document: DocumentId,
    revision: BufferRevision,
    path: PathBuf,
    identity: Option<PathBuf>,
    text: ropey::Rope,
    readonly: bool,
}
struct Input {
    /// The single replaceable target (0063 §4): spans whose text does
    /// not match it are foreign prefilter spans and never edited.
    target: Option<regex::Regex>,
    scope: SearchScope,
    catalog: strop_picker::Catalog,
    workset: strop_picker::WorksetSnapshot,
    replacement: Arc<str>,
    snapshots: Vec<Snapshot>,
    local: crate::editor::namespace::LocalFs,
}
#[derive(serde::Serialize, serde::Deserialize)]
enum Source {
    Existing {
        document: DocumentId,
        revision: BufferRevision,
    },
    Loaded(Box<Opened>),
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Target {
    location: ResourceLocation,
    source: Source,
    edits: Vec<Replacement>,
    diff: ReviewBuffer,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PreparedReview {
    targets: Vec<Target>,
    refused: Vec<(ResourceLocation, String)>,
    excluded: usize,
}

impl Editor {
    pub(crate) fn prepare_search_review(&mut self) {
        if self.picker_inventory_retired() {
            return;
        }
        let Some(glue) = self.picker.active.as_ref() else {
            return;
        };
        let Some(context) = glue.search.as_ref() else {
            self.world.message = "Search has no captured scope".into();
            return;
        };
        if context.scope.root.filesystem != strop_core::workspace::Filesystem::Local {
            self.world.message = "SSH Search is read-only; With and Review are unavailable".into();
            return;
        }
        if glue.partial_coverage
            || glue.picker.streaming
            || glue.ranker.pending()
            || glue.picker.error.is_some()
        {
            self.world.message =
                "Search dataset is incomplete; finish or refresh it before Review".into();
            return;
        }
        // 0063 §4: the replaceable target must be exactly one
        // identifiable positive atom — an ambiguous query is a valid
        // search but an explicit refusal here, never a first-match.
        let target = glue.field_query.parsed().and_then(|query| {
            strop_picker::query::ContentPlan::compile(query)
                .ok()
                .flatten()
        });
        let target = match target.as_ref().map(|plan| plan.replacement_target()) {
            None => {
                self.world.message = "Review needs a content search expression".into();
                return;
            }
            Some(strop_picker::query::ReplacementTarget::Single(regex)) => Some(regex),
            Some(strop_picker::query::ReplacementTarget::Ambiguous(count)) => {
                self.world.message = format!(
                    "With needs exactly one positive term to replace — this query has {count}"
                );
                return;
            }
            Some(strop_picker::query::ReplacementTarget::Missing) => {
                self.world.message = "With needs a positive term to replace".into();
                return;
            }
        };
        if glue.picker.rows.len() <= glue.picker.excluded_count() {
            self.world.message = "Review has no included matches".into();
            return;
        }
        let stamp = context.stamp;
        let scope = context.scope.clone();
        let catalog = glue.picker.items.clone();
        let workset = glue.picker.workset_snapshot();
        let replacement: Arc<str> = glue.picker.inputs.replace.text().into();
        let snapshots: Vec<_> = self
            .world
            .docs
            .iter()
            .filter_map(|(document, doc)| {
                if !matches!(doc.source, crate::editor::document::DocumentSource::File) {
                    return None;
                }
                Some(Snapshot {
                    document,
                    revision: doc.buf().revision(),
                    path: self.world.cwd.join(doc.buf().path.as_ref()?),
                    identity: doc.buf().file_identity().map(ToOwned::to_owned),
                    text: doc.buf().text().clone(),
                    readonly: doc.buf().readonly,
                })
            })
            .collect();
        let versions = snapshots
            .iter()
            .map(|snapshot| (snapshot.document, snapshot.revision))
            .collect();
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let request = issued.id;
        self.cancel_review_preparation();
        self.close_picker();
        let ticket = Ticket {
            request,
            key: PreparationKey {
                stamp,
                scope: scope.clone(),
                proposal_epoch: self.collect.review.seq,
                versions,
            },
        };
        self.collect.review.preparing = Some(Preparation {
            ticket: ticket.clone(),
            focus_ready: true,
            focus_epoch: self.world.focus_epoch,
        });
        self.world.message = "preparing replacement review".into();
        let input = Input {
            scope,
            catalog,
            workset,
            replacement,
            target,
            snapshots,
            local: self.files.filesystem.local().clone(),
        };
        let tx = self.collect.review.tx.clone();
        let key = ticket.key.clone();
        let job =
            crate::effect::EngineJob::spawning("search.review", &key, move |runtime, failure| {
                if let Some(failure) = failure {
                    tx.deliver(Completion {
                        ticket,
                        outcome: Outcome::failed(failure.kind, failure.message),
                    });
                    return None;
                }
                Some(strop_core::worker::spawn_with(
                    runtime,
                    "search-review",
                    move |outcome| {
                        tx.deliver(Completion { ticket, outcome });
                    },
                    move |cancel| prepare(input, &cancel),
                ))
            });
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    pub(crate) fn cancel_review_preparation(&mut self) {
        if let Some(pending) = self.collect.review.preparing.take() {
            self.scheduler
                .cancel(pending.ticket.request, CancelReason::Superseded);
        }
    }

    pub(crate) fn handle_review_prepared(
        &mut self,
        completion: Completion<PreparationKey, PreparedReview>,
    ) {
        crate::editor::trace::services::review(&*self.scheduler.trace_sink, &completion);
        if self
            .collect
            .review
            .preparing
            .as_ref()
            .map(|pending| &pending.ticket)
            != Some(&completion.ticket)
        {
            return;
        }
        if !self.end_engine_ticket(completion.ticket.request, &completion.outcome) {
            return;
        }
        let focus = self.collect.review.preparing.take().is_some_and(|pending| {
            pending.focus_ready
                && pending.focus_epoch == self.world.focus_epoch
                && !self.picker_open()
        });
        let key = completion.ticket.key;
        if self.search_stamp(key.stamp.session) != Some(key.stamp)
            || self.collect.review.seq != key.proposal_epoch
        {
            return;
        }
        let prepared = match completion.outcome {
            Outcome::Success(prepared) => prepared,
            Outcome::Cancelled(_) => {
                self.world.message = "replacement review cancelled".into();
                return;
            }
            Outcome::Failed { failure, .. } => {
                self.world.message = format!("replacement review failed: {}", failure.message);
                return;
            }
        };
        let mut plan = ChangePlan {
            producer: ChangeProducer::Replace,
            documents: Vec::new(),
            refused: prepared.refused,
        };
        let mut body = ReviewBuffer::default();
        for target in prepared.targets {
            let document = match target.source {
                Source::Existing { document, revision } => {
                    if self.world.docs.get(document).is_none_or(|doc| {
                        doc.buf().revision() != revision
                            || doc.buf().readonly
                            || !doc.matches_target(&FileTarget::Local(target.location.path.clone()))
                    }) {
                        plan.refused.push((
                            target.location,
                            "source changed or closed while preparing; review again".into(),
                        ));
                        continue;
                    }
                    document
                }
                Source::Loaded(opened) => {
                    if self
                        .world
                        .docs
                        .iter()
                        .any(|(_, doc)| doc.matches_target(&opened.canonical))
                    {
                        plan.refused.push((
                            target.location,
                            "source opened while preparing; review again".into(),
                        ));
                        continue;
                    }
                    let id = match self.insert_document(opened.document) {
                        Ok(id) => id,
                        Err(_) => {
                            plan.refused.push((
                                target.location,
                                "document identity space exhausted; review again".into(),
                            ));
                            continue;
                        }
                    };
                    self.world.mru.push(id);
                    self.world.generation += 1;
                    self.resolve_indent_for(id);
                    id
                }
            };
            if !body.rows.is_empty() {
                body.line("", ReviewRow::Context);
            }
            if self.doc(document).buf().is_dirty() {
                body.line(
                    &format!(
                        "{} — unsaved source buffer is authoritative",
                        target.location.label()
                    ),
                    ReviewRow::Context,
                );
            }
            plan.documents.push(PlannedDocument {
                document,
                base: self.doc(document).buf().revision(),
                location: target.location,
                edits: target.edits,
            });
            body.append(target.diff);
        }
        self.present_prepared_search_review(plan, body, prepared.excluded, key.stamp, focus);
    }
}

type Groups = BTreeMap<PathBuf, Vec<ReplacementHit>>;

fn superseded() -> Outcome<PreparedReview> {
    Outcome::Cancelled(CancelReason::Superseded)
}

fn prepare(input: Input, cancel: &worker::CancelToken) -> Outcome<PreparedReview> {
    let (groups, excluded) = match group_hits(&input, cancel) {
        Ok(grouped) => grouped,
        Err(outcome) => return outcome,
    };
    let mut lookup = HashMap::new();
    for (index, snapshot) in input.snapshots.iter().enumerate() {
        lookup.insert(snapshot.path.clone(), index);
        if let Some(identity) = &snapshot.identity {
            lookup.insert(identity.clone(), index);
        }
    }
    // Canonical aliases name one edit target, never two sequential applications
    // against the same base. Exact duplicate hits are removed below.
    let mut sources = Groups::new();
    for (path, hits) in groups {
        if cancel.is_cancelled() {
            return superseded();
        }
        let identity = lookup
            .get(&path)
            .and_then(|index| input.snapshots[*index].identity.clone())
            .or_else(|| input.local.canonicalize(&path).ok())
            .unwrap_or(path);
        sources.entry(identity).or_default().extend(hits);
    }
    let replacer = strop_picker::Replacer::new(input.target.as_ref(), &input.replacement);
    let mut result = PreparedReview {
        targets: Vec::new(),
        refused: Vec::new(),
        excluded,
    };
    for (path, mut hits) in sources {
        if cancel.is_cancelled() {
            return superseded();
        }
        let location = ResourceLocation::local(path.clone());
        let (buffer, source) = match load_source(&input, &lookup, &path) {
            Ok(loaded) => loaded,
            Err(refusal) => {
                result.refused.push((location, refusal));
                continue;
            }
        };
        hits.sort_unstable_by_key(|hit| (hit.line, hit.col, hit.match_len));
        hits.dedup();
        let Some((edits, stale)) = hit_edits(&buffer, &replacer, &hits, cancel) else {
            return superseded();
        };
        if stale > 0 {
            result.refused.push((
                location.clone(),
                format!("{stale} source match(es) changed since search"),
            ));
        }
        if edits.is_empty() {
            continue;
        }
        let label = path
            .strip_prefix(&input.scope.root.path)
            .unwrap_or(&path)
            .display()
            .to_string();
        match render::file_diff(
            render::Format::Search,
            &label,
            &buffer,
            buffer.revision(),
            &edits,
        ) {
            Ok(diff) => result.targets.push(Target {
                location,
                source,
                edits,
                diff,
            }),
            Err(error) => result.refused.push((location, error.to_string())),
        }
    }
    if cancel.is_cancelled() {
        superseded()
    } else {
        Outcome::Success(result)
    }
}

/// The included, replaceable hits of the dataset by path, and how many the
/// user excluded. The error is the job's outcome.
fn group_hits(
    input: &Input,
    cancel: &worker::CancelToken,
) -> Result<(Groups, usize), Outcome<PreparedReview>> {
    let mut groups = Groups::new();
    let mut excluded = 0;
    for (index, item) in input.catalog.iter().enumerate() {
        if index % 128 == 0 && cancel.is_cancelled() {
            return Err(superseded());
        }
        if input.workset.is_excluded(&item.payload) {
            excluded += 1;
            continue;
        }
        let strop_picker::Payload::Grep {
            location,
            line,
            col,
            match_len,
            line_text,
        } = &item.payload
        else {
            continue;
        };
        // 0063 §4: only spans matching the single target are
        // replaceable — a prefilter span of any other atom (or a
        // stale provider span) is foreign and never edited.
        if let Some(target) = &input.target {
            let (start, end) = strop_picker::replace_span(line_text, *col, *match_len);
            if !target.is_match(&line_text[start..end]) {
                continue;
            }
        }
        if location.filesystem != strop_core::workspace::Filesystem::Local
            || input.scope.root.filesystem != strop_core::workspace::Filesystem::Local
            || !location.path.is_absolute()
            || !location.path.starts_with(&input.scope.root.path)
        {
            return Err(Outcome::failed(
                worker::FailureKind::Unavailable,
                "replacement source is outside its local review scope",
            ));
        }
        groups
            .entry(location.path.clone())
            .or_default()
            .push(ReplacementHit {
                line: *line,
                col: *col,
                match_len: *match_len,
                text: line_text.clone(),
            });
    }
    Ok((groups, excluded))
}

/// The text the edits plan against: the open buffer when there is one, else
/// the file. The error is why the source is refused.
fn load_source(
    input: &Input,
    lookup: &HashMap<PathBuf, usize>,
    path: &std::path::Path,
) -> Result<(Buffer, Source), String> {
    let snapshot = lookup.get(path).copied().or_else(|| {
        input
            .local
            .canonicalize(path)
            .ok()
            .and_then(|path| lookup.get(&path).copied())
    });
    if let Some(index) = snapshot {
        let snapshot = &input.snapshots[index];
        if snapshot.readonly {
            return Err("buffer is read-only".into());
        }
        return Ok((
            Buffer::from_snapshot(snapshot.text.clone()),
            Source::Existing {
                document: snapshot.document,
                revision: snapshot.revision,
            },
        ));
    }
    let buffer = crate::editor::io::open_scoped_file(
        &input.local,
        path.to_path_buf(),
        input.scope.root.clone(),
    )
    .map_err(|error| error.to_string())?;
    let canonical = buffer
        .file_identity()
        .map_or_else(|| path.to_path_buf(), ToOwned::to_owned);
    let snapshot = Buffer::from_snapshot(buffer.text().clone());
    Ok((
        snapshot,
        Source::Loaded(Box::new(Opened {
            document: Document::new(buffer),
            canonical: FileTarget::Local(canonical),
        })),
    ))
}

/// The edits for the hits still in place and the count of those that moved;
/// `None` once cancelled.
fn hit_edits(
    buffer: &Buffer,
    replacer: &strop_picker::Replacer,
    hits: &[ReplacementHit],
    cancel: &worker::CancelToken,
) -> Option<(Vec<Replacement>, usize)> {
    let mut edits = Vec::new();
    let mut stale = 0;
    for (index, hit) in hits.iter().enumerate() {
        if index % 128 == 0 && cancel.is_cancelled() {
            return None;
        }
        let (start, end) = strop_picker::replace_span(&hit.text, hit.col, hit.match_len);
        let placed =
            checked_hit_range(buffer.text(), hit).zip(replacer.text(&hit.text[start..end]));
        match placed {
            Some((range, text)) => edits.push(Replacement::new(range, text)),
            None => stale += 1,
        }
    }
    Some((edits, stale))
}
