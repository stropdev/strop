use super::context::{Invocation, SourceBinding};
use super::mailbox::{CompletionMailbox, PublicationUsage};
use super::model::{
    CandidateKey, CompletionDelivery, CompletionPayload, CompletionQuery, LanguageSuggestions,
};
use super::worker::Worker;
use std::sync::Arc;
use strop_core::id::BufferRevision;
use strop_core::worker::{Failure, WorkerId};
use strop_lsp::completion::{CompletionEntry, CompletionItem, CompletionWake};
use strop_lsp::RequestStamp;

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Next,
    Previous,
}

pub(super) enum Selection {
    None,
    Awaiting(Direction),
    /// Owns detail/resolve at row zero, but never an acceptance plan.
    Suggested {
        key: CandidateKey,
        generation: WorkerId,
    },
    Chosen {
        key: CandidateKey,
        generation: WorkerId,
    },
}
impl Selection {
    pub(super) fn owner(&self) -> Option<(&CandidateKey, WorkerId)> {
        match self {
            Self::Suggested { key, generation } | Self::Chosen { key, generation } => {
                Some((key, *generation))
            }
            Self::Awaiting(_) | Self::None => None,
        }
    }
}

pub(super) enum ProviderState {
    Off,
    Pending,
    WaitingCapacity,
    Initializing,
    Unavailable(&'static str),
    Failed(Failure),
    Settled(Arc<CompletionDelivery>),
}
impl ProviderState {
    pub(crate) fn pending(&self) -> bool {
        matches!(
            self,
            Self::Pending | Self::WaitingCapacity | Self::Initializing
        )
    }
}
pub(super) enum Acceptance {
    Idle,
    Resolving {
        candidate: CandidateKey,
    },
    Preparing {
        candidate: CandidateKey,
        work: WorkerId,
        /// Tab cycling (0059 §6.1): the prepared plan applies as a
        /// speculative preview, not an acceptance.
        preview: bool,
    },
    WaitingCapacity {
        candidate: CandidateKey,
        work: WorkerId,
        preview: bool,
    },
}
/// One applied Tab live preview (0059 §6.1). `revision` is the post-apply
/// revision, so a foreign interleaved edit refuses the revert instead of
/// moving user data. `inverse` is the exact inverse of the applied plan
/// against the post-preview snapshot; the revert replays it inside the same
/// insert undo unit, so previews never add user-visible undo steps or
/// history branches.
pub(super) struct ActivePreview {
    /// Persistent pre-preview snapshot. Keep typed prefix bytes even when
    /// the preview changes case, length or preceding imports.
    pub original: ropey::Rope,
    pub document: strop_core::id::DocumentId,
    pub revision: BufferRevision,
    pub inverse: Vec<strop_core::Replacement>,
}
pub(super) enum ResolveState {
    Idle,
    Pending(RequestStamp),
    WaitingCapacity,
    Failed(strop_lsp::RequestRefusal),
    Complete(Arc<CompletionDelivery>),
}
impl ResolveState {
    pub(crate) fn request(&self) -> Option<RequestStamp> {
        match self {
            Self::Pending(stamp) => Some(*stamp),
            _ => None,
        }
    }
}

pub(super) struct Session {
    pub query: Arc<CompletionQuery>,
    pub words: ProviderState,
    pub language: ProviderState,
    pub selection: Selection,
    selected_index: Option<usize>,
    /// Indices in the provider's immutable word window, only for mixed lists.
    word_rows: Option<Vec<usize>>,
    /// Unlike the wire trigger, survives proven growth of the same prefix.
    pub triggered: bool,
    /// Applied Tab live preview awaiting revert/commit (0059 §6.1).
    pub preview: Option<ActivePreview>,
    pub acceptance: Acceptance,
    pub request: Option<RequestStamp>,
    pub resolve: ResolveState,
    pub documentation: Option<Arc<CompletionDelivery>>,
    pub preparation: Option<WorkerId>,
    /// The ticket held while the words provider owes this query a delivery.
    pub words_ticket: Option<WorkerId>,
    pub query_waiting: bool,
    pub cached_language: Option<Arc<CompletionDelivery>>,
    pub trigger: strop_lsp::completion::CompletionTrigger,
}
impl Session {
    pub(crate) fn new(query: Arc<CompletionQuery>, direction: Option<Direction>) -> Self {
        let words = if query.context.invocation.words() {
            ProviderState::Pending
        } else {
            ProviderState::Off
        };
        let language = if query.context.invocation.language() {
            ProviderState::Pending
        } else {
            ProviderState::Off
        };
        Self {
            query,
            words,
            language,
            selection: direction.map_or(Selection::None, Selection::Awaiting),
            selected_index: None,
            word_rows: None,
            triggered: false,
            preview: None,
            acceptance: Acceptance::Idle,
            request: None,
            resolve: ResolveState::Idle,
            documentation: None,
            preparation: None,
            words_ticket: None,
            query_waiting: false,
            cached_language: None,
            trigger: strop_lsp::completion::CompletionTrigger::Invoked,
        }
    }
    pub(crate) fn language(&self) -> Option<&LanguageSuggestions> {
        let ProviderState::Settled(delivery) = &self.language else {
            return None;
        };
        match &delivery.payload {
            CompletionPayload::Language(strop_core::worker::Outcome::Success(suggestions)) => {
                Some(suggestions)
            }
            _ => None,
        }
    }
    pub(crate) fn words(&self) -> Option<&super::words::WordSuggestions> {
        let ProviderState::Settled(delivery) = &self.words else {
            return None;
        };
        match &delivery.payload {
            CompletionPayload::Words {
                outcome: strop_core::worker::Outcome::Success(words),
                ..
            } => Some(words),
            _ => None,
        }
    }
    pub(super) fn trigger_pending(&self) -> bool {
        self.triggered && (self.language.pending() || self.words.pending())
    }

    /// Only provider deliveries change row order. Keep the original item owners
    /// and ordinals, and look up a deliberate choice by identity, never by rank.
    pub(super) fn providers_changed(&mut self) {
        self.word_rows = self
            .language()
            .zip(self.words())
            .and_then(|(language, words)| {
                if language.items.items.is_empty() || words.items.is_empty() {
                    return None;
                }
                let mut names: Vec<_> = language
                    .items
                    .items
                    .iter()
                    .map(|entry| {
                        let label = entry.item.label();
                        // A call label (e.g. rust-analyzer's `push(…)`) offers the
                        // method name. Neither a fuzzy match nor filterText is a name.
                        label.split_once('(').map_or(label, |(name, _)| name)
                    })
                    .collect();
                names.sort_unstable();
                Some(
                    words
                        .items
                        .iter()
                        .enumerate()
                        .filter_map(|(index, word)| {
                            names
                                .binary_search(&word.text.as_ref())
                                .is_err()
                                .then_some(index)
                        })
                        .collect(),
                )
            });
        self.selected_index = match &self.selection {
            Selection::Chosen { key, .. } => (0..self.count()).find(|&index| {
                self.candidate(index)
                    .is_some_and(|candidate| candidate.matches(key))
            }),
            Selection::None | Selection::Awaiting(_) | Selection::Suggested { .. } => None,
        };
    }

    pub(crate) fn count(&self) -> usize {
        let words = self.word_rows.as_ref().map_or_else(
            || {
                self.words()
                    .map_or(0, |suggestions| suggestions.items.len())
            },
            Vec::len,
        );
        self.language()
            .map_or(0, |suggestions| suggestions.items.items.len())
            + words
    }
    pub(crate) fn candidate(&self, index: usize) -> Option<Candidate<'_>> {
        let language = self.language();
        let language_len = language.map_or(0, |suggestions| suggestions.items.items.len());
        if index < language_len {
            let language = language?;
            Some(Candidate::Language {
                entry: &language.items.items[index],
                suggestions: language,
            })
        } else {
            let index = index - language_len;
            let word = match &self.word_rows {
                Some(rows) => *rows.get(index)?,
                None => index,
            };
            self.words()?.items.get(word).map(Candidate::Word)
        }
    }
    pub(super) fn choose(&mut self, index: usize, key: CandidateKey, generation: WorkerId) {
        debug_assert!(self
            .candidate(index)
            .is_some_and(|candidate| candidate.matches(&key)));
        self.selection = Selection::Chosen { key, generation };
        self.selected_index = Some(index);
    }
    pub(super) fn focused(&self) -> Option<(usize, Candidate<'_>)> {
        if let Selection::Suggested { key, .. } = &self.selection {
            let row = self.candidate(0)?;
            return row.matches(key).then_some((0, row));
        }
        self.selected()
    }
    pub(crate) fn selected(&self) -> Option<(usize, Candidate<'_>)> {
        let Selection::Chosen { key, .. } = &self.selection else {
            return None;
        };
        let index = self.selected_index?;
        let candidate = self.candidate(index)?;
        candidate.matches(key).then_some((index, candidate))
    }
    pub(crate) fn resolved_item(&self, candidate: &CandidateKey) -> Option<&Arc<CompletionItem>> {
        let ResolveState::Complete(delivery) = &self.resolve else {
            return None;
        };
        match &delivery.payload {
            CompletionPayload::Resolved {
                candidate: owner,
                reply:
                    strop_lsp::completion::CompletionReply {
                        outcome:
                            strop_core::worker::Outcome::Success(
                                strop_lsp::completion::CompletionResult::Resolved(item),
                            ),
                        ..
                    },
            } if owner == candidate => Some(item),
            _ => None,
        }
    }
    pub(crate) fn documentation_pending(&self) -> bool {
        let (Some((CandidateKey::Language { .. }, generation)), Some(work)) =
            (self.selection.owner(), self.preparation)
        else {
            return false;
        };
        if !matches!(self.acceptance, Acceptance::Idle) {
            return false;
        }
        let scope = super::model::DeliveryScope::Preparation {
            selection: generation,
            work,
        };
        self.documentation
            .as_ref()
            .is_none_or(|delivery| delivery.scope != scope)
    }
}

pub(super) enum Candidate<'a> {
    Word(&'a super::words::WordCandidate),
    Language {
        entry: &'a CompletionEntry,
        suggestions: &'a LanguageSuggestions,
    },
}
impl Candidate<'_> {
    pub(crate) fn key(&self) -> CandidateKey {
        match self {
            Self::Word(word) => CandidateKey::Word(word.text.clone()),
            Self::Language { entry, suggestions } => CandidateKey::Language {
                request: suggestions.origin.stamp,
                ordinal: entry.ordinal,
            },
        }
    }
    pub(crate) fn matches(&self, key: &CandidateKey) -> bool {
        match (self, key) {
            (Self::Word(word), CandidateKey::Word(text)) => word.text == *text,
            (
                Self::Language { entry, suggestions },
                CandidateKey::Language { request, ordinal },
            ) => suggestions.origin.stamp == *request && entry.ordinal == *ordinal,
            _ => false,
        }
    }
}

pub(super) struct SourceLease {
    pub generation: WorkerId,
    pub binding: SourceBinding,
    pub revision: BufferRevision,
    pub snapshot_waiting: bool,
    pub language_attachment_requested: bool,
    pub language_context: Option<Arc<super::context::LanguageContext>>,
}
pub(super) enum RetirementStage {
    Record,
    ThreadExit,
}
pub(super) enum WorkerLifecycle {
    Idle,
    Failed(Failure),
    Running {
        native: Option<Worker>,
        mailbox: Arc<CompletionMailbox>,
        wake: CompletionWake,
    },
    Stopping {
        native: Option<Worker>,
        mailbox: Arc<CompletionMailbox>,
        stage: RetirementStage,
        /// The stop is a ticket of its own, ended when the worker is retired.
        ticket: WorkerId,
    },
}
impl WorkerLifecycle {
    pub(crate) fn mailbox(&self) -> Option<&Arc<CompletionMailbox>> {
        match self {
            Self::Running { mailbox, .. } | Self::Stopping { mailbox, .. } => Some(mailbox),
            Self::Idle | Self::Failed(_) => None,
        }
    }
    pub(crate) fn native(&self) -> Option<&Worker> {
        match self {
            Self::Running { native, .. } | Self::Stopping { native, .. } => native.as_ref(),
            Self::Idle | Self::Failed(_) => None,
        }
    }
}

pub(super) struct RequestIntent {
    pub invocation: Invocation,
    pub direction: Option<Direction>,
    pub trigger: strop_lsp::completion::CompletionTrigger,
    pub cached_language: Option<Arc<CompletionDelivery>>,
    pub selection: Option<CandidateKey>,
}
#[derive(Default)]
pub(super) enum InsertPrefix {
    #[default]
    None,
    ControlX,
}

pub(crate) struct CompletionState {
    pub(super) settings_generation: u64,
    pub(super) session: Option<Session>,
    pub(super) worker: WorkerLifecycle,
    pub(super) source: Option<SourceLease>,
    pub(super) intent: Option<RequestIntent>,
    pub(super) prefix: InsertPrefix,
    pub(super) metrics: PublicationUsage,
    pub(super) prefix_growth: Option<(WorkerId, BufferRevision)>,
    pub(super) commit_character: Option<char>,
}
impl Default for CompletionState {
    fn default() -> Self {
        Self::from_seed(0)
    }
}
impl CompletionState {
    pub(crate) fn seed_generation(&self) -> Option<u64> {
        (matches!(self.worker, WorkerLifecycle::Idle)
            && self.session.is_none()
            && self.intent.is_none())
        .then_some(self.settings_generation)
    }
    pub(crate) fn from_seed(settings_generation: u64) -> Self {
        Self {
            settings_generation,
            session: None,
            worker: WorkerLifecycle::Idle,
            source: None,
            intent: None,
            prefix: InsertPrefix::None,
            metrics: PublicationUsage::default(),
            prefix_growth: None,
            commit_character: None,
        }
    }
    pub(crate) fn connect_events(&self, lane: std::sync::Arc<dyn crate::editor::events::Lane>) {
        if let Some(mailbox) = self.worker.mailbox() {
            mailbox.connect(lane);
        }
    }
    pub(crate) fn defers_input(&self) -> bool {
        self.commit_character.is_some()
    }
    pub(crate) fn pending(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            session.words.pending()
                || !matches!(session.acceptance, Acceptance::Idle)
                || session.documentation_pending()
        })
    }
    pub(crate) fn blocks_deferred_input(&self) -> bool {
        if self.commit_character.is_some() {
            return true;
        }
        let Some(session) = &self.session else {
            return false;
        };
        match session.acceptance {
            Acceptance::Preparing { .. } | Acceptance::WaitingCapacity { .. } => return true,
            Acceptance::Resolving { .. } => return session.resolve.request().is_some(),
            Acceptance::Idle => {}
        }
        let requested = session.query.context.invocation.manual()
            || matches!(session.selection, Selection::Awaiting(_));
        requested
            && session.count() == 0
            && (matches!(session.words, ProviderState::Pending)
                || matches!(
                    session.language,
                    ProviderState::Pending | ProviderState::Initializing
                ))
    }
    pub(crate) fn released(&self) {
        if let Some(mailbox) = self.worker.mailbox() {
            mailbox.released();
        }
        if let Some(worker) = self.worker.native() {
            worker.released();
        }
    }
}
impl Drop for CompletionState {
    fn drop(&mut self) {
        self.session = None;
        self.intent = None;
        if let Some(worker) = self.worker.native() {
            worker.stop();
        }
        self.released();
    }
}

/// End a completion work ticket the session no longer waits on. A ticket that already ended is
/// not an error: a session closed under a delivery in flight ends it first.
pub(super) fn end_work(
    scheduler: &mut crate::effect::Scheduler<crate::editor::events::EngineEvent>,
    work: Option<WorkerId>,
    outcome: &strop_core::worker::Outcome<()>,
) {
    if let Some(id) = work {
        scheduler.settle(id, outcome, |_| true);
    }
}
