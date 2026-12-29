//! Independent feature reducers (`#501`, RFC D3).
//!
//! Reducers sit strictly above `crate::world` and strictly below `crate::editor`:
//! they own feature state and pure feature transitions, never import `crate::editor`,
//! and never import sibling reducer modules.

pub(crate) mod collect;
pub(crate) mod completion;
pub(crate) mod editing;
pub(crate) mod files;
pub(crate) mod git;
pub(crate) mod lsp;
pub(crate) mod picker;
pub(crate) mod shell;
