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

/// One ranking request: plain identity (picker, query, catalog size) with the
/// catalog snapshot itself in a take-once cell the tape never records.
#[derive(Clone)]
pub struct RankJob {
    pub key: Key,
    filter: std::sync::Arc<parking_lot::Mutex<Option<strop_picker::FilterRequest>>>,
}

impl RankJob {
    pub(crate) fn new(key: Key, filter: strop_picker::FilterRequest) -> Self {
        Self {
            key,
            filter: std::sync::Arc::new(parking_lot::Mutex::new(Some(filter))),
        }
    }

    pub(crate) fn take(&self) -> Option<strop_picker::FilterRequest> {
        self.filter.lock().take()
    }

    /// The request the tape records: the legacy `{request, key}` ticket.
    pub(crate) fn request(&self, id: super::TicketId) -> serde_json::Value {
        serde_json::json!({"request": id, "key": self.key})
    }
}

impl std::fmt::Debug for RankJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RankJob").field("key", &self.key).finish()
    }
}
impl PartialEq for RankJob {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl Eq for RankJob {}
impl serde::Serialize for RankJob {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.key.serialize(serializer)
    }
}
