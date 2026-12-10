//! The port's source side: the one [`SourceWorker`] that runs the picker's
//! files walk, workspace symbol walk and content search. It starts with the
//! first run, never at construction, and a run that arrives while another is
//! in flight supersedes it inside the worker (the older run ends
//! `Finished(Cancelled)`).
use crate::effect::{Job, SearchJob, SearchKind};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use strop_core::worker::{CancelHandle, Failure, FailureKind};
use strop_picker::{InventoryRoot, SourceSink, SourceWorker};

#[derive(Default)]
pub(crate) struct Sources {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    worker: Option<SourceWorker>,
    /// Roots whose push coverage is established: a worker created after the
    /// subscription still inherits it (0058 S7).
    covered: HashSet<PathBuf>,
}

impl Sources {
    pub(crate) fn stream(&self, job: Job, sink: SourceSink) -> Result<CancelHandle, Failure> {
        let Job::Search(SearchJob {
            kind,
            root,
            query,
            policy,
            attachments,
            ..
        }) = job
        else {
            return Err(Failure::new(FailureKind::Unavailable, "not a source job"));
        };
        let inputs = attachments.take().unwrap_or_default();
        let mut state = self.state.lock();
        let worker = state.worker()?;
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

    pub(crate) fn watching(&self, root: &Path, watching: bool) {
        let mut state = self.state.lock();
        if watching {
            state.covered.insert(root.to_owned());
        } else {
            state.covered.remove(root);
        }
        if let Some(worker) = &state.worker {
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

    pub(crate) fn busy(&self) -> bool {
        self.state
            .lock()
            .worker
            .as_ref()
            .is_some_and(SourceWorker::busy)
    }

    pub(crate) fn close(&self) {
        if let Some(worker) = &self.state.lock().worker {
            worker.close();
        }
    }
}

impl State {
    fn worker(&mut self) -> Result<&SourceWorker, Failure> {
        if self.worker.is_none() {
            let worker = SourceWorker::new()?;
            for root in &self.covered {
                worker.set_watching(root, true);
            }
            self.worker = Some(worker);
        }
        self.worker
            .as_ref()
            .ok_or_else(|| Failure::new(FailureKind::Unavailable, "source worker is unavailable"))
    }
}
