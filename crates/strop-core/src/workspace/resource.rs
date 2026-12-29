//! One resolved resource path on one filesystem: the identity routing,
//! diagnostics, bindings and navigation share (0042). Supersedes
//! strop-lsp's `DocPath`.

use std::path::PathBuf;

use crate::workspace::addr::RemoteEndpoint;
use crate::workspace::filesystem::Filesystem;

/// One resolved path on one filesystem namespace. Always resolved: an
/// unresolved user entry (a `~` home query) is a
/// [`crate::workspace::addr::RemoteLocation`], never a `ResourceLocation`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ResourceLocation {
    pub filesystem: Filesystem,
    #[serde(with = "crate::path_serde")]
    pub path: PathBuf,
}

impl ResourceLocation {
    /// Explicit, lossless clipboard/completion spelling. Display labels are not
    /// used as an input codec, especially for non-UTF-8 names.
    pub fn uri(&self) -> Result<String, crate::workspace::AddressError> {
        if !self.path.is_absolute() {
            return Err(crate::workspace::AddressError::RelativePath);
        }
        if crate::workspace::addr::uri::path_bytes(&self.path).contains(&0) {
            return Err(crate::workspace::AddressError::NulInPath);
        }
        let mut value = match &self.filesystem {
            Filesystem::Local => "file://".to_owned(),
            Filesystem::Remote(endpoint) => {
                return crate::workspace::RemoteFile::from_path(endpoint.clone(), self.path.clone())
                    .map(|file| file.to_string())
            }
        };
        crate::workspace::addr::uri::push_escaped(
            &mut value,
            crate::workspace::addr::uri::path_bytes(&self.path),
        );
        Ok(value)
    }

    pub fn parse_uri(value: &str) -> Result<Self, crate::workspace::AddressError> {
        if value.starts_with("ssh://") {
            let file = crate::workspace::RemoteFile::parse(value)?;
            return Ok(Self::remote(
                file.endpoint().clone(),
                file.path().to_path_buf(),
            ));
        }
        let (filesystem, raw_path) = if let Some(rest) = value.strip_prefix("file://") {
            let path = if rest.starts_with('/') {
                rest
            } else {
                rest.strip_prefix("localhost")
                    .filter(|path| path.starts_with('/'))
                    .ok_or(crate::workspace::AddressError::NonLocalFileAuthority)?
            };
            (Filesystem::Local, path)
        } else {
            return Err(crate::workspace::AddressError::UnsupportedResourceUri);
        };
        let path = crate::workspace::addr::uri::decode_path(raw_path)?;
        if !path.is_absolute() {
            return Err(crate::workspace::AddressError::RelativePath);
        }
        Ok(Self { filesystem, path })
    }
    pub fn local(path: PathBuf) -> Self {
        Self {
            filesystem: Filesystem::Local,
            path,
        }
    }

    pub fn remote(endpoint: RemoteEndpoint, path: PathBuf) -> Self {
        Self {
            filesystem: Filesystem::Remote(endpoint),
            path,
        }
    }

    /// Map an exact resource or descendant through a same-namespace relocation.
    /// Empty relative paths must not append a slash to a regular-file binding.
    pub fn relocated(&self, source: &Self, destination: &Self) -> Option<Self> {
        if self.filesystem != source.filesystem || source.filesystem != destination.filesystem {
            return None;
        }
        let relative = self.path.strip_prefix(&source.path).ok()?;
        Some(Self {
            filesystem: self.filesystem.clone(),
            path: if relative.as_os_str().is_empty() {
                destination.path.clone()
            } else {
                destination.path.join(relative)
            },
        })
    }

    /// Modeline/trace form: the bare path locally, `endpoint + path`
    /// for a remote resource — never an ambiguous local-looking path.
    pub fn label(&self) -> String {
        let path = crate::workspace::directory::display_path(&self.path);
        match &self.filesystem {
            Filesystem::Local => path,
            other @ Filesystem::Remote(_) => format!("{}{path}", other.label()),
        }
    }

    /// The local path, only when this resource is on the local disk.
    /// There is no other way to read the path as a local one.
    pub fn local_path(&self) -> Option<&std::path::Path> {
        match &self.filesystem {
            Filesystem::Local => Some(&self.path),
            Filesystem::Remote(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn remote_resources_never_expose_a_local_path() {
        let endpoint = RemoteEndpoint::parse("ssh://example.com").unwrap();
        let location = ResourceLocation::remote(endpoint, PathBuf::from("/etc/hostname"));
        assert_eq!(location.local_path(), None);
        assert!(location.label().starts_with("ssh://example.com"));
    }

    #[test]
    fn resource_uri_roundtrips_without_namespace_fallback() {
        let local = ResourceLocation::local("/tmp/a b#c%/ssh:literal".into());
        assert_eq!(
            ResourceLocation::parse_uri(&local.uri().unwrap()).unwrap(),
            local
        );
        assert!(ResourceLocation::parse_uri("file://another-host/tmp/a").is_err());
        assert!(ResourceLocation::parse_uri("file:///tmp/%00").is_err());
        assert!(ResourceLocation::parse_uri("container:a/tmp/a").is_err());
    }

    #[test]
    fn non_utf8_names_and_literal_escape_text_have_distinct_display_and_uri() {
        use std::os::unix::ffi::OsStringExt;
        let path = PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/a\xff".to_vec()));
        let resource = ResourceLocation::local(path);
        let literal = ResourceLocation::local("/tmp/a\\xFF".into());
        assert_ne!(resource.label(), literal.label());
        assert_ne!(resource.uri().unwrap(), literal.uri().unwrap());
        assert_eq!(
            ResourceLocation::parse_uri(&resource.uri().unwrap()).unwrap(),
            resource
        );
    }

    #[test]
    fn a_relocation_maps_the_resource_and_what_lies_under_it() {
        let local = |path: &str| ResourceLocation::local(path.into());
        let (from, to) = (local("/a/old"), local("/b/new"));
        assert_eq!(local("/a/old").relocated(&from, &to), Some(local("/b/new")));
        assert_eq!(
            local("/a/old/x/y").relocated(&from, &to),
            Some(local("/b/new/x/y"))
        );
        assert_eq!(local("/a/older").relocated(&from, &to), None);
        assert_eq!(local("/a").relocated(&from, &to), None);
    }

    #[test]
    fn a_relocation_never_crosses_a_namespace() {
        let endpoint = RemoteEndpoint::parse("ssh://example.com").unwrap();
        let other = RemoteEndpoint::parse("ssh://other.example.com").unwrap();
        let local = |path: &str| ResourceLocation::local(path.into());
        let remote = |endpoint: &RemoteEndpoint, path: &str| {
            ResourceLocation::remote(endpoint.clone(), path.into())
        };
        let on = remote(&endpoint, "/a/old");
        let target = remote(&endpoint, "/b/new");
        assert_eq!(
            remote(&endpoint, "/a/old/x").relocated(&on, &target),
            Some(remote(&endpoint, "/b/new/x"))
        );
        // the resource, the source or the destination in another namespace
        assert_eq!(local("/a/old").relocated(&on, &target), None);
        assert_eq!(on.relocated(&local("/a/old"), &target), None);
        assert_eq!(on.relocated(&on, &local("/b/new")), None);
        assert_eq!(on.relocated(&on, &remote(&other, "/b/new")), None);
        assert_eq!(remote(&other, "/a/old").relocated(&on, &target), None);
    }

    #[test]
    fn only_a_local_resource_has_a_local_path() {
        let local = ResourceLocation::local("/tmp/a".into());
        assert_eq!(local.local_path(), Some(Path::new("/tmp/a")));
    }
}
