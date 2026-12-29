//! One analysis actor owns parser state and indentation indexes. Jobs and edit
//! journals arrive in order; parser/query cancellation is cooperative, never a
//! join on the input thread.
use super::{AnalysisEvent, AnalysisKey, AnalysisTarget, FrameAnalysis};
use crate::editor::matching::{match_delimiters, MatchKey, PairMatch};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use strop_core::worker::{CancelReason, Completion, FailureKind, Outcome, Ticket};
use strop_grammar::MatchCancelled;
use strop_syntax::languages::LanguageId;
use strop_syntax::{HighlightError, Highlighter, IndentGuides};

/// The actor has stopped; the work it was sent is gone with the message.
pub(crate) struct Disconnected;

impl<T> From<mpsc::SendError<T>> for Disconnected {
    fn from(error: mpsc::SendError<T>) -> Self {
        let mpsc::SendError(_unsent) = error;
        Self
    }
}

pub(crate) struct Work {
    pub ticket: Ticket<AnalysisKey>,
    pub rope: ropey::Rope,
    pub cancel: Arc<AtomicBool>,
}
/// A matching-delimiter job (0051 §7 R09): same actor, same slot parser
/// state, same cooperative cancellation as viewport analysis.
pub(crate) struct MatchWork {
    pub ticket: Ticket<MatchKey>,
    pub rope: ropey::Rope,
    pub cancel: Arc<AtomicBool>,
}
pub(crate) struct Slot {
    highlighter: Option<Highlighter>,
    language: Option<LanguageId>,
    /// Structure for indentation when it reads another grammar than the
    /// display (a scratch indents as Rust and shows plain); same journal.
    indentation: Option<Highlighter>,
    guides: Option<(strop_core::id::BufferRevision, usize, IndentGuides)>,
    layouts: super::layouts::LayoutCache,
}
/// Work that reads a document's syntax tree on its owner: a deferred
/// indentation (#309). It reports through its own channel.
pub(crate) type SyntaxJob = Box<dyn FnOnce(&mut Trees<'_>) + Send>;

/// The owner's trees, lent to a [`SyntaxJob`].
pub(crate) struct Trees<'a> {
    slots: &'a mut HashMap<AnalysisTarget, Slot>,
    queries: &'a strop_syntax::Queries,
}
impl Trees<'_> {
    /// Indent contexts on the document's kept tree, reparsed incrementally
    /// up to `revision`.
    pub(crate) fn indentation_contexts(
        &mut self,
        document: strop_core::id::DocumentId,
        language: LanguageId,
        rope: &ropey::Rope,
        revision: strop_core::id::BufferRevision,
        positions: &[strop_core::id::ByteOffset],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<strop_syntax::IndentContext>, HighlightError> {
        let slot = slot_for(
            self.slots,
            self.queries,
            &AnalysisTarget::Document(document),
            Some(language),
            false,
        );
        let highlighter = if slot.language == Some(language) {
            slot.highlighter.as_mut()
        } else {
            if slot
                .indentation
                .as_ref()
                .is_none_or(|highlighter| highlighter.language() != language)
            {
                slot.indentation = Highlighter::for_language(language, self.queries);
            }
            slot.indentation.as_mut()
        };
        highlighter
            .ok_or(HighlightError::Parse)?
            .indentation_contexts(rope, revision, positions, cancelled)
    }
}

enum Message {
    Analyze(Work),
    Match(MatchWork),
    Syntax(SyntaxJob),
    Edits(AnalysisTarget, Vec<strop_core::Change>),
    Forget(AnalysisTarget),
}

/// The target's parser slot, created on first use and rebound when the
/// display's syntax identity changes. Guides/layouts survive a rebind: they
/// key on revision, not on the language. An indentation lookup creates the
/// slot but never rebinds the display's parser (`display: false`).
fn slot_for<'a>(
    slots: &'a mut HashMap<AnalysisTarget, Slot>,
    queries: &strop_syntax::Queries,
    target: &AnalysisTarget,
    language: Option<LanguageId>,
    display: bool,
) -> &'a mut Slot {
    let slot = slots.entry(target.clone()).or_insert_with(|| Slot {
        highlighter: language.and_then(|language| Highlighter::for_language(language, queries)),
        language,
        indentation: None,
        guides: None,
        layouts: super::layouts::LayoutCache::default(),
    });
    if display && slot.language != language {
        slot.highlighter =
            language.and_then(|language| Highlighter::for_language(language, queries));
        slot.language = language;
    }
    slot
}
#[derive(Clone)]
pub(crate) struct Worker {
    sender: mpsc::Sender<Message>,
}
impl Worker {
    pub(crate) fn start(
        runtime: &dyn strop_core::worker::WorkerRuntime,
        events: super::AnalysisTx,
        queries: strop_syntax::Queries,
    ) -> Result<(Self, strop_core::worker::CancelHandle), strop_core::worker::Failure> {
        let (sender, receiver) = mpsc::channel();
        let failed = Arc::new(parking_lot::Mutex::new(None::<strop_core::worker::Failure>));
        let report = failed.clone();
        let stopped = events.clone();
        // The caller keeps the handle for as long as the actor runs: dropping
        // it first would cancel the work before it began. The actor says it
        // has stopped from the outcome, after its slots are gone.
        let handle = strop_core::worker::spawn_with(
            runtime,
            "display-analysis",
            move |outcome: Outcome<()>| {
                if let Outcome::Failed { failure, .. } = outcome {
                    *report.lock() = Some(failure);
                }
                stopped.deliver(AnalysisEvent::Stopped);
            },
            move |_token| {
                let mut slots: HashMap<AnalysisTarget, Slot> = HashMap::new();
                while let Ok(message) = receiver.recv() {
                    match message {
                        Message::Edits(target, edits) => {
                            if let Some(slot) = slots.get_mut(&target) {
                                for change in edits {
                                    for highlighter in slot
                                        .highlighter
                                        .iter_mut()
                                        .chain(slot.indentation.iter_mut())
                                    {
                                        highlighter.apply_edits(&[change.edit], change.revision);
                                    }
                                    if let Some((revision, _, _)) = slot
                                        .guides
                                        .as_mut()
                                        .filter(|(_, _, index)| index.unaffected_by(&change.edit))
                                    {
                                        *revision = change.revision;
                                    } else {
                                        slot.guides = None;
                                    }
                                }
                            }
                        }
                        Message::Forget(target) => {
                            slots.remove(&target);
                        }
                        Message::Syntax(job) => job(&mut Trees {
                            slots: &mut slots,
                            queries: &queries,
                        }),
                        Message::Analyze(work) => {
                            let key = &work.ticket.key;
                            let cancelled = || work.cancel.load(Ordering::Acquire);
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    if cancelled() {
                                        return Err(HighlightError::Cancelled);
                                    }
                                    let slot = slot_for(
                                        &mut slots,
                                        &queries,
                                        &key.target,
                                        key.language,
                                        true,
                                    );
                                    let spans = match slot.highlighter.as_mut() {
                                        Some(highlighter) => highlighter.highlight_while(
                                            &work.rope,
                                            key.revision,
                                            key.first,
                                            key.last,
                                            cancelled,
                                        )?,
                                        None => Vec::new(),
                                    };
                                    let first_line = work
                                        .rope
                                        .byte_to_line(key.first.min(work.rope.len_bytes()));
                                    let last_line = work
                                        .rope
                                        .byte_to_line(key.last.min(work.rope.len_bytes()))
                                        .saturating_add(1)
                                        .min(work.rope.len_lines());
                                    let mut buffer =
                                        strop_core::Buffer::from_snapshot(work.rope.clone());
                                    let layouts = slot
                                        .layouts
                                        .prepare(
                                            &buffer,
                                            &key.target,
                                            key.revision,
                                            key.tab,
                                            (first_line..last_line)
                                                .map(strop_core::id::LineIndex::new),
                                            cancelled,
                                        )
                                        .ok_or(HighlightError::Cancelled)?;
                                    let installed =
                                        buffer.install_line_layouts(buffer.revision(), &layouts);
                                    debug_assert!(
                                        installed,
                                        "worker layouts belong to their frozen rope"
                                    );
                                    let guides = if key.guides {
                                        let kept =
                                            slot.guides.take().filter(|(revision, tab, _)| {
                                                *revision == key.revision && *tab == key.tab
                                            });
                                        let entry = match kept {
                                            Some(entry) => entry,
                                            None => (
                                                key.revision,
                                                key.tab,
                                                IndentGuides::build(&work.rope, key.tab, cancelled)
                                                    .ok_or(HighlightError::Cancelled)?,
                                            ),
                                        };
                                        let (_, _, index) = slot.guides.insert(entry);
                                        index.frame(first_line, last_line, key.left, key.right)
                                    } else {
                                        strop_syntax::GuideFrame::default()
                                    };
                                    let search = if let Some(query) = &key.search {
                                        match super::search::summarize(
                                            &buffer,
                                            key,
                                            query,
                                            &work.cancel,
                                        ) {
                                            Err(strop_grammar::QueryError::Cancelled) => {
                                                return Err(HighlightError::Cancelled)
                                            }
                                            result => {
                                                Some(result.map_err(|error| error.to_string()))
                                            }
                                        }
                                    } else {
                                        None
                                    };
                                    Ok(FrameAnalysis {
                                        spans,
                                        guides,
                                        search,
                                        layouts,
                                        tree: slot
                                            .highlighter
                                            .as_ref()
                                            .and_then(Highlighter::syntax_tree),
                                    })
                                }));
                            let outcome = match result {
                                Ok(Ok(frame)) => Outcome::Success(frame),
                                Ok(Err(HighlightError::Cancelled)) => {
                                    Outcome::Cancelled(CancelReason::Superseded)
                                }
                                Ok(Err(error)) => {
                                    Outcome::failed(FailureKind::Io, error.to_string())
                                }
                                Err(_) => {
                                    Outcome::failed(FailureKind::Panic, "display analysis failed")
                                }
                            };
                            if !events.deliver(AnalysisEvent::Completed(Box::new(Completion {
                                ticket: work.ticket,
                                outcome,
                            }))) {
                                break;
                            }
                        }
                        Message::Match(work) => {
                            let key = &work.ticket.key;
                            let cancelled = || work.cancel.load(Ordering::Acquire);
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    if cancelled() {
                                        return Err(HighlightError::Cancelled);
                                    }
                                    let buffer =
                                        strop_core::Buffer::from_snapshot(work.rope.clone());
                                    match match_delimiters(
                                        &buffer, key.caret, key.insert, cancelled,
                                    ) {
                                        Ok(pair) => {
                                            Ok(pair
                                                .map(|(first, second)| PairMatch { first, second }))
                                        }
                                        Err(MatchCancelled) => Err(HighlightError::Cancelled),
                                    }
                                }));
                            let outcome = match result {
                                Ok(Ok(pair)) => Outcome::Success(pair),
                                Ok(Err(HighlightError::Cancelled)) => {
                                    Outcome::Cancelled(CancelReason::Superseded)
                                }
                                Ok(Err(error)) => {
                                    Outcome::failed(FailureKind::Io, error.to_string())
                                }
                                Err(_) => {
                                    Outcome::failed(FailureKind::Panic, "display analysis failed")
                                }
                            };
                            if !events.deliver(AnalysisEvent::Matched(Box::new(Completion {
                                ticket: work.ticket,
                                outcome,
                            }))) {
                                break;
                            }
                        }
                    }
                }
                Outcome::Success(())
            },
        );
        let started = failed.lock().take();
        match started {
            Some(failure) => Err(failure),
            None => Ok((Self { sender }, handle)),
        }
    }
    pub(crate) fn analyze(&self, work: Work) -> Result<(), Disconnected> {
        self.sender
            .send(Message::Analyze(work))
            .map_err(Disconnected::from)
    }
    pub(crate) fn match_work(&self, work: MatchWork) -> Result<(), Disconnected> {
        self.sender
            .send(Message::Match(work))
            .map_err(Disconnected::from)
    }
    pub(crate) fn syntax(&self, job: SyntaxJob) -> Result<(), Disconnected> {
        self.sender
            .send(Message::Syntax(job))
            .map_err(Disconnected::from)
    }
    pub(crate) fn edits(&self, target: AnalysisTarget, edits: Vec<strop_core::Change>) -> bool {
        self.sender.send(Message::Edits(target, edits)).is_ok()
    }
    pub(crate) fn forget(&self, target: AnalysisTarget) -> bool {
        self.sender.send(Message::Forget(target)).is_ok()
    }
}
