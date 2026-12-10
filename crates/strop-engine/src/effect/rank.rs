//! The ranking family's identity and events: what a picker's ranking actor
//! posts on the scheduler's channel. The actor itself lives in the port.
use super::PickerId;
use strop_picker::RankingEvent;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Key {
    pub picker: PickerId,
    pub query: String,
    pub items: usize,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Event {
    pub picker: PickerId,
    pub update: RankingEvent<Key>,
}

/// Where a ranking actor posts its updates; `false` once nothing listens.
pub type RankSink = Box<dyn Fn(RankingEvent<Key>) -> bool + Send>;
