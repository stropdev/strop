//! The filesystem model: read limits and results, listed directories,
//! notification data and the protocol-file rule. Pure data and rules; every
//! native effect lives in `strop-fs-io` (#532).
#![deny(unreachable_pub)]

pub mod listing;
pub mod notify;
mod protocol;
pub mod read;

pub use listing::{parent, ListedDirectory, ObservedEntry};
pub use protocol::is_protocol_path;
pub use read::{Limits, Read, Scope};
