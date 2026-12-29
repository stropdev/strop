//! The filesystem model: read limits and results, listed directories,
//! notification data, batch orchestration, and the local filesystem port.
//! Pure data and rules; every native effect lives in `strop-host::fs` (#500).

pub mod batch;
pub mod listing;
pub mod notify;
pub mod port;
mod protocol;
pub mod read;

pub use listing::{assemble, parent, sort_entries, ListedDirectory, ObservedEntry};
pub use port::{Environment, FileStat, LocalFsPort, PublishError, UnavailableLocalFs, WatcherPort};
pub use protocol::is_protocol_path;
pub use read::{Limits, Read, Scope};
