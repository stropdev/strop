//! The port's ranking side: one ranking actor per open picker, owned here and
//! reached by the picker's id. Updates leave through the sink the scheduler
//! gave at start, so they ride the one channel.
use crate::effect::{PickerId, RankKey, RankSink};
use parking_lot::Mutex;
use std::collections::HashMap;
use strop_core::worker::Ticket;
use strop_picker::{FilterRequest, Picker, RankingWorker};

#[derive(Default)]
pub(crate) struct Rankers {
    actors: Mutex<HashMap<PickerId, RankingWorker<RankKey>>>,
}

impl Rankers {
    pub(crate) fn start(&self, picker: PickerId, sink: RankSink) -> std::io::Result<()> {
        let worker = RankingWorker::start(sink)?;
        self.actors.lock().insert(picker, worker);
        Ok(())
    }

    pub(crate) fn submit(
        &self,
        picker: PickerId,
        ticket: Ticket<RankKey>,
        filter: FilterRequest,
    ) -> std::io::Result<()> {
        match self.actors.lock().get(&picker) {
            Some(worker) => worker.submit(ticket, filter),
            None => Err(std::io::Error::other("picker ranking worker is absent")),
        }
    }

    pub(crate) fn cancel_pending(&self, picker: PickerId) {
        if let Some(worker) = self.actors.lock().get(&picker) {
            worker.cancel_pending();
        }
    }

    pub(crate) fn release(&self, picker: PickerId) {
        self.actors.lock().remove(&picker);
    }

    pub(crate) fn retire(&self, picker: PickerId, model: Picker) -> std::io::Result<()> {
        let worker = self.actors.lock().remove(&picker);
        match worker {
            Some(worker) => worker.retire(model),
            None => {
                drop(model);
                Ok(())
            }
        }
    }
}
