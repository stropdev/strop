//! The picker's I/O seam. The engine owns no walker, grep or catalog code:
//! it holds a [`PickerIo`] the presentation installs, the way it holds the
//! terminal `Host`. The model crate states what the engine may ask for; the
//! crate that implements it owns the file system access.
use crate::query::SearchQuery;
use crate::source::catalog::Project;
use crate::{DiskShard, InventoryRoot, SearchHost, SelectionPolicy, SourceSink, SourceSnapshot};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use strop_core::worker::{CancelHandle, Failure};
use strop_workspace::ResourceLocation;

/// One running source backend: the files walk, the workspace symbol walk and
/// the content search, with the cache they share. A run that arrives while
/// another is in flight supersedes it (the older run ends cancelled).
pub trait SourceBackend: Send + Sync {
    fn files(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        sink: SourceSink,
    ) -> CancelHandle;
    fn workspace_symbols(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        snapshots: Vec<SourceSnapshot>,
        sink: SourceSink,
    ) -> CancelHandle;
    fn search(
        &self,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        root: ResourceLocation,
        snapshots: Vec<SourceSnapshot>,
        host: Option<SearchHost>,
        sink: SourceSink,
    ) -> CancelHandle;
    /// Push coverage for one scope changed: the editor's subscription was
    /// established (`true`) or lost (`false`).
    fn set_watching(&self, root: &Path, watching: bool);
    fn retire_root(&self, root: &Path);
    fn invalidate(&self, root: &Path, paths: &[PathBuf], rescan: bool);
    fn inventory_root(&self, root: &Path) -> Option<InventoryRoot>;
    fn disk_shard(&self, root: &InventoryRoot, path: &Path) -> Option<Arc<DiskShard>>;
    fn close(&self);
}

/// What the engine asks the file system of the picker's side.
pub trait PickerIo: Send + Sync {
    /// Start a source backend (a worker thread, for the local one).
    fn source(&self) -> Result<Box<dyn SourceBackend>, Failure>;
    /// The project that owns exactly `target` under `scope`, by the same
    /// walk a catalog uses; `None` when the walk does not observe it.
    fn observe_target(
        &self,
        scope: &Path,
        target: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Project>;
}

/// The real file system.
pub struct LocalPickerIo;

impl PickerIo for LocalPickerIo {
    fn source(&self) -> Result<Box<dyn SourceBackend>, Failure> {
        Ok(Box::new(crate::SourceWorker::new()?))
    }
    fn observe_target(
        &self,
        scope: &Path,
        target: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Project> {
        crate::ProjectCatalog::observe_target(scope, target, &cancelled)
    }
}

impl SourceBackend for crate::SourceWorker {
    fn files(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        sink: SourceSink,
    ) -> CancelHandle {
        crate::SourceWorker::files(self, root, query, policy, sink)
    }
    fn workspace_symbols(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        snapshots: Vec<SourceSnapshot>,
        sink: SourceSink,
    ) -> CancelHandle {
        crate::SourceWorker::workspace_symbols(self, root, query, policy, snapshots, sink)
    }
    fn search(
        &self,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        root: ResourceLocation,
        snapshots: Vec<SourceSnapshot>,
        host: Option<SearchHost>,
        sink: SourceSink,
    ) -> CancelHandle {
        crate::SourceWorker::search(self, query, policy, root, snapshots, host, sink)
    }
    fn set_watching(&self, root: &Path, watching: bool) {
        crate::SourceWorker::set_watching(self, root, watching);
    }
    fn retire_root(&self, root: &Path) {
        crate::SourceWorker::retire_root(self, root);
    }
    fn invalidate(&self, root: &Path, paths: &[PathBuf], rescan: bool) {
        crate::SourceWorker::invalidate(self, root, paths, rescan);
    }
    fn inventory_root(&self, root: &Path) -> Option<InventoryRoot> {
        crate::SourceWorker::inventory_root(self, root)
    }
    fn disk_shard(&self, root: &InventoryRoot, path: &Path) -> Option<Arc<DiskShard>> {
        crate::SourceWorker::disk_shard(self, root, path)
    }
    fn close(&self) {
        crate::SourceWorker::close(self);
    }
}
