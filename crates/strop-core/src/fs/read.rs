//! The read port's data: where a read may land, its limits, and what it returns.
use crate::workspace::{Observation, ResourceLocation};
use std::path::PathBuf;

/// Where a read may land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// A path the user named.
    Anywhere,
    /// A path the editor produced (a search hit, a replace plan): the
    /// resolved file must be under this root.
    Within(ResourceLocation),
}

/// What every read passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// A longer file is refused: checked on the open descriptor, enforced
    /// while reading, so a file that grows during the read is still refused.
    pub max_bytes: u64,
    pub scope: Scope,
}

impl Limits {
    /// A document the user opens. No size limit is decided yet (`fs.md`).
    pub const DOCUMENT: Self = Self {
        max_bytes: u64::MAX,
        scope: Scope::Anywhere,
    };
    /// A preview reads at most 512 KiB.
    pub const PREVIEW: Self = Self {
        max_bytes: 512 * 1024,
        scope: Scope::Anywhere,
    };
}

/// A whole file, as text, with the evidence it came from.
#[derive(Debug, Clone)]
pub struct Read {
    pub rope: ropey::Rope,
    /// Of the descriptor the text was read from, taken before the first
    /// byte and again after the last: the two agree or the read is `Busy`.
    pub observation: Observation,
    /// The path with its links resolved: the file's identity.
    pub canonical: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_reads_at_most_512_kib_and_a_document_has_no_limit() {
        assert_eq!(Limits::PREVIEW.max_bytes, 524_288);
        assert_eq!(Limits::DOCUMENT.max_bytes, u64::MAX);
    }
}
