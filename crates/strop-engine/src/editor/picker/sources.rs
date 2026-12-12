//! The port's source side: the one [`SourceBackend`] that runs the picker's
//! files walk, workspace symbol walk and content search. It starts with the
//! first run, never at construction, and a run that arrives while another is
//! in flight supersedes it inside the worker (the older run ends
//! `Finished(Cancelled)`).
use crate::effect::{Job, SearchJob, SearchKind};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use strop_core::worker::{CancelHandle, Failure, FailureKind};
use strop_picker::io::{PickerIo, SourceBackend};
use strop_picker::{InventoryRoot, SourceSink};

#[derive(Default)]
pub(crate) struct Sources {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    io: Option<Arc<dyn PickerIo>>,
    worker: Option<Box<dyn SourceBackend>>,
}

impl Sources {
    pub(crate) fn stream(&self, job: Job, sink: SourceSink) -> Result<CancelHandle, Failure> {
        let Job::Search(SearchJob {
            kind,
            root,
            query,
            policy,
            inherit,
            attachments,
            ..
        }) = job
        else {
            return Err(Failure::new(FailureKind::Unavailable, "not a source job"));
        };
        let inputs = attachments.take().unwrap_or_default();
        let mut state = self.state.lock();
        let worker = state.worker(&inherit)?;
        Ok(match kind {
            SearchKind::Files => worker.files(root.path, query, policy, sink),
            SearchKind::WorkspaceSymbols => {
                worker.workspace_symbols(root.path, query, policy, inputs.snapshots, sink)
            }
            SearchKind::Grep => {
                worker.search(query, policy, root, inputs.snapshots, inputs.host, sink)
            }
        })
    }

    pub(crate) fn install(&self, io: Arc<dyn PickerIo>) {
        self.state.lock().io = Some(io);
    }

    pub(crate) fn io(&self) -> Option<Arc<dyn PickerIo>> {
        self.state.lock().io.clone()
    }

    pub(crate) fn watching(&self, root: &Path, watching: bool) {
        if let Some(worker) = &self.state.lock().worker {
            worker.set_watching(root, watching);
        }
    }

    pub(crate) fn retire_root(&self, root: &Path) {
        if let Some(worker) = &self.state.lock().worker {
            worker.retire_root(root);
        }
    }

    pub(crate) fn invalidate(&self, root: &Path, paths: &[PathBuf], rescan: bool) {
        if let Some(worker) = &self.state.lock().worker {
            worker.invalidate(root, paths, rescan);
        }
    }

    pub(crate) fn inventory_root(&self, root: &Path) -> Option<InventoryRoot> {
        self.state.lock().worker.as_ref()?.inventory_root(root)
    }

    pub(crate) fn disk_shard(
        &self,
        root: &InventoryRoot,
        path: &Path,
    ) -> Option<Arc<strop_picker::DiskShard>> {
        self.state.lock().worker.as_ref()?.disk_shard(root, path)
    }

    pub(crate) fn close(&self) {
        if let Some(worker) = &self.state.lock().worker {
            worker.close();
        }
    }
}

impl State {
    /// A worker created after the subscription still inherits its coverage
    /// (0058 S7).
    fn worker(&mut self, inherit: &(PathBuf, bool)) -> Result<&dyn SourceBackend, Failure> {
        if self.worker.is_none() {
            let io = self
                .io
                .as_ref()
                .ok_or_else(|| Failure::new(FailureKind::Unavailable, "no picker I/O installed"))?;
            let worker = io.source()?;
            worker.set_watching(&inherit.0, inherit.1);
            self.worker = Some(worker);
        }
        self.worker
            .as_deref()
            .ok_or_else(|| Failure::new(FailureKind::Unavailable, "source worker is unavailable"))
    }
}
