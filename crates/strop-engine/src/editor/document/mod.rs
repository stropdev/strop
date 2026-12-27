//! The document lifecycle (0014 wave 2): the Document struct, the
//! arena accessors, open/close/scratch, MRU. One document owns its text,
//! highlighter, and git surface — no parallel vectors.

use strop_core::Buffer;

mod indentation;
pub(crate) mod remote;
pub(crate) mod surfaces;
pub(crate) use indentation::{detect_indent, Detection, Indent, IndentOverride, IndentSource};
mod directory;
pub use directory::Directory;
pub use remote::RemoteDocument;
mod close;
pub(crate) mod snapshot;

pub(crate) use super::jumps::JumpRecord;
pub use surfaces::{DiffRow, DocumentSource, Surface};

use super::Editor;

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
    /// screen after an event, or once it is edited; while it stands and
    /// nothing holds the document, the collection's close releases it.
    pub(crate) loan: Option<strop_core::id::BufferRevision>,
    /// The last pane to leave this buffer supplies the fallback for a new pane.
    pub(crate) last_view: Option<JumpRecord>,
}

impl Document {
    /// What the document is called: a workspace-relative path, a remote
    /// file's URI, a terminal's or a scratch's name. Borrowed where the
    /// document already holds the text, so a frame naming it allocates
    /// nothing.
    pub(crate) fn label(&self, cwd: &std::path::Path) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;
        if let DocumentSource::Terminal(terminal) = &self.source {
            // `term://{cwd}//{N}:{program}` — the buffer carries its own
            // Neovim-style name; the launch identity is immutable.
            match &self.buf.name {
                Some(name) => Cow::Borrowed(name),
                None => Cow::Owned(super::terminal::terminal_name(
                    terminal.session,
                    &terminal.launch,
                    "sh",
                )),
            }
        } else if let Some(remote) = self.remote_metadata() {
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
    pub(in crate::editor) fn text_mut(&mut self) -> &mut Buffer {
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
    ) -> Option<(&mut super::filesystem::draft::Draft, &Buffer)> {
        let DocumentSource::Directory(source) = &mut self.source else {
            return None;
        };
        Some((source.draft.as_mut()?, &self.buf))
    }

    /// The buffer, by value.
    pub(crate) fn into_buffer(self) -> Buffer {
        self.buf
    }

    pub fn new(mut buf: Buffer) -> Self {
        buf.set_trace_sink(strop_trace_io::global_events());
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
    pub(crate) fn scratch(mut buf: Buffer) -> Self {
        buf.set_trace_sink(strop_trace_io::global_events());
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
        buf.set_trace_sink(strop_trace_io::global_events());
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
    /// readonly derived from the source. Temporary surfaces opened
    /// through [`Editor::open_temporary_output`] also carry the return
    /// point `:q` restores (0051 §7 R07).
    pub(crate) fn output(mut buf: Buffer) -> Self {
        buf.set_trace_sink(strop_trace_io::global_events());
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
    pub(crate) fn help(buf: Buffer, page: super::help::HelpPage) -> Self {
        let mut document = Self::output(buf);
        document.source = DocumentSource::Help {
            page: Box::new(page),
            return_to: None,
        };
        document
    }

    /// The help page's model, when this document is help.
    pub fn help_page(&self) -> Option<&super::help::HelpPage> {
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

    /// Read the indentation the text shows again (indent detection RFC):
    /// a reload replaced it, or `auto` cleared an override. Never while
    /// editing — an indent that changes under an Insert session is worse
    /// than a stale one.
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
            | DocumentSource::Help { .. }
            | DocumentSource::Terminal(_) => None,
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

impl Editor {
    /// Mark a document most-recently-used. Engine-internal (0056 AR02):
    /// MRU order follows admitted navigation, never a frontend write.
    pub(crate) fn touch_mru(&mut self, i: strop_core::id::DocumentId) {
        self.mru.retain(|&x| x != i);
        self.mru.insert(0, i);
    }

    /// The current document. Invariant: the editor always has one live
    /// document while it runs (closing the last one sets should_quit).
    pub fn cur(&self) -> &Document {
        self.docs
            .get(self.current())
            .expect("invariant: current document is live")
    }

    /// The current buffer's flags (readonly, dirty): state about the text,
    /// not the text. A change of the text goes through `transact`.
    fn current_buffer_flags(&mut self) -> Option<&mut Buffer> {
        let current = self.current();
        self.docs.get_mut(current).map(|document| &mut document.buf)
    }

    pub(crate) fn set_readonly(&mut self, reason: strop_core::ReadonlyReason) {
        if let Some(buf) = self.current_buffer_flags() {
            buf.set_readonly(reason);
        }
    }

    pub(crate) fn clear_readonly(&mut self) {
        if let Some(buf) = self.current_buffer_flags() {
            buf.clear_readonly();
        }
    }

    pub(crate) fn mark_dirty(&mut self) {
        if let Some(buf) = self.current_buffer_flags() {
            buf.mark_dirty();
        }
    }

    pub fn mark_modified(&mut self) {
        if let Some(buf) = self.current_buffer_flags() {
            buf.mark_modified();
        }
    }

    pub fn buf(&self) -> &Buffer {
        &self.cur().buf
    }

    /// Fixture hooks (tests only): the current buffer's binding and flags.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_path(&mut self, path: Option<std::path::PathBuf>) {
        let current = self.current();
        if let Some(document) = self.docs.get_mut(current) {
            *document.meta().path_mut() = path;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_name(&mut self, name: Option<String>) {
        let current = self.current();
        if let Some(document) = self.docs.get_mut(current) {
            document.meta().set_name(name);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_readonly(&mut self, readonly: bool) {
        let current = self.current();
        if let Some(document) = self.docs.get_mut(current) {
            document.meta().set_readonly_flag(readonly);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_dirty(&mut self) {
        self.mark_dirty();
    }

    /// Fixture hook (tests only): text inserted as a batch that leaves the
    /// active cursors where they were.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_insert(&mut self, at: usize, text: &str) {
        let document = self.current();
        let base = self.buf().revision();
        let before = self.sels().clone();
        let edits = vec![strop_core::Replacement::new(
            strop_core::Range::charwise(at, at),
            text,
        )];
        assert!(
            self.apply(document, base, edits, false).is_ok(),
            "a fixture edit is admitted"
        );
        *self.sels_mut() = before;
    }

    /// One document by id, for ids the engine itself hands out and keeps
    /// live: pane/window bindings ([`Editor::view`], [`Editor::panes`],
    /// prepared-view windows) are rebound before their document closes,
    /// so a stale id here is an engine bug, not user input — that
    /// invariant is what the panic reports (0014 wave 2). Ids the
    /// frontend holds across turns (a remembered row, a cached source)
    /// can legitimately outlive their document: look those up through
    /// [`Editor::document`] and handle `None`.
    pub fn doc(&self, id: strop_core::id::DocumentId) -> &Document {
        self.docs.get(id).expect("stale document id")
    }

    /// Readonly document lookup (0056 AR02): None for a stale id —
    /// the frontend's tolerated form of a closed document.
    pub fn document(&self, id: strop_core::id::DocumentId) -> Option<&Document> {
        self.docs.get(id)
    }

    /// Any live documents at all (quit-loop condition).
    pub fn has_documents(&self) -> bool {
        !self.docs.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    /// Admit an already-constructed document (0056 AR02/AR13): checked
    /// identity allocation is the whole operation — failure changes
    /// nothing, so the caller decides how to surface it.
    pub fn admit_document(
        &mut self,
        document: Document,
    ) -> Result<strop_core::id::DocumentId, strop_core::id::ArenaExhausted> {
        self.docs.try_insert(document)
    }

    #[cfg(test)]
    pub(crate) fn doc_mut(
        &mut self,
        id: strop_core::id::DocumentId,
    ) -> super::transact::DocumentEdit<'_> {
        super::transact::DocumentEdit::new(self, id)
    }

    /// Tests: the first live document's id (the "buffers[0]" of the
    /// index era).
    #[cfg(any(test, feature = "test-support"))]
    pub fn first_doc(&self) -> strop_core::id::DocumentId {
        self.docs
            .iter()
            .next()
            .map(|(id, _)| id)
            .expect("test document")
    }

    /// The active document (derived: the active view's document).
    #[inline]
    pub fn current(&self) -> strop_core::id::DocumentId {
        self.view().doc
    }

    /// Switch the active view to a document.
    pub fn switch_to(&mut self, id: strop_core::id::DocumentId) {
        self.switch_document(id, true);
    }

    /// Line, search, jump and LSP landings supply their own position.
    pub(crate) fn switch_to_target(&mut self, id: strop_core::id::DocumentId) {
        self.switch_document(id, false);
    }

    fn switch_document(&mut self, id: strop_core::id::DocumentId, restore: bool) {
        let switching = self.current() != id;
        if switching {
            self.close_hunk_card();
            self.remember_directory_view();
            self.remember_terminal_view();
        }
        self.cancel_cmdline();
        self.cancel_open(strop_core::worker::CancelReason::Superseded);
        self.focus_epoch += 1;
        if switching {
            self.remember_place(true);
            let doc = self.docs.get(id).filter(|_| restore);
            // current() above requires a live active pane; cancellation cannot remove it.
            debug_assert!(self.active_pane < self.panes.len());
            if let Some(pane) = self.panes.get_mut(self.active_pane) {
                pane.bind(id, doc);
            }
            self.clamp_cursor();
            self.restore_terminal_view(id);
            self.note_file_visit(id);
        }
        self.touch_mru(id);
    }

    /// Count a visit toward this project's frecent files (0093 §3.4): a
    /// local file under the working directory, by its relative path.
    pub(crate) fn note_file_visit(&mut self, id: strop_core::id::DocumentId) {
        let Some(document) = self.docs.get(id) else {
            return;
        };
        if document.remote_metadata().is_some() {
            return;
        }
        let Some(relative) = document
            .buf
            .path
            .as_ref()
            .and_then(|path| path.strip_prefix(&self.cwd).ok())
        else {
            return;
        };
        let relative = strop_picker::display_path(relative).into_owned();
        self.picker_ranking.recent.visit(&relative);
    }

    /// Open a temporary readonly output surface — help, explain, the
    /// undo browser, a review or save report (0051 §7 R07): the jump is
    /// recorded AND the new document carries the exact origin view as
    /// its navigation record, so ctrl-o AND `:q` hand back the caret,
    /// viewport and horizontal origin the user came from. A stale
    /// scratch origin dies with its buffer; close_buffer skips dead
    /// return points on its own. None on identity exhaustion (0056
    /// AR13): no jump recorded, no view switched, message set.
    pub(crate) fn open_temporary_output(
        &mut self,
        buf: strop_core::Buffer,
    ) -> Option<strop_core::id::DocumentId> {
        self.open_temporary(Document::output(buf))
    }

    /// [`Self::open_temporary_output`] for a document already built
    /// (help carries its page).
    pub(crate) fn open_temporary(
        &mut self,
        mut document: Document,
    ) -> Option<strop_core::id::DocumentId> {
        document.set_return_point(self.jump_record());
        let Ok(id) = self.docs.try_insert(document) else {
            self.message = "document identity space exhausted".into();
            return None;
        };
        self.push_jump();
        // A temporary surface returns to where it came from: the pristine
        // scratch stays, or closing help on a fresh launch quits.
        self.switch_to(id);
        self.set_head(0);
        Some(id)
    }

    /// The active view's selections.
    #[inline]
    pub fn sels(&self) -> &strop_core::selection::SelectionSet {
        &self.view().sels
    }

    /// Selection mutation is grammar-owned (0056 AR02): multicursor
    /// commands go through the engine, never a frontend write.
    #[inline]
    pub(crate) fn sels_mut(&mut self) -> &mut strop_core::selection::SelectionSet {
        &mut self.view_mut().sels
    }

    /// Fixture hook (tests only): plant extra carets without driving
    /// the multicursor grammar.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_sels_mut(&mut self) -> &mut strop_core::selection::SelectionSet {
        self.sels_mut()
    }

    /// The active pane's text-area height in rows (render-loop fed).
    pub(crate) fn view_rows(&self) -> usize {
        self.view_rows
    }

    pub fn view_top(&self) -> usize {
        self.view().view_top
    }

    /// `:bd` / `:bd!`: delete the document, not just a pane. A running
    /// terminal refuses without `!`; with it the child is stopped and the
    /// buffer goes (Neovim's E89 and `:bd!`, 0090 §4).
    pub(crate) fn delete_buffer(&mut self, force: bool) {
        let document = self.current();
        if self
            .terminal_phase(document)
            .is_some_and(strop_terminal::model::Phase::live)
        {
            if !force {
                self.message = "terminal is running — :bd! stops it".into();
                return;
            }
            self.kill_terminal_document(document);
        }
        self.close_buffer(force);
    }

    #[cfg(test)]
    /// Any path-backed or scratch document holding unsaved content.
    pub(crate) fn any_dirty(&self) -> bool {
        self.docs.iter().any(|(_, d)| d.buf.is_dirty())
    }

    /// Fixture convenience exercises the production request and completion path.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_fixture(
        &mut self,
        path: &std::path::Path,
    ) -> Result<strop_core::id::DocumentId, String> {
        self.request_open(
            path.to_owned(),
            super::io::OpenIntent::Switch { readonly: false },
        );
        self.wait_io()?;
        Ok(self.current())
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

#[cfg(test)]
mod pathbuf_tests {
    //! 0026: non-UTF-8 filenames (linux names are bytes) work end to end.
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn non_utf8_filename_opens_highlights_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(std::ffi::OsStr::from_bytes(b"\xff\xfe.rs"));
        std::fs::write(&path, "fn main() {}\n").unwrap();
        let mut e = Editor::new(Buffer::from_text("x\n"));
        let id = e.open_fixture(&path).expect("opens by bytes");
        e.switch_to(id);
        // extension detection works through the OsStr, not a lossy str
        assert!(e
            .analysis_fixture()
            .unwrap()
            .spans
            .iter()
            .any(|span| span.start == 0
                && span.end == 2
                && span.class == strop_syntax::Class::Keyword));
        e.feed_text("dd"); // delete the line
        e.feed_text(":w\r");
        e.wait_io().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }
}
