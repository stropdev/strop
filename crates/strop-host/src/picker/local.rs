//! The real file system behind `PickerIo`.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::cap::HostCaps;
use strop_core::worker::{CancelHandle, Failure};
use strop_core::workspace::ResourceLocation;
use strop_picker::io::{PickerIo, SourceBackend};
use strop_picker::query::SearchQuery;
use strop_picker::{
    DiskShard, InventoryRoot, Project, SearchHost, SelectionPolicy, SourceSink, SourceSnapshot,
};

/// The real file system.
struct LocalPickerIo(HostCaps);

/// The picker's file access, installed on the editor.
pub fn port(caps: &HostCaps) -> Arc<dyn PickerIo> {
    Arc::new(LocalPickerIo(caps.clone()))
}

impl PickerIo for LocalPickerIo {
    fn source(&self) -> Result<Box<dyn SourceBackend>, Failure> {
        Ok(Box::new(crate::picker::worker::SourceWorker::new(&self.0)?))
    }
    fn observe_target(
        &self,
        scope: &Path,
        target: &Path,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Project> {
        crate::picker::catalog::ProjectCatalog::observe_target(
            self.0.files,
            scope,
            target,
            &cancelled,
        )
    }
}

impl SourceBackend for crate::picker::worker::SourceWorker {
    fn files(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        sink: SourceSink,
    ) -> CancelHandle {
        crate::picker::worker::SourceWorker::files(self, root, query, policy, sink)
    }
    fn workspace_symbols(
        &self,
        root: PathBuf,
        query: Arc<SearchQuery>,
        policy: SelectionPolicy,
        snapshots: Vec<SourceSnapshot>,
        sink: SourceSink,
    ) -> CancelHandle {
        crate::picker::worker::SourceWorker::workspace_symbols(
            self, root, query, policy, snapshots, sink,
        )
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
        crate::picker::worker::SourceWorker::search(
            self, query, policy, root, snapshots, host, sink,
        )
    }
    fn set_watching(&self, root: &Path, watching: bool) {
        crate::picker::worker::SourceWorker::set_watching(self, root, watching);
    }
    fn retire_root(&self, root: &Path) {
        crate::picker::worker::SourceWorker::retire_root(self, root);
    }
    fn invalidate(&self, root: &Path, paths: &[PathBuf], rescan: bool) {
        crate::picker::worker::SourceWorker::invalidate(self, root, paths, rescan);
    }
    fn inventory_root(&self, root: &Path) -> Option<InventoryRoot> {
        crate::picker::worker::SourceWorker::inventory_root(self, root)
    }
    fn disk_shard(&self, root: &InventoryRoot, path: &Path) -> Option<Arc<DiskShard>> {
        crate::picker::worker::SourceWorker::disk_shard(self, root, path)
    }
    fn close(&self) {
        crate::picker::worker::SourceWorker::close(self);
    }
}
