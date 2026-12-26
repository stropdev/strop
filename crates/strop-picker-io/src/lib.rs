//! The picker's file system edge: the source worker, the inventory cache, the
//! file walk, grep, the project catalog and the symbol scan. strop-picker
//! states what the engine may ask for (`PickerIo`); this crate answers it with
//! the real file system, and the presentation installs it at startup.
#![deny(unreachable_pub)]

mod cache;
mod catalog;
mod grep;
mod jobs;
#[cfg(test)]
mod lifecycle_traces;
mod local;
mod remote;
mod rows;
mod selection;
mod snapshots;
mod symbols;
mod worker;

pub use local::LocalPickerIo;
pub use worker::SourceWorker;

#[cfg(test)]
mod testing {
    use strop_picker::query::{schema, SearchModes, SearchQuery};

    /// Parse for the widest surface (Search, no toggles).
    pub(crate) fn parse_search(input: &str) -> SearchQuery {
        SearchQuery::parse(input, &schema::SEARCH, SearchModes::default())
    }
}
