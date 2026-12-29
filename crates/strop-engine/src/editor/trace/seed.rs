//! The forensic startup seed (R11): a pure, serializable image of the
//! editor captured AFTER authorized live startup (file open, config load,
//! session restore) and BEFORE any service start. Replay reconstructs
//! documents with identical arena identities, buffer revisions, undo
//! history and disk baselines — no Client, process, filesystem or network.
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use strop_core::id::{Arena, ArenaSeed, DocumentId};
use strop_core::worker::{Load, WorkerId, WorkerIds};
use strop_core::{Buffer, BufferSeed};

use crate::editor::document::DocumentSource;
use crate::editor::{Document, Editor};
use crate::world::panes::Pane;
use crate::world::tabs::Tabs;

// Version 5 adds source-owned completion/control-key semantics. Older input
// must never execute under a different command or acceptance contract.
// Version 6 adds indexed per-pane jump histories.
// Version 7: the window tree; panes are in layout order (plans/0104).
// Version 8: tab pages (plans/0113).
// Version 9: quit retires the view before queued input and watcher wakes.
// Version 10: counted replace, buffer picker jumps and disk blame on unsaved text.
// Version 11: counted Visual shifts, collection positions and uncommitted blame.
// Version 12: symbol jumps use the producing server's negotiated encoding.
// Version 13: Git hunk signs and hunk jumps stay on reachable rows (#240);
// `.` after a Visual verb repeats it over the same extent; after a put, with
// its register and count.
// Version 16: `m` is the match prefix and marks are set with `gm`; edits,
// Visual and undo act at every cursor; the mouse; detected indentation.
// Version 18: the tape's event is `Event`, a `Request` or a `Completion`;
// a paste is only `Input::Paste` and a frontend notice is a closed `Notice`.
// Version 19: the configuration in the seed has six keys, not twelve (#467); found by the
// golden tapes (#518), since the change came without a raise.
// Version 20: the workspace manifest and its `workspace.declarations` request are gone, and the
// frame step is the server's (#480); found by the golden tapes, which no longer replayed.
// Version 21: the revision shape changed (#686).
// Version 22: a picker preview read is a scheduler job; its outcome is `Completion::Ended`
// where it was `Completion::Preview`, and the request is `fs.preview` (#499).
// Version 23: a search source's stream is `Completion::Stream`, and its ticket ends on `Finished` (#499).
// Version 24: analysis asks for the window the view moved to once a pending result lands, and the
// active search is part of the view stamp (#672), so the requests a tape records differ.
// Version 25: `symbols.prepare_server` is a scheduler ticket and takes an id (#808), so every id a
// tape records after one shifts by one.
// Version 26: `filesystem.apply` is a job of its own with a fresh ticket id, where it reused the
// prepare ticket's, so every id a tape records after an apply shifts by one (#499).
// Version 27: each language-server request (`lsp.launch`, `lsp.close`, `lsp.wsymbols`) is a
// scheduler ticket with an id of its own, so every id a tape records after one shifts (#499).
// Version 28: `terminal.start` and `terminal.stop` are scheduler tickets, not calls: a tape records
// their requests and a `Completion::Terminal` outcome, and a session has its handle when its start
// ticket ends (#532, #499).
// Version 29: closing a picker whose ranking actor is alive retires its model under a scheduler
// ticket of its own, so every id a tape records after a close shifts (#499).
// Version 30: retiring a language-server client (a failed or superseded server) is a scheduler
// ticket (`lsp.retire`) with an id of its own, so every id a tape records after one shifts (#499).
// Version 31: the resolution actor starts under a `grammar.start` ticket (it was a recorded
// call) and its stop is a `grammar.stop` ticket, so every id a tape records after either shifts
// (#499).
// Version 32: the outline thread starts under a `symbols.start` ticket on first use, so every id
// a tape records after the first outline shifts by one (#499).
// Version 33: the analysis actor starts under an `analysis.start` ticket (it was a recorded call)
// and its stop is an `analysis.stop` ticket, so every id a tape records after either shifts (#499).
// Version 34: the completion worker starts under a `completion.start` ticket (it was a recorded
// call) and its retirement is a `completion.stop` ticket, so every id a tape records after either
// shifts (#499).
// Version 35: the git gutter worker starts under a `git.gutter.start` ticket on the first hunk
// refresh, so every id a tape records after it shifts (#499).
// Version 36: a spawned language server holds an `lsp.initialize` ticket until it is ready, fails or
// is retired, so every id a tape records after the first server attach shifts (#499).
// Version 37: a guarded notify reload is a `notify.reload` table ticket (its id came from the id
// allocator beside the table), so every id a tape records after a reload shifts (#499).
// Version 38: a completion words query, a documentation preparation and an acceptance preparation
// are `completion.words` / `completion.documentation` / `completion.prepare` table tickets (their
// ids came from the id allocator), so every id a tape records after one shifts (#499).
// Version 39: a terminal session holds a `terminal.session` ticket from the start that attached it
// to the update that retired it, so every id a tape records after a terminal start shifts (#499).
// Version 40: a repeated Visual verb leaves a caret, changing the primary anchor
// in the recorded pane witness when the replay covered multiple positions (#941).
// Version 41: Copper and Copper Light change the theme picker rows and
// the frame checks of recordings that open it (#945).
// Version 42: the current block and position, Git hunk gutter and paired
// replacement previews change recorded frame cells (#958).
// Version 43: a recorded letter key with Caps Lock on types its other case (#433).
// Version 44: implicit buffer switches restore each pane's remembered place (#1052).
// Version 45: four palettes and contrast on the painted background (#1035).
// Version 46: Super, Hyper and Meta no longer fire the bare editor key (#1030).
// Version 47: non-editing commands run from read-only buffers (#1059).
// Version 48: query precedence and bold function and type definitions (#1037).
// Version 49: Git status records conflict markers and guards staging (#1053).
// Version 50: a watcher read that beats the save receipt is repeated after it (#1085).
// Version 51: accent roles, search fills and borderless cards change painted cells (#1036).
// Version 52: hunk commands wait for the current diff instead of reporting a miss (#1058).
// Version 53: file-first modeline and input-owner key rows change painted cells (#1038).
// Version 54: Git marks share a cell with the continuous viewport thumb (#1117).
// Version 55: list layout, file ranking and split-open targets (#1039).
// Version 56: a runnable deferred input launches a `grammar.resume` ticket (#499).
// Version 57: Start records whether to launch the `notify.start` ticket (#499).
// Version 58: message rows clear inherited styles and fit whole action hints (#501).
// Version 59: project-search landings arm n and the hit walk (#1040).
// Version 60: inline With, hunk review and a retained replacement result (#1041).
// Version 79: drop embedded terminal / Mode::Terminal / Opaque nodes (#1172).
// Version 80: decouple replay tapes from painted cell grids; Action::Viewport + semantic checks only (#1173).
// Version 81: V2-02 picker single-Esc close, Alt-N field normal mode, and Tab Files/Buffers scope toggle (#1190).
// Version 82: soft line-wrap (`Config.{wrap,linebreak,breakindent,textwidth}`) and `Pane::view_top_subrow` (#1183, #1184).
// Version 83: external formatter completion event `Completion::Format` (#1106).
// Version 84: declarative `[keys.{normal,visual,insert}]` config table (#80).
// Version 85: unified `ExcerptSet` buffer + persisted `LspEvent::ServerApplyEdit` (#1180, #74).
const SEMANTIC_VERSION: u32 = 85;

/// One seeded document: its buffer plus whether it came from a file.
/// Surfaces (diff/log/output) are job-owned content, never startup state.
#[tauten::persisted]
#[derive(Serialize, Deserialize)]
struct DocSeed {
    buffer: BufferSeed,
    file: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_view: Option<crate::editor::JumpRecord>,
}

#[tauten::persisted]
#[derive(Serialize, Deserialize)]
pub struct Seed {
    semantic_version: u32,
    documents: ArenaSeed<DocSeed>,
    panes: Vec<Pane>,
    mru: Vec<DocumentId>,
    active: usize,
    tabs: Tabs,
    #[serde(with = "strop_core::path_serde")]
    cwd: PathBuf,
    #[serde(with = "strop_core::path_serde::option")]
    state_dir: Option<PathBuf>,
    session_policy: crate::session::SessionPolicy,
    config: crate::config::Config,
    /// Effective session choice, including the CLI override. Older
    /// captures fall back to their recorded configuration.
    #[serde(default)]
    theme: Option<strop_core::theme::ThemeId>,
    git: Option<strop_git::GitContext>,
    git_view: WorkerId,
    git_discovery: Load<crate::editor::git_memory::ContextKey>,
    worker_ids: WorkerIds,
    focus_epoch: u64,
    #[serde(default)]
    completion_settings_generation: u64,
    generation: u64,
    message: String,
    /// The finder's memory orders its rows, so replay starts from it.
    #[serde(default)]
    recent: crate::editor::RecentFiles,
}

impl Seed {
    fn validate_semantics(&self) -> io::Result<()> {
        if self.semantic_version != SEMANTIC_VERSION {
            return Err(io::Error::other(format!(
                "unsupported editor semantics version {}; expected {SEMANTIC_VERSION}; re-record with this version",
                self.semantic_version)));
        }
        Ok(())
    }

    /// Capture the startup state. This is only legal at the seed boundary:
    /// a watch, pickers, LSP servers, git surfaces and in-flight discovery mean
    /// services already started and the recording is not a full replay.
    pub fn capture(editor: &Editor) -> io::Result<Self> {
        let completion_settings_generation = editor
            .completion
            .seed_generation()
            .ok_or_else(|| io::Error::other("seed must precede completion service startup"))?;
        if editor.files.notify.subscribing()
            || editor.files.notify.push_coverage()
            || editor.picker.active.is_some()
            || !editor.lsp_state.servers.is_empty()
            || matches!(editor.git.discovery, Load::Running(_))
            || editor.world.docs.iter().any(|(_, document)| {
                !matches!(
                    document.source,
                    DocumentSource::File | DocumentSource::Scratch
                )
            })
        {
            return Err(io::Error::other("seed must precede service startup"));
        }
        Ok(Self {
            semantic_version: SEMANTIC_VERSION,
            documents: editor.world.docs.seed_with(|document| DocSeed {
                buffer: document.buf().seed(),
                file: matches!(document.source, DocumentSource::File),
                last_view: document.last_view.clone(),
            }),
            panes: editor.world.panes.clone(),
            mru: editor.world.mru.clone(),
            active: editor.world.active_pane,
            tabs: editor.world.tabs.clone(),
            cwd: editor.world.cwd.clone(),
            state_dir: editor.world.state_dir.clone(),
            session_policy: editor.world.session_policy,
            config: editor.world.config.clone(),
            theme: Some(editor.view.presentation.theme),
            git: editor.git.context.clone(),
            git_view: editor.git.view,
            git_discovery: editor.git.discovery.clone(),
            worker_ids: editor.scheduler.ids.clone(),
            focus_epoch: editor.world.focus_epoch,
            completion_settings_generation,
            generation: editor.world.generation,
            message: editor.world.message.clone(),
            recent: editor.recent_files().clone(),
        })
    }

    /// Input-only extraction begins with the active startup document, not
    /// a lazily emitted diagnostic snapshot after the first key.
    pub fn input_text(&self) -> io::Result<&str> {
        self.validate_semantics()?;
        let pane = self
            .panes
            .get(self.active)
            .ok_or_else(|| io::Error::other("seed has no active pane"))?;
        let document = self
            .documents
            .slots
            .get(pane.doc.index())
            .filter(|(generation, _)| *generation == pane.doc.generation())
            .and_then(|(_, document)| document.as_ref())
            .ok_or_else(|| io::Error::other("seed has no active document"))?;
        Ok(&document.buffer.text)
    }

    /// Rebuild the editor: same identities, same revisions, same history,
    /// pure `new_in` construction, the given tape installed.
    pub(crate) fn into_editor(
        self,
        tape: std::rc::Rc<strop_core::trace::replay::Tape>,
    ) -> io::Result<Editor> {
        self.validate_semantics()?;
        let mut slots = Vec::with_capacity(self.documents.slots.len());
        for (generation, value) in self.documents.slots {
            let document = value
                .map(|seed| {
                    let buffer = seed.buffer.into_buffer().map_err(io::Error::other)?;
                    let mut doc = if seed.file {
                        Document::new(buffer)
                    } else {
                        Document::scratch(buffer)
                    };
                    doc.last_view = seed.last_view;
                    Ok::<_, io::Error>(doc)
                })
                .transpose()?;
            slots.push((generation, document));
        }
        let docs = Arena::from_seed(ArenaSeed {
            slots,
            free: self.documents.free,
        })
        .map_err(io::Error::other)?;
        if docs.is_empty()
            || self.active >= self.panes.len()
            || !self.tabs.layout.well_formed()
            || self.tabs.layout.leaves() != self.panes.len()
            || !self.tabs.well_formed()
            || self
                .panes
                .iter()
                .chain(self.tabs.panes())
                .any(|pane| docs.get(pane.doc).is_none())
            || self.mru.iter().any(|id| docs.get(*id).is_none())
        {
            return Err(io::Error::other("invalid initial document references"));
        }
        for (id, doc) in docs.iter() {
            if doc
                .last_view
                .as_ref()
                .is_some_and(|r| r.document != id || !r.valid_for(doc.buf()))
            {
                return Err(io::Error::other("invalid initial document view"));
            }
        }
        for pane in self.panes.iter().chain(self.tabs.panes()) {
            let buffer = &docs
                .get(pane.doc)
                .ok_or_else(|| io::Error::other("invalid initial document reference"))?
                .buf();
            for selection in
                std::iter::once(pane.sels.primary()).chain(pane.sels.extra_heads().iter().copied())
            {
                if selection.anchor > buffer.len_bytes()
                    || selection.head > buffer.len_bytes()
                    || !buffer.is_boundary(selection.anchor)
                    || !buffer.is_boundary(selection.head)
                {
                    return Err(io::Error::other("invalid initial selection"));
                }
            }
            if pane.jumps.entries.len() > super::super::jumps::JUMP_LIST_CAP
                || pane
                    .jumps
                    .position
                    .is_some_and(|position| position >= pane.jumps.entries.len())
            {
                return Err(io::Error::other("invalid initial jump list"));
            }
            if pane.seen.len() > super::super::places::SEEN_CAP
                || pane.seen.iter().enumerate().any(|(i, r)| {
                    docs.get(r.document).is_none_or(|d| !r.valid_for(d.buf()))
                        || pane
                            .seen
                            .iter()
                            .take(i)
                            .any(|other| other.document == r.document)
                })
            {
                return Err(io::Error::other("invalid remembered buffer view"));
            }
            for record in &pane.jumps.entries {
                // Unlike remembered views, a jump may refer to a closed buffer.
                if docs
                    .get(record.document)
                    .is_some_and(|d| !record.valid_for(d.buf()))
                {
                    return Err(io::Error::other("invalid initial jump record"));
                }
            }
        }
        let mut editor = Editor::new_in(Buffer::from_text(""), self.cwd);
        editor.world.docs = docs;
        editor.world.panes = self.panes;
        editor.world.mru = self.mru;
        editor.world.active_pane = self.active;
        editor.world.tabs = self.tabs;
        editor.world.state_dir = self.state_dir;
        editor.world.session_policy = self.session_policy;
        editor.world.config = self.config;
        let _ = crate::editor::user_keys::recompile(&mut editor);
        editor.view.presentation.theme = self.theme.unwrap_or(editor.world.config.theme);
        editor.git.context = self.git;
        editor.git.view = self.git_view;
        editor.git.discovery = self.git_discovery;
        editor.scheduler.ids = self.worker_ids;
        editor.world.focus_epoch = self.focus_epoch;
        editor.completion = crate::editor::completion::CompletionState::from_seed(
            self.completion_settings_generation,
        );
        editor.world.generation = self.generation;
        editor.world.message = self.message;
        editor.picker.ranking.recent = self.recent;
        editor.world.tape = tape;
        Ok(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_jump_history_survives_seed_roundtrip() {
        let mut editor = Editor::new_in(
            Buffer::from_text("one\ntwo\nthree\n"),
            PathBuf::from("/virtual"),
        );
        editor.feed_text("G");
        editor.jump_back();
        let expected = editor.view().jumps.clone();
        let seed = Seed::capture(&editor).unwrap();
        let tape = std::rc::Rc::new(strop_core::trace::replay::Tape::replay(Vec::new()));
        let replayed = seed.into_editor(tape).unwrap();
        assert_eq!(replayed.view().jumps, expected);
    }

    #[test]
    fn first_switch_after_replay_restores_a_hidden_document() {
        let mut editor = Editor::new_in(
            Buffer::from_text("one\ntwo\nthree\n"),
            PathBuf::from("/virtual"),
        );
        let first = editor.current();
        let other = editor
            .world
            .docs
            .try_insert(Document::new(Buffer::from_text("other")))
            .unwrap();
        editor.feed_text("G");
        let expected = editor.jump_record();
        editor.switch_to(other);
        let seed = Seed::capture(&editor).unwrap();
        let tape = std::rc::Rc::new(strop_core::trace::replay::Tape::replay(Vec::new()));
        let mut replayed = seed.into_editor(tape).unwrap();
        assert_eq!(replayed.doc(first).last_view.as_ref(), Some(&expected));
        replayed.switch_to(first);
        assert_eq!(replayed.jump_record(), expected);
    }

    #[test]
    fn a_seed_without_a_semantics_version_is_refused() {
        let editor = Editor::new_in(Buffer::from_text("seed\n"), PathBuf::from("/virtual"));
        let mut serialized = serde_json::to_value(Seed::capture(&editor).unwrap()).unwrap();
        serialized
            .as_object_mut()
            .unwrap()
            .remove("semantic_version");
        assert!(serde_json::from_value::<Seed>(serialized).is_err());
    }
}
