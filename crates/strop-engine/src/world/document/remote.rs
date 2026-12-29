//! Remote provenance stays with its real buffer. Live leases never cross replay.
use super::{Document, DocumentSource, JumpRecord};
use strop_core::remote::{ConnectionLease, RemoteSnapshot, Stamp};
use strop_core::workspace::RemoteFile;
use strop_core::Buffer;

#[derive(Clone)]
pub struct RemoteDocument {
    pub file: RemoteFile,
    /// What the read or the last save observed; a `:w` is refused when
    /// the file on the host no longer matches it.
    pub stamp: Stamp,
    pub connection: Option<ConnectionLease>,
    pub return_to: Option<JumpRecord>,
}
impl std::fmt::Debug for RemoteDocument {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RemoteDocument")
            .field("file", &self.file)
            .field("stamp", &self.stamp)
            .field("connected", &self.connection.is_some())
            .finish()
    }
}

impl Document {
    pub(crate) fn remote(mut buffer: Buffer, source: RemoteDocument) -> Self {
        debug_assert!(
            buffer.path.is_none(),
            "remote identity cannot become a local file"
        );
        buffer.name = Some(source.file.to_string());
        let detection = Some(super::detect_indent(buffer.text()));
        let shebang = strop_syntax::languages::shebang_in(buffer.text());
        Self {
            buf: buffer,
            syntax_hint: None,
            shebang,
            indent: super::Indent::default(),
            indent_override: super::IndentOverride::default(),
            detection,
            source: DocumentSource::Remote(Box::new(source)),
            external_change: None,
            loan: None,
            last_view: None,
        }
    }
    pub(crate) fn remote_snapshot(snapshot: RemoteSnapshot) -> Self {
        Self::remote(
            snapshot.buffer,
            RemoteDocument {
                file: snapshot.file,
                stamp: snapshot.stamp,
                connection: Some(snapshot.connection),
                return_to: None,
            },
        )
    }
    pub(crate) fn remote_metadata(&self) -> Option<&RemoteDocument> {
        match &self.source {
            DocumentSource::Remote(source) => Some(source),
            _ => None,
        }
    }
}

impl Document {
    pub(crate) fn return_point(&self) -> Option<&JumpRecord> {
        match &self.source {
            DocumentSource::Surface(surface) => surface.content.return_point(),
            DocumentSource::Remote(source) => source.return_to.as_ref(),
            DocumentSource::Directory(source) => source.return_to.as_ref(),
            DocumentSource::Output { return_to } | DocumentSource::Help { return_to, .. } => {
                return_to.as_ref()
            }
            _ => None,
        }
    }
    pub(crate) fn return_point_mut(&mut self) -> Option<&mut JumpRecord> {
        match &mut self.source {
            DocumentSource::Surface(surface) => surface.content.return_slot().as_mut(),
            DocumentSource::Remote(source) => source.return_to.as_mut(),
            DocumentSource::Directory(source) => source.return_to.as_mut(),
            DocumentSource::Output { return_to } | DocumentSource::Help { return_to, .. } => {
                return_to.as_mut()
            }
            _ => None,
        }
    }
    pub(crate) fn set_return_point(&mut self, point: JumpRecord) {
        match &mut self.source {
            DocumentSource::Surface(surface) => surface.content.set_return_point(point),
            DocumentSource::Remote(source) => source.return_to = Some(point),
            DocumentSource::Directory(source) => source.return_to = Some(point),
            DocumentSource::Output { return_to } | DocumentSource::Help { return_to, .. } => {
                *return_to = Some(point)
            }
            _ => {}
        }
    }
}
