//! Pure directory task/filter keys owned by the files reducer (`#501`, RFC D3).

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::WorkerId;
use strop_core::workspace::ResourceLocation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum DirectoryTask {
    Filter,
    Reload,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FilterKey {
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub location: ResourceLocation,
    pub query: String,
    pub focus: u64,
    pub(crate) task: DirectoryTask,
    pub(crate) draft: Option<WorkerId>,
}
