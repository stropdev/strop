//! Core `World` invariants and shared document/pane/selection helpers (`#501`, RFC D3).

use std::sync::Arc;

use strop_core::id::{ArenaExhausted, DocumentId};
use strop_core::selection::SelectionSet;
use strop_core::trace::{ContentPolicy, EventSink};
use strop_core::workspace::{RemoteEndpoint, RemoteFile};
use strop_core::Buffer;

use super::document::{Document, DocumentSource};
use super::panes::Pane;
use super::privacy::EffectPolicy;
use super::{Mode, World};

impl World {
    pub(crate) fn new(
        buf: Buffer,
        cwd: std::path::PathBuf,
        trace_sink: Arc<dyn EventSink>,
        tape: std::rc::Rc<strop_core::trace::replay::Tape>,
    ) -> Self {
        let mut docs = strop_core::id::Arena::default();
        let mut doc = if buf.path.is_some() {
            Document::new(buf)
        } else {
            Document::scratch(buf)
        };
        doc.meta().set_trace_sink(trace_sink);
        let Ok(current) = docs.try_insert(doc) else {
            unreachable!("a fresh arena cannot exhaust its identity space")
        };
        // Vim starts every window with its first position in the jumplist,
        // whether or not the buffer has a path (#897).
        let jumps = super::jumps::JumpList {
            entries: vec![super::jumps::JumpRecord {
                document: current,
                offset: 0,
                view_top: 0,
                hscroll: strop_core::id::DisplayColumn::new(0),
                anchor: 0,
                extras: Vec::new(),
            }],
            ..Default::default()
        };
        let mut workspaces = super::workspaces::WorkspaceRegistry::default();
        let Ok(_) =
            workspaces.select_root(strop_core::workspace::ResourceLocation::local(cwd.clone()))
        else {
            unreachable!("a fresh workspace registry cannot exhaust its identity space")
        };
        Self {
            docs,
            panes: vec![Pane::fresh(current, jumps)],
            active_pane: 0,
            tabs: super::tabs::Tabs::default(),
            mru: vec![current],
            workspaces,
            cwd,
            mode: Mode::Normal,
            config: crate::config::Config::default(),
            state_dir: None,
            session_policy: super::SessionPolicy::Automatic,
            view_rows: 24,
            message: String::new(),
            diagnostics: super::DiagnosticsState::default(),
            tape,
            focus_epoch: 0,
            finishing: false,
            generation: 0,
            should_quit: false,
            needs_repaint: false,
            in_session: false,
            ctl_socket: None,
        }
    }

    pub(crate) fn current(&self) -> DocumentId {
        self.panes[self.active_pane].doc
    }

    pub(crate) fn doc(&self, id: DocumentId) -> &Document {
        self.docs.get(id).expect("stale document id")
    }

    pub(crate) fn cur(&self) -> &Document {
        self.doc(self.current())
    }

    pub(crate) fn buf(&self) -> &Buffer {
        self.cur().buf()
    }

    pub(crate) fn pane(&self) -> &Pane {
        &self.panes[self.active_pane]
    }

    pub(crate) fn pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.active_pane]
    }

    pub(crate) fn sels(&self) -> &SelectionSet {
        &self.pane().sels
    }

    pub(crate) fn sels_mut(&mut self) -> &mut SelectionSet {
        &mut self.pane_mut().sels
    }

    pub(crate) fn head(&self) -> usize {
        self.sels().primary().head
    }

    pub(crate) fn set_head(&mut self, pos: usize) {
        self.pane_mut().desired_column = None;
        let primary = self.sels().primary();
        let visual = matches!(
            self.mode,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock
        );
        if !visual && primary.anchor == primary.head {
            self.sels_mut().collapse_primary(pos);
        } else {
            self.sels_mut().set_head(pos);
        }
    }

    /// Atomic `set_head` + `set_extras` for multi-cursor cascades: clears
    /// `desired_column`, preserves the primary anchor in Visual mode, and
    /// replaces primary and extras together so `POS-10` never merges against
    /// stale extras.
    pub(crate) fn set_cursors(&mut self, pos: usize, extras: impl IntoIterator<Item = usize>) {
        self.pane_mut().desired_column = None;
        let primary = self.sels().primary();
        let visual = matches!(
            self.mode,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock
        );
        let next_primary = if !visual && primary.anchor == primary.head {
            strop_core::selection::Selection::cursor(pos)
        } else {
            strop_core::selection::Selection {
                anchor: primary.anchor,
                head: pos,
            }
        };
        self.sels_mut().replace(
            next_primary,
            extras
                .into_iter()
                .map(strop_core::selection::Selection::cursor),
        );
    }

    pub(crate) fn clamp_pos(&self, pos: usize) -> usize {
        let line = self.buf().line_of(pos);
        let start = self.buf().line_start(line);
        let end = self.buf().line_end(line);
        // Insert types there; charwise Visual selects the line break there
        let max = if matches!(self.mode, Mode::Insert | Mode::Visual) {
            end
        } else {
            end.max(start + 1) - 1
        };
        let pos = self.buf().clamp_boundary(pos.clamp(start, max.max(start)));
        if self.mode == Mode::Insert {
            pos
        } else {
            self.buf().cluster_start(pos)
        }
    }

    pub(crate) fn clamp_cursor(&mut self) {
        let clamped = self.clamp_pos(self.head());
        self.set_head(clamped);
    }

    pub(crate) fn remote_file(&self) -> Option<&RemoteFile> {
        match &self.cur().source {
            DocumentSource::Remote(source) => Some(&source.file),
            _ => None,
        }
    }

    pub(crate) fn remote_endpoint(&self) -> Option<&RemoteEndpoint> {
        self.remote_file()
            .map(RemoteFile::endpoint)
            .or_else(|| match &self.cur().source {
                DocumentSource::Directory(source) => source.location.filesystem.endpoint(),
                _ => None,
            })
            .or_else(|| {
                self.cur()
                    .git_context()
                    .and_then(strop_git::GitContext::endpoint)
            })
    }

    pub(crate) fn insert_document(
        &mut self,
        mut doc: Document,
        trace_sink: Arc<dyn EventSink>,
    ) -> Result<DocumentId, ArenaExhausted> {
        doc.meta().set_trace_sink(trace_sink);
        self.docs.try_insert(doc)
    }

    pub(crate) fn effect_policy(
        &self,
        trace_sink: &dyn EventSink,
        remote_consent: bool,
    ) -> EffectPolicy {
        EffectPolicy {
            content: if trace_sink.capture_content() {
                ContentPolicy::Full
            } else {
                ContentPolicy::Metadata
            },
            remote_consent,
        }
    }

    pub(crate) fn workspace_root_for(
        &self,
        resource: &strop_core::workspace::ResourceLocation,
    ) -> Option<strop_core::workspace::ResourceLocation> {
        self.workspaces
            .resolve(resource)
            .map(|(_, context)| context.location())
    }

    pub(crate) fn workspace_root_path(
        &self,
        filesystem: &strop_core::workspace::Filesystem,
        path: &std::path::Path,
    ) -> Option<&std::path::Path> {
        self.workspaces
            .resolve_path(filesystem, path)
            .map(|(_, context)| context.root.as_path())
    }
}
