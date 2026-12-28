//! Process capture and thread spawning (#531): the side doors `strop-core` does not own.
//! `strop-core` keeps the pure types (`Ticket`, `Completion`, `Outcome`, the cancel state
//! machine); this crate owns the code that starts threads and child processes.

#![deny(unreachable_pub)]

pub mod cap;
mod effect;
pub mod process;
pub mod shutdown;
pub mod worker;
