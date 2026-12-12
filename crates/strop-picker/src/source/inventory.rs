//! Opaque values the engine holds for the I/O half: the inventory ticket, the
//! immutable disk shard of syntax evidence, and the remote search host.
use std::path::PathBuf;
use std::sync::Arc;
use strop_core::worker::{CancelToken, Failure};
use strop_remote::exec::ExecHost;
use strop_syntax::symbols::{Declaration, DeclarationSchema};

/// Where a non-local search runs: resolved on the source thread (it may
/// connect), never on input. There is no local fallback.
pub type SearchHost = Box<dyn FnOnce(&CancelToken) -> Result<ExecHost, Failure> + Send>;

/// Opaque host ticket: a load issued for a previous incarnation cannot
/// publish into the same native root after `:cd` or watch loss.
#[derive(Clone)]
pub struct InventoryRoot {
    root: Arc<PathBuf>,
    epoch: Arc<()>,
}

impl InventoryRoot {
    pub fn new(root: Arc<PathBuf>, epoch: Arc<()>) -> Self {
        Self { root, epoch }
    }
    pub fn root(&self) -> &Arc<PathBuf> {
        &self.root
    }
    pub fn epoch(&self) -> &Arc<()> {
        &self.epoch
    }
}

/// Immutable syntax evidence, not a document revision or semantic binding.
/// Compare the actual source and schema before adopting for another request.
pub struct DiskShard {
    source: Box<[u8]>,
    schema: DeclarationSchema,
    declarations: Box<[Declaration]>,
    allocation: usize,
}

impl DiskShard {
    pub fn new(
        source: Box<[u8]>,
        schema: DeclarationSchema,
        declarations: Box<[Declaration]>,
        allocation: usize,
    ) -> Self {
        Self {
            source,
            schema,
            declarations,
            allocation,
        }
    }

    pub fn source(&self) -> &[u8] {
        &self.source
    }

    pub fn schema(&self) -> DeclarationSchema {
        self.schema
    }

    pub fn declarations(&self) -> &[Declaration] {
        &self.declarations
    }

    /// Bytes this shard owns, for the inventory's retention charge.
    pub fn allocation(&self) -> usize {
        self.allocation
    }
}
