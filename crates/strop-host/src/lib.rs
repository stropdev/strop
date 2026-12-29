//! strop host edge (`docs/rfcs/2026-12-28-workspace-consolidation-and-reducer-architecture.md`):
//! consolidates the OS process, diagnostic trace, filesystem, Git, LSP, and picker
//! I/O adapters into one edge crate depending only on foundation and service models.

#![deny(unreachable_pub)]

pub mod cap;
mod effect;
pub mod fs;
pub mod git;
pub mod lsp;
pub mod picker;
pub mod process;
pub mod shutdown;
pub mod trace;
pub mod worker;
