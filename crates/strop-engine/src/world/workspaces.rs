//! Durable project bindings (0081 §6.2): a workspace is an exact
//! filesystem-namespace/absolute-root pair, not one mutable root per endpoint.
//! Generational IDs keep stale owners from aliasing a later binding, while the
//! incarnation counter advances for every root on a disconnected endpoint.

use std::collections::HashMap;
use std::path::PathBuf;

use strop_core::id::{Arena, WorkspaceId, WorkspaceKind};
use strop_core::workspace::{Filesystem, ResourceLocation};

/// The durable identity of one selected project root.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceKey {
    pub filesystem: Filesystem,
    #[serde(with = "strop_core::path_serde")]
    pub root: PathBuf,
}

impl WorkspaceKey {
    pub fn new(location: ResourceLocation) -> Result<Self, WorkspaceRootError> {
        if !location.path.is_absolute() {
            return Err(WorkspaceRootError::RelativePath);
        }
        Ok(Self {
            filesystem: location.filesystem,
            root: location.path,
        })
    }

    pub fn location(&self) -> ResourceLocation {
        ResourceLocation {
            filesystem: self.filesystem.clone(),
            path: self.root.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WorkspaceRootError {
    #[error("workspace root must be an absolute native path")]
    RelativePath,
    #[error(transparent)]
    Exhausted(#[from] strop_core::id::ArenaExhausted),
}

/// One bound project: which filesystem, anchored where, which incarnation.
pub struct WorkspaceContext {
    pub filesystem: Filesystem,
    /// Always absolute. Directory browsing does not mutate this selected
    /// identity.
    pub root: PathBuf,
    /// Bumps on disconnect; reconnecting the same exact root reuses its ID.
    pub incarnation: u64,
}

impl WorkspaceContext {
    pub fn key(&self) -> WorkspaceKey {
        WorkspaceKey {
            filesystem: self.filesystem.clone(),
            root: self.root.clone(),
        }
    }

    pub(crate) fn location(&self) -> ResourceLocation {
        ResourceLocation {
            filesystem: self.filesystem.clone(),
            path: self.root.clone(),
        }
    }
}

#[derive(Default)]
pub struct WorkspaceRegistry {
    arena: Arena<WorkspaceKind, WorkspaceContext>,
    by_root: HashMap<WorkspaceKey, WorkspaceId>,
}

impl WorkspaceRegistry {
    /// Deliberately select/open an exact project root. Selection is idempotent:
    /// another root on the same endpoint gets an independent durable ID.
    pub fn select_root(
        &mut self,
        root: ResourceLocation,
    ) -> Result<WorkspaceId, WorkspaceRootError> {
        let key = WorkspaceKey::new(root)?;
        if let Some(id) = self.by_root.get(&key) {
            return Ok(*id);
        }
        let id = self.arena.try_insert(WorkspaceContext {
            filesystem: key.filesystem.clone(),
            root: key.root.clone(),
            incarnation: 0,
        })?;
        self.by_root.insert(key, id);
        Ok(id)
    }

    /// Resolve a resource to the longest selected root that covers it in the
    /// same namespace. In particular, `/work/a` does not cover `/work/ab`.
    pub(crate) fn resolve(
        &self,
        resource: &ResourceLocation,
    ) -> Option<(WorkspaceId, &WorkspaceContext)> {
        self.resolve_path(&resource.filesystem, &resource.path)
    }

    /// Borrowed hot-path form: no path/location allocation for labels.
    pub(crate) fn resolve_path(
        &self,
        filesystem: &Filesystem,
        path: &std::path::Path,
    ) -> Option<(WorkspaceId, &WorkspaceContext)> {
        if !path.is_absolute() {
            return None;
        }
        self.arena
            .iter()
            .filter(|(_, context)| {
                context.filesystem == *filesystem && path.starts_with(&context.root)
            })
            .max_by_key(|(_, context)| context.root.components().count())
    }

    pub fn get(&self, id: WorkspaceId) -> Option<&WorkspaceContext> {
        self.arena.get(id)
    }

    #[cfg(test)]
    pub(crate) fn get_mut(&mut self, id: WorkspaceId) -> Option<&mut WorkspaceContext> {
        self.arena.get_mut(id)
    }

    /// Drop one exact selected root (`:cd` leaves the old project): files
    /// under it stop resolving to it. Other roots are untouched.
    pub(crate) fn retire_root(&mut self, root: ResourceLocation) {
        let Ok(key) = WorkspaceKey::new(root) else {
            return;
        };
        if let Some(id) = self.by_root.remove(&key) {
            self.arena.remove(id);
        }
    }

    /// A disconnect ends every project incarnation on that endpoint. If one
    /// counter is exhausted only that exact binding is retired; reconnect binds
    /// a fresh generational ID without disturbing sibling projects.
    pub(crate) fn note_disconnect(&mut self, filesystem: &Filesystem) {
        let affected: Vec<_> = self
            .arena
            .iter()
            .filter(|(_, context)| &context.filesystem == filesystem)
            .map(|(id, _)| id)
            .collect();
        for id in affected {
            let retire = match self.arena.get_mut(id) {
                Some(context) => match context.incarnation.checked_add(1) {
                    Some(next) => {
                        context.incarnation = next;
                        false
                    }
                    None => true,
                },
                None => continue,
            };
            if retire {
                if let Some(context) = self.arena.remove(id) {
                    self.by_root.remove(&context.key());
                }
            }
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (WorkspaceId, &WorkspaceContext)> {
        self.arena.iter()
    }
}
