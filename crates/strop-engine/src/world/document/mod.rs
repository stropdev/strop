//! Pure document model, surfaces, directories, remote metadata, and indentation
//! state (`#501`, RFC D3 `World.docs`).

pub(crate) mod directory;
pub(crate) mod indentation;
pub(crate) mod remote;
pub(crate) mod surfaces;

use strop_core::Buffer;

pub use directory::Directory;
pub(crate) use indentation::{detect_indent, Detection, Indent, IndentOverride, IndentSource};
pub use remote::RemoteDocument;
pub use surfaces::{DiffRow, DocumentSource, Surface};

pub(crate) use crate::world::jumps::JumpRecord;

/// How a document's file on disk diverged from the buffer's baseline
/// underneath open edits (or vanished under a clean buffer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ExternalChange {
    Changed,
    Deleted,
}

/// One document: the text buffer plus everything that used to live in
/// parallel vectors keyed by buffer index (0014 wave 2). One struct,
/// one arena — the alignment invariant is the type system now.
pub struct Document {
    /// Private: the text changes only through `Editor::transact`.
    buf: Buffer,
    pub(crate) syntax_hint: Option<std::path::PathBuf>,
    /// The language the first line's shebang named when the text last
    /// met the disk — open, write, reload (0111 decision 7). A shebang
    /// typed into an extensionless file takes effect at `:w`.
    pub(crate) shebang: Option<strop_syntax::languages::LanguageId>,
    /// Resolved at open/reload and after `:tab-size`/`:indent-style`
    /// (0051 R08): manual override → detection → config.
    pub indent: Indent,
    /// Explicit `:tab-size N` / `:indent-style …` choices; they survive
    /// reloads and config refreshes, and other buffers never touch them.
    pub indent_override: IndentOverride,
    /// What the last detection pass concluded (None until the text
    /// has been read) — `:explain` reports it with the counts it read.
    pub detection: Option<Detection>,
    /// What backs this document (0021 §4): the surface payload lives in
    /// the source variant; readonly derives from it at construction.
    pub source: DocumentSource,
    /// A notification hint or refused `:w` observed the file change or
    /// disappear underneath this buffer (0058 §2, #1063): the buffer is
    /// preserved untouched, the save path's disk-baseline check keeps its
    /// refusal, and only a fresh observation (guarded reload, save) clears
    /// this.
    pub external_change: Option<ExternalChange>,
    /// Loaded in the background by a collection build (0101 §6.1): the
    /// buffer revision at load. Cleared for good once the document is on
    /// screen, so an unvisited loan closes when the last collection
    /// holding it closes — while a visited or edited buffer stays in
    /// the session.
    pub(crate) loan: Option<strop_core::id::BufferRevision>,
    /// Last view in this document when the user left it; new windows on it
    /// start here. Updated only when the user actually navigates away.
    pub(crate) last_view: Option<JumpRecord>,
}

impl Document {
    /// What the document is called: a workspace-relative path, a remote
    /// file's URI, or a scratch's name. Borrowed where the
    /// document already holds the text, so a frame naming it allocates
    /// nothing.
    pub(crate) fn label(&self, cwd: &std::path::Path) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;
        if let Some(remote) = self.remote_metadata() {
            Cow::Owned(remote.file.to_string())
        } else if let Some(path) = &self.buf.path {
            path.strip_prefix(cwd).unwrap_or(path).to_string_lossy()
        } else {
            match &self.buf.name {
                Some(name) => Cow::Borrowed(name),
                None => Cow::Borrowed("[scratch]"),
            }
        }
    }

    pub(crate) fn documentation(mut buffer: Buffer) -> Self {
        buffer.name = Some("documentation".into());
        let mut document = Self::output(buffer);
        document.syntax_hint = Some(std::path::PathBuf::from("documentation.md"));
        document
    }

    /// The buffer, to read.
    pub fn buf(&self) -> &Buffer {
        &self.buf
    }

    /// The buffer, to change its text. The lease a transaction holds is
    /// the one caller; `edit-gate.py` keeps it so.
    pub(crate) fn text_mut(&mut self) -> &mut Buffer {
        &mut self.buf
    }

    /// The buffer's flags, binding and history bookkeeping: everything about
    /// it but its text.
    pub fn meta(&mut self) -> BufferMeta<'_> {
        BufferMeta(&mut self.buf)
    }

    /// A folder's pending-edit draft with the text it describes.
    pub(crate) fn draft_with_buffer(
        &mut self,
    ) -> Option<(&mut crate::world::draft::Draft, &Buffer)> {
        let DocumentSource::Directory(source) = &mut self.source else {
            return None;
        };
        Some((source.draft.as_mut()?, &self.buf))
    }

    /// The buffer, by value.
    pub(crate) fn into_buffer(self) -> Buffer {
        self.buf
    }

    pub fn new(buf: Buffer) -> Self {
        let detection = Some(detect_indent(buf.text()));
        let shebang = strop_syntax::languages::shebang_in(buf.text());
        Self {
            buf,
            syntax_hint: None,
            shebang,
            indent: Indent::default(),
            indent_override: IndentOverride::default(),
            detection,
            source: DocumentSource::File,
            external_change: None,
            loan: None,
            last_view: None,
        }
    }

    /// A scratch document (no file).
    pub(crate) fn scratch(buf: Buffer) -> Self {
        let detection = Some(detect_indent(buf.text()));
        let shebang = strop_syntax::languages::shebang_in(buf.text());
        Self {
            buf,
            syntax_hint: None,
            shebang,
            indent: Indent::default(),
            indent_override: IndentOverride::default(),
            detection,
            source: DocumentSource::Scratch,
            external_change: None,
            loan: None,
            last_view: None,
        }
    }

    /// A git-memory surface: job-owned content, readonly derived from
    /// the source — not set by hand (0021 §4).
    pub fn surface(mut buf: Buffer, surface: Surface, context: strop_git::GitContext) -> Self {
        buf.set_readonly(strop_core::ReadonlyReason::GitSurface);
        Self {
            buf,
            syntax_hint: None,
            shebang: None,
            indent: Indent::default(),
            source: DocumentSource::Surface(Box::new(surfaces::GitSurface {
                context,
                content: surface,
            })),
            external_change: None,
            loan: None,
            last_view: None,
            indent_override: IndentOverride::default(),
            detection: None,
        }
    }

    /// Named virtual content (`:!cmd` output, help, the undo browser):
    /// readonly derived from the source.
    pub(crate) fn output(mut buf: Buffer) -> Self {
        buf.set_readonly(strop_core::ReadonlyReason::Output);
        Self {
            buf,
            syntax_hint: None,
            shebang: None,
            indent: Indent::default(),
            indent_override: IndentOverride::default(),
            detection: None,
            source: DocumentSource::Output { return_to: None },
            external_change: None,
            loan: None,
            last_view: None,
        }
    }

    /// The help page (0112): readonly output carrying its typed lines.
    pub(crate) fn help(buf: Buffer, page: crate::view::help::HelpPage) -> Self {
        let mut document = Self::output(buf);
        document.source = DocumentSource::Help {
            page: Box::new(page),
            return_to: None,
        };
        document
    }

    /// The help page's model, when this document is help.
    pub fn help_page(&self) -> Option<&crate::view::help::HelpPage> {
        match &self.source {
            DocumentSource::Help { page, .. } => Some(page),
            _ => None,
        }
    }

    /// The language analysis colours this document with: its syntax
    /// path's basename or extension, else the shebang recorded when the
    /// text last met the disk.
    pub(crate) fn syntax_language(&self) -> Option<strop_syntax::languages::LanguageId> {
        let path = self.syntax_path()?;
        strop_syntax::languages::detect_id(path, None).or(self.shebang)
    }

    /// Re-read the shebang: the text just met the disk (write, reload).
    pub(crate) fn redetect_syntax(&mut self) {
        self.shebang = strop_syntax::languages::shebang_in(self.buf.text());
    }

    /// Read the indentation the text shows again (indent detection RFC).
    pub(crate) fn redetect_indent(&mut self) {
        self.detection = Some(detect_indent(self.buf.text()));
    }

    /// Syntax identity is data; parsers live on the display-analysis worker.
    pub(crate) fn syntax_path(&self) -> Option<&std::path::Path> {
        if let Some(path) = &self.syntax_hint {
            return Some(path);
        }
        match &self.source {
            DocumentSource::Remote(source) => Some(source.file.path()),
            DocumentSource::Surface(source) => match &source.content {
                Surface::Diff {
                    commit: Some(commit),
                    ..
                } => Some(&commit.current),
                Surface::Diff { hunks, .. } => Some(std::path::Path::new(hunks.label())),
                _ => None,
            },
            DocumentSource::File | DocumentSource::Scratch => self.buf.path.as_deref(),
            DocumentSource::Directory(_)
            | DocumentSource::Output { .. }
            | DocumentSource::Help { .. } => None,
        }
    }

    pub(crate) fn matches_target(&self, target: &crate::files::FileTarget) -> bool {
        match (&self.source, target) {
            (DocumentSource::Remote(source), crate::files::FileTarget::Remote(location)) => {
                location.absolute_file() == Some(&source.file)
            }
            (DocumentSource::Directory(source), target) => {
                target.matches_location(&source.location)
            }
            (DocumentSource::File, crate::files::FileTarget::Local(path)) => {
                self.buf.path.as_ref() == Some(path)
                    || self.buf.file_identity() == Some(path.as_path())
            }
            _ => false,
        }
    }

    pub(crate) fn file_target(&self, cwd: &std::path::Path) -> Option<crate::files::FileTarget> {
        use crate::files::FileTarget;
        match &self.source {
            DocumentSource::Remote(source) => Some(FileTarget::Remote(source.file.clone().into())),
            DocumentSource::Directory(source) => FileTarget::from_location(&source.location).ok(),
            _ => self
                .buf
                .file_identity()
                .or(self.buf.path.as_deref())
                .map(|path| FileTarget::Local(cwd.join(path))),
        }
    }

    /// The surface payload, when this document is one.
    pub(crate) fn surface_payload(&self) -> Option<&Surface> {
        match &self.source {
            DocumentSource::Surface(s) => Some(&s.content),
            _ => None,
        }
    }

    /// Mutable surface payload, when this document is one.
    pub(crate) fn surface_payload_mut(&mut self) -> Option<&mut Surface> {
        match &mut self.source {
            DocumentSource::Surface(s) => Some(&mut s.content),
            _ => None,
        }
    }

    pub(crate) fn git_context(&self) -> Option<&strop_git::GitContext> {
        match &self.source {
            DocumentSource::Surface(surface) => Some(&surface.context),
            _ => None,
        }
    }
}

/// What a document's buffer lets the engine change besides its text. There
/// is no way from here to the rope.
pub struct BufferMeta<'a>(&'a mut Buffer);

impl BufferMeta<'_> {
    pub(crate) fn set_readonly(&mut self, reason: strop_core::ReadonlyReason) {
        self.0.set_readonly(reason);
    }
    pub(crate) fn clear_readonly(&mut self) {
        self.0.clear_readonly();
    }
    pub(crate) fn set_readonly_flag(&mut self, readonly: bool) {
        self.0.readonly = readonly;
    }
    pub(crate) fn set_trace_sink(
        &mut self,
        sink: std::sync::Arc<dyn strop_core::trace::EventSink>,
    ) {
        self.0.set_trace_sink(sink);
    }
    pub(crate) fn mark_clean(&mut self) {
        self.0.mark_clean();
    }
    pub(crate) fn mark_dirty(&mut self) {
        self.0.mark_dirty();
    }
    pub fn mark_modified(&mut self) {
        self.0.mark_modified();
    }
    pub(crate) fn set_name(&mut self, name: Option<String>) {
        self.0.name = name;
    }
    pub(crate) fn path_mut(&mut self) -> &mut Option<std::path::PathBuf> {
        &mut self.0.path
    }
    pub(crate) fn install_line_layouts(
        &mut self,
        revision: strop_core::id::BufferRevision,
        layouts: &[strop_core::layout::PreparedLineLayout],
    ) -> bool {
        self.0.install_line_layouts(revision, layouts)
    }
    pub(crate) fn relocate_file_binding(
        &mut self,
        canonical: std::path::PathBuf,
        stamp: Option<strop_core::DiskStamp>,
    ) {
        self.0.relocate_file_binding(canonical, stamp);
    }
    pub(crate) fn settle_group(&mut self, at: Option<u64>) {
        self.0.settle_group(at);
    }
    pub(crate) fn detach_file_binding(&mut self) {
        self.0.detach_file_binding();
    }
    pub fn adopt_file_binding(&mut self, observed: &Buffer) {
        self.0.adopt_file_binding(observed);
    }
    pub(crate) fn accept_save(&mut self, receipt: strop_core::SaveReceipt) -> bool {
        self.0.accept_save(receipt)
    }
    pub(crate) fn acknowledge_saved_revision(
        &mut self,
        revision: strop_core::id::BufferRevision,
    ) -> bool {
        self.0.acknowledge_saved_revision(revision)
    }
    pub(crate) fn forget_history(&mut self) {
        self.0.forget_history();
    }
    pub fn open_step(&mut self) -> strop_core::history::Step {
        self.0.open_step()
    }
    pub(crate) fn close_step(
        &mut self,
        step: strop_core::history::Step,
        at: Option<u64>,
    ) -> strop_core::history::Closed {
        self.0.close_step(step, at)
    }
    pub(crate) fn keep_selections(
        &mut self,
        depth: usize,
        before: strop_core::selection::SelectionSet,
        after: strop_core::selection::SelectionSet,
    ) {
        self.0.keep_selections(depth, before, after);
    }
}
