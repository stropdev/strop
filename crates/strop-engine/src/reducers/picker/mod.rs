//! Picker feature reducer models, recent-file MRU, and preview cache types (`#501`, RFC D3).

pub(crate) mod recent;

use std::collections::HashMap;
use strop_core::worker::CancelReason;
use strop_core::workspace::{RemoteEndpoint, ResourceLocation};

use crate::effect::PickerId;
pub use recent::RecentFiles;

/// One supervised preview read: the picker instance it serves and the
/// namespace-qualified resource being read.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PreviewKey {
    pub picker: PickerId,
    pub path: ResourceLocation,
}

#[derive(Debug, Clone)]
pub struct PreparedPreview {
    pub rope: ropey::Rope,
}

impl From<String> for PreparedPreview {
    fn from(text: String) -> Self {
        Self {
            rope: ropey::Rope::from_str(&text),
        }
    }
}

impl serde::Serialize for PreparedPreview {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.rope)
    }
}

impl<'de> serde::Deserialize<'de> for PreparedPreview {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::from)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewSource {
    Buffer(strop_core::id::DocumentId),
    Cached(ResourceLocation),
    Loading,
    Failed(String),
    Cancelled(CancelReason),
}

/// What the preview header names (0088 §2 "File names").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewTitle {
    pub authority: Option<String>,
    pub path: String,
}

impl PreviewTitle {
    pub(crate) fn local(path: impl Into<String>) -> Self {
        Self {
            authority: None,
            path: path.into(),
        }
    }

    pub(crate) fn remote(endpoint: &RemoteEndpoint, path: &std::path::Path) -> Self {
        Self {
            authority: Some(format!("ssh:{}", endpoint.host())),
            path: strop_core::workspace::directory::display_path(path),
        }
    }

    pub(crate) fn of(location: &ResourceLocation) -> Self {
        match location.filesystem.endpoint() {
            Some(endpoint) => Self::remote(endpoint, &location.path),
            None => Self::local(strop_core::workspace::directory::display_path(
                &location.path,
            )),
        }
    }
}

pub struct PreviewEntry {
    pub rope: ropey::Rope,
    /// Detected once at load: the path, else the rope's shebang.
    pub language: Option<strop_syntax::languages::LanguageId>,
}

pub type Previews = HashMap<ResourceLocation, PreviewEntry>;
