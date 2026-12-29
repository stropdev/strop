//! strop-core: the buffer. A rope, byte-offset positions, edit ops.
//! No UI, no modes, no grammar — the thing everything else edits.
#![deny(unreachable_pub)]

mod buffer;
pub mod clock;
pub mod cohortguard;
pub mod diagnostics;
pub mod frontend_input;
pub mod fs;
pub mod history;
pub mod id;
pub mod indent;
pub mod languages;
pub mod layout;
pub mod mutguard;
pub mod path_serde;
pub mod process;
mod range;
pub mod refined;
pub mod remote;
pub mod searchguard;
pub mod selection;
pub mod shutdown;
pub mod symbol_kind;
pub mod theme;
pub mod trace;
pub mod viewguard;
pub mod worker;
pub mod workspace;

#[cfg(any(test, feature = "test-support"))]
pub use buffer::UserEdit;
pub use buffer::{
    AdmittedBatch, Buffer, BufferSeed, Change, ChangeOrigin, DiskStamp, EditError, HistoryMove,
    InputEdit, ReadonlyReason, Replacement, SavePlan, SaveReceipt, SaveRequest, SnapshotMap,
};
pub use range::{MotionShape, Range};
