//! Correlated picker ranking: native CPU actors publish through the same Event
//! and replay boundary as every other service. No scoring occurs on an input key.
use super::{Editor, PickerId};
use std::collections::HashMap;
use strop_core::worker::{Outcome, Ticket, WorkerId};
use strop_picker::RankingEvent;

pub(crate) use crate::effect::{RankEvent as Event, RankKey as Key};

/// What outlives any one picker: the retiring set, and the session's
/// two pieces of finder memory — how the search field is toggled and
/// which files this project's user keeps reaching for (0093 §3.4, §3.7).
#[derive(Default)]
pub(crate) struct State {
    /// A model being reclaimed, by the ticket that holds it open.
    pub retiring: HashMap<PickerId, WorkerId>,
    pub modes: strop_picker::query::SearchModes,
    pub recent: super::RecentFiles,
}
/// One picker's view of its ranking actor: whether it is up, the pass it
/// has out, and the query the installed rows answer.
#[derive(Default)]
pub(crate) struct Ranker {
    alive: bool,
    pass: Option<Pass>,
    ranked_query: Option<String>,
}

/// The one pass in flight. Catalog and query changes while it runs
/// coalesce into one `outdated` mark, so only a pass can be outdated.
struct Pass {
    ticket: Ticket<Key>,
    outdated: bool,
}

impl Ranker {
    pub(crate) fn alive(&self) -> bool {
        self.alive
    }

    pub(crate) fn pending(&self) -> bool {
        self.pass.is_some()
    }

    #[cfg(test)]
    pub(crate) fn ticket(&self) -> Option<&Ticket<Key>> {
        self.pass.as_ref().map(|pass| &pass.ticket)
    }

    pub(crate) fn ranked_query(&self) -> Option<&str> {
        self.ranked_query.as_deref()
    }

    /// The installed rows answer `query`.
    pub(crate) fn ranked(&mut self, query: String) {
        self.ranked_query = Some(query);
    }

    /// The installed rows answer no query any more.
    pub(crate) fn unranked(&mut self) {
        self.ranked_query = None;
    }

    /// Stop waiting for the pass in flight: its completion will not match.
    pub(crate) fn abandon(&mut self) {
        self.pass = None;
    }

    /// The actor is gone; true when a pass was still out.
    pub(crate) fn stop(&mut self) -> bool {
        self.alive = false;
        self.pass.take().is_some()
    }

    /// Mark the pass in flight stale: `None` when there is none, else
    /// whether this is the first mark.
    fn outdate(&mut self) -> Option<bool> {
        self.pass
            .as_mut()
            .map(|pass| !std::mem::replace(&mut pass.outdated, true))
    }

    fn begin(&mut self, ticket: Ticket<Key>) {
        self.pass = Some(Pass {
            ticket,
            outdated: false,
        });
    }

    /// End the pass `ticket` names: `None` when it is not the one in
    /// flight, else whether it went stale while it ran.
    fn finish(&mut self, ticket: &Ticket<Key>) -> Option<bool> {
        self.pass
            .take_if(|pass| pass.ticket == *ticket)
            .map(|pass| pass.outdated)
    }
}

/// How a ranking actor's start went, as the job's start reports it (the
/// launch is synchronous): `Replayed` is a start that never ran.
enum Started {
    Replayed,
    Up,
    Failed(String),
}

impl Editor {
    /// Whether the open picker has a ranking pass out. The ticket table
    /// answers, not the picker's own idea of which pass it wants.
    pub(crate) fn ranking_open(&self) -> bool {
        self.picker
            .active
            .as_ref()
            .is_some_and(|glue| self.scheduler.table.ranking_open(glue.id))
    }

    /// Start the open picker's ranking actor. The picker's own ticket is the
    /// start: it ends once the actor is up or has failed to come up, and
    /// between the start and the stop the service is not pending work.
    pub(super) fn start_picker_ranking(&mut self) {
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        let id = glue.id;
        glue.ranker.alive = true;
        let start = self.scheduler.rank_starter();
        let started = std::sync::Arc::new(parking_lot::Mutex::new(Started::Replayed));
        let state = started.clone();
        let job = crate::effect::EngineJob::new("picker.ranker", &id, move |failure| {
            *state.lock() = match failure {
                Some(failure) => Started::Failed(failure.message),
                None => match start(id) {
                    Ok(()) => Started::Up,
                    Err(error) => Started::Failed(format!("picker ranking unavailable: {error}")),
                },
            };
        })
        .key_only();
        self.launch_engine_job(id.0, job);
        let started = std::mem::replace(&mut *started.lock(), Started::Replayed);
        let ended: Outcome<()> = match &started {
            Started::Failed(message) => {
                Outcome::failed(strop_core::worker::FailureKind::Protocol, message.clone())
            }
            Started::Replayed | Started::Up => Outcome::Success(()),
        };
        self.end_engine_ticket(id.0, &ended);
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        match started {
            Started::Failed(message) => {
                glue.ranker.alive = false;
                glue.picker.error = Some(message);
            }
            // A replay starts nothing: the recorded events carry on.
            Started::Replayed | Started::Up => {
                if glue.ranker.ranked_query().is_none() {
                    self.request_picker_ranking();
                }
            }
        }
    }

    pub(crate) fn request_picker_ranking(&mut self) {
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        if !glue.ranker.alive() {
            return;
        }
        // staleness compares against the EFFECTIVE rank query, like the
        // install check below (0051: qualifiers never rank — `language:rust`
        // edits must not clear results while the needle is unchanged)
        let effective = glue
            .picker
            .rank_query
            .clone()
            .unwrap_or_else(|| glue.picker.input.text().to_string());
        if glue.ranker.ranked_query() != Some(effective.as_str()) {
            glue.picker.clear_results();
        }
        if let Some(first) = glue.ranker.outdate() {
            if first {
                self.scheduler.port().rank_cancel_pending(glue.id);
            }
            return;
        }
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                glue.picker.error = Some(error.message);
                return;
            }
        };
        let request = issued.id;
        let filter = glue.picker.filter_request();
        let ticket = Ticket {
            request,
            key: Key {
                picker: glue.id,
                query: filter.query.clone(),
                items: filter.catalog.len(),
            },
        };
        glue.ranker.begin(ticket.clone());
        self.scheduler.table.mark_ranking(request, glue.id);
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Rank(crate::effect::RankJob::new(ticket.key, filter)),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    pub(crate) fn handle_picker_ranking(&mut self, event: Event) {
        // The table first: a pass ends on its `Completed`, whoever is still
        // looking at the picker.
        if let RankingEvent::Completed(completion) = &event.update {
            self.scheduler.handles.remove(&completion.ticket.request);
            if self
                .scheduler
                .table
                .end(completion.ticket.request, &completion.outcome, |_| true)
                .is_none()
            {
                super::super::trace::services::rejected(
                    &*self.scheduler.trace_sink,
                    "picker",
                    "ranking pass not in the table",
                );
                return;
            }
        }
        if matches!(&event.update, RankingEvent::Stopped) {
            // A retirement's ticket is open from the retire to this stop.
            if let Some(ticket) = self.picker.ranking.retiring.remove(&event.picker) {
                self.end_engine_ticket(ticket, &Outcome::Success(()));
            }
        }
        let Some(glue) = self
            .picker
            .active
            .as_mut()
            .filter(|glue| glue.id == event.picker)
        else {
            return;
        };
        match event.update {
            RankingEvent::Completed(completion) => {
                let Some(outdated) = glue.ranker.finish(&completion.ticket) else {
                    return;
                };
                if outdated {
                    self.request_picker_ranking();
                    return;
                }
                match completion.outcome {
                    Outcome::Success(ranking) => {
                        // staleness compares against the EFFECTIVE rank
                        // query (0051: qualifiers never rank — the needle
                        // may differ from the raw input)
                        let effective = glue
                            .picker
                            .rank_query
                            .clone()
                            .unwrap_or_else(|| glue.picker.input.text().to_string());
                        if completion.ticket.key.query != effective
                            || !glue.picker.install_ranking(ranking)
                        {
                            return;
                        }
                        glue.ranker.ranked(completion.ticket.key.query);
                    }
                    Outcome::Failed { failure, .. } => {
                        if failure.kind == strop_core::worker::FailureKind::Protocol {
                            glue.field_query.mark_content_error();
                        }
                        glue.picker.error = Some(failure.message);
                        glue.deferred = None;
                    }
                    Outcome::Cancelled(_) => glue.deferred = None,
                }
            }
            RankingEvent::Stopped => {
                if glue.ranker.stop() {
                    glue.picker.error = Some("picker ranking worker stopped".into());
                    glue.revoke(
                        &mut self.scheduler,
                        strop_core::worker::CancelReason::OwnerClosed,
                    );
                    glue.picker.streaming = false;
                }
            }
        }
        self.finish_search_refresh();
        self.finish_pending_picker_accept();
    }
}
