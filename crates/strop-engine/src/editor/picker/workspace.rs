//! What the workspace-symbols surface holds beyond the picker's rows: the
//! live generation of server replies, the replies waiting for the syntax
//! walk, and each scope project's warm-attach outcome (0063 §2). Lives and
//! dies with the picker that owns it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use strop_core::id::{BufferRevision, DocumentId};

use super::status::ProjectStatus;

/// Replies held back while the syntax walk runs may not exceed this.
const PENDING_BYTES: usize = 16 * 1024 * 1024;

pub(crate) type Reply = (
    strop_lsp::ServerId,
    strop_lsp::PositionEncoding,
    Vec<strop_lsp::ProtoSymbol>,
);

struct Source {
    encoding: strop_lsp::PositionEncoding,
    /// The reply is still outstanding.
    awaited: bool,
}

#[derive(Default)]
pub(crate) struct WorkspaceSymbols {
    /// Bumped on every query change; only its replies merge.
    generation: u64,
    /// Admitted producers of the live generation.
    sources: HashMap<strop_lsp::ServerId, Source>,
    pending: Vec<Reply>,
    pending_bytes: usize,
    /// Rows the syntax walk produced, once it has finished.
    pub(crate) syntax_len: Option<usize>,
    /// The open buffers in scope as the walk saw them.
    pub(crate) buffers: HashMap<PathBuf, (DocumentId, BufferRevision)>,
    /// Keyed by project root and language: the source of truth behind the
    /// picker's pinned status rows.
    project_statuses: Vec<(PathBuf, ProjectStatus)>,
}

impl WorkspaceSymbols {
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Forget every producer and held reply: a new ask supersedes them.
    pub(crate) fn retire_replies(&mut self) {
        self.sources.clear();
        self.pending.clear();
        self.pending_bytes = 0;
    }

    pub(crate) fn begin(&mut self, generation: u64) {
        self.generation = generation;
    }

    pub(crate) fn admit(
        &mut self,
        server: strop_lsp::ServerId,
        encoding: strop_lsp::PositionEncoding,
    ) {
        let source = Source {
            encoding,
            awaited: true,
        };
        self.sources.insert(server, source);
    }

    /// Drop one producer; false when it was not one.
    pub(crate) fn retire_source(&mut self, server: strop_lsp::ServerId) -> bool {
        self.sources.remove(&server).is_some()
    }

    /// `server` produces for this surface in `encoding`.
    pub(crate) fn encodes(
        &self,
        server: strop_lsp::ServerId,
        encoding: strop_lsp::PositionEncoding,
    ) -> bool {
        self.sources
            .get(&server)
            .is_some_and(|source| source.encoding == encoding)
    }

    /// Consume the one reply awaited from `server` for `generation`.
    pub(crate) fn settle(
        &mut self,
        generation: u64,
        server: strop_lsp::ServerId,
        encoding: Option<strop_lsp::PositionEncoding>,
    ) -> bool {
        self.generation == generation
            && self.sources.get_mut(&server).is_some_and(|source| {
                encoding.is_none_or(|encoding| source.encoding == encoding)
                    && std::mem::take(&mut source.awaited)
            })
    }

    /// Hold a reply until the syntax walk finishes; false when it would
    /// exceed the delivery budget, and is dropped.
    pub(crate) fn hold(&mut self, reply: Reply) -> bool {
        let symbols = &reply.2;
        let bytes = symbols.iter().fold(
            symbols
                .capacity()
                .saturating_mul(size_of::<strop_lsp::ProtoSymbol>()),
            |n, s| {
                n.saturating_add(s.name.capacity())
                    .saturating_add(s.container.capacity())
                    .saturating_add(s.location.doc.path.capacity())
            },
        );
        if bytes > PENDING_BYTES.saturating_sub(self.pending_bytes) {
            return false;
        }
        self.pending_bytes += bytes;
        self.pending.push(reply);
        true
    }

    /// The held replies, releasing their budget.
    pub(crate) fn take_held(&mut self) -> Vec<Reply> {
        self.pending_bytes = 0;
        std::mem::take(&mut self.pending)
    }

    pub(crate) fn buffer(&self, path: &Path) -> Option<(DocumentId, BufferRevision)> {
        self.buffers.get(path).copied()
    }

    /// The latest outcome per project and language wins.
    pub(crate) fn record_status(&mut self, root: PathBuf, status: ProjectStatus) {
        match self
            .project_statuses
            .iter_mut()
            .find(|(path, previous)| *path == root && previous.language == status.language)
        {
            Some((_, existing)) => *existing = status,
            None => self.project_statuses.push((root, status)),
        }
    }

    pub(crate) fn project_statuses(&self) -> &[(PathBuf, ProjectStatus)] {
        &self.project_statuses
    }
}
