//! The filesystem namespace a path names: the local disk, or exactly one
//! remote endpoint. Part of identity — two filesystems never share a path,
//! so a remote path can never alias a local path with the same bytes.
//!
//! This supersedes strop-lsp's `FsTarget` (0042): one definition for the
//! editor, LSP, Git and the picker instead of one per consumer. The serde
//! wire shape is unchanged (`Local` / `Remote`), so traces and sessions
//! written before the move still decode.
use crate::workspace::addr::RemoteEndpoint;

/// The filesystem a path names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Filesystem {
    Local,
    Remote(RemoteEndpoint),
}

impl Default for Filesystem {
    /// The local disk: records predating remote filesystems deserialize
    /// as local — never guessed remote.
    fn default() -> Self {
        Self::Local
    }
}

impl Filesystem {
    /// Modeline/trace form: bare for local, the endpoint URI otherwise.
    pub fn label(&self) -> String {
        match self {
            Self::Local => "local".to_string(),
            Self::Remote(endpoint) => endpoint.to_string(),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Remote(_))
    }

    pub fn endpoint(&self) -> Option<&RemoteEndpoint> {
        match self {
            Self::Remote(endpoint) => Some(endpoint),
            Self::Local => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_is_the_default_and_names_no_endpoint() {
        let local = Filesystem::default();
        assert_eq!(local, Filesystem::Local);
        assert!(!local.is_remote());
        assert_eq!(local.endpoint(), None);
        assert_eq!(local.label(), "local");
    }

    #[test]
    fn a_remote_filesystem_is_its_endpoint() {
        let endpoint = RemoteEndpoint::parse("ssh://dev@example.com:2222").unwrap();
        let remote = Filesystem::Remote(endpoint.clone());
        assert!(remote.is_remote());
        assert_eq!(remote.endpoint(), Some(&endpoint));
        assert_eq!(remote.label(), endpoint.to_string());
    }
}
