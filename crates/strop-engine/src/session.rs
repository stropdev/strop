//! Owned per-project snapshots and transactional restoration.
//! Scratch and readonly documents never persist. Trust storage is independent.

use crate::editor::{Document, Editor, JumpList, JumpRecord};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use strop_core::history::History;

mod trust;
pub use trust::{is_trusted, trust};
pub(crate) mod persistence;
pub mod recent;
pub(crate) mod remotes;
#[cfg(test)]
mod tests;

const UNDO_CAP: usize = 200;
const UNDO_BYTES: usize = 1024 * 1024;

pub use crate::world::SessionPolicy;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("session I/O at {path:?}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// A buffer's file was refused by the guarded read `:e` uses.
    #[error("{0}")]
    Open(String),
    #[error("session JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid session: {0}")]
    Invalid(String),
    /// A file a newer strop wrote: read nothing from it and change nothing in it.
    #[error(
        "{path:?} was written by a newer strop (format {found}; this one reads up to {supported}); it was left untouched"
    )]
    Newer {
        path: PathBuf,
        found: u32,
        supported: u32,
    },
    #[error(transparent)]
    History(#[from] strop_core::history::HistoryError),
    #[error(transparent)]
    Path(#[from] strop_core::path_serde::PathError),
    #[error("{original}; temporary cleanup also failed: {cleanup}")]
    Cleanup {
        original: Box<SessionError>,
        cleanup: Box<SessionError>,
    },
}

fn io(path: &Path, source: std::io::Error) -> SessionError {
    SessionError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The version of the session file, written first in it. Version 1 is the
/// first that carries one; a file without it is version 0, the same shape.
pub(crate) const FORMAT: u32 = 1;

#[tauten::persisted]
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    version: u32,
    buffers: Vec<BufferState>,
    current: usize,
    jumps: JumpListState,
    /// The command-line history (plan 0110): `:` and `/ ?` lines, newest
    /// last.
    history: HistoryState,
    #[serde(skip)]
    captured: Vec<ropey::Rope>,
}

#[tauten::persisted]
#[derive(Debug, Default, Serialize, Deserialize)]
struct HistoryState {
    ex: Vec<String>,
    search: Vec<String>,
}

#[tauten::persisted]
#[derive(Debug, Default, Serialize, Deserialize)]
struct JumpListState {
    entries: Vec<JumpState>,
    position: Option<usize>,
}

#[tauten::persisted]
#[derive(Debug, Serialize, Deserialize)]
struct JumpState {
    #[serde(with = "strop_core::path_serde")]
    path: PathBuf,
    offset: usize,
    view_top: usize,
    hscroll: strop_core::id::DisplayColumn,
    anchor: usize,
    extras: Vec<strop_core::selection::Selection>,
}

#[tauten::persisted]
#[derive(Debug, Serialize, Deserialize)]
struct BufferState {
    #[serde(with = "strop_core::path_serde")]
    path: PathBuf,
    line: usize,
    col: usize,
    view_top: usize,
    undo: Option<History>,
    undo_hash: u64,
}

impl BufferState {
    fn place(&self, document: strop_core::id::DocumentId, buf: &strop_core::Buffer) -> JumpRecord {
        let last = buf.last_content_line();
        let line = self.line.min(last);
        let offset = buf.clamp_boundary(
            buf.line_start(line)
                .saturating_add(self.col)
                .min(buf.line_end(line)),
        );
        JumpRecord {
            document,
            offset,
            anchor: offset,
            view_top: buf.line_start(self.view_top.min(last)),
            hscroll: strop_core::id::DisplayColumn::new(0),
            extras: Vec::new(),
        }
    }
}

/// Fully owned work item: move this to a blocking persistence worker.
#[derive(Debug)]
pub(crate) struct SaveRequest {
    path: PathBuf,
    /// No restorable documents remain: remove the previous capture.
    session: Option<Session>,
    /// The project's frecent files travel with every capture (0093 §3.4).
    recent: Option<(PathBuf, crate::editor::RecentFiles)>,
}

/// One project's name in the state directory: every per-project record
/// is filed under it.
fn project_key(cwd: &Path) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(cwd, &mut hasher);
    format!("{:016x}", std::hash::Hasher::finish(&hasher))
}

fn session_path(base_dir: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
    Some(
        base_dir?
            .join("strop")
            .join("sessions")
            .join(format!("{}.json", project_key(cwd))),
    )
}

/// Capture owns all paths and history; it never borrows the editor afterward.
pub(crate) fn capture(editor: &Editor) -> Option<Session> {
    let mut buffers = Vec::new();
    let mut current = 0;
    let mut captured = Vec::new();
    for (id, doc) in editor.world.docs.iter() {
        let buf = &doc.buf();
        if buf.readonly {
            continue;
        }
        let Some(path) = &buf.path else {
            continue;
        };
        let active = id == editor.current();
        if active {
            current = buffers.len();
        }
        let (undo, undo_hash) = if buf.history().depth() > 0 {
            let h = buf.history().snapshot(UNDO_CAP, UNDO_BYTES);
            (Some(h), 0)
        } else {
            (None, 0)
        };
        captured.push(buf.snapshot());
        let (head, view_top) = if active {
            (editor.head(), editor.view_top())
        } else if let Some(record) = &doc.last_view {
            (record.offset, buf.line_of(record.view_top))
        } else {
            (0, 0)
        };
        buffers.push(BufferState {
            path: path.clone(),
            line: buf.line_of(head),
            col: buf.col_of(head),
            view_top,
            undo,
            undo_hash,
        });
    }
    if buffers.is_empty() {
        None
    } else {
        let jumps = capture_jumps(editor, &buffers);
        let history = &editor.cmdline.history;
        Some(Session {
            version: FORMAT,
            buffers,
            current,
            jumps,
            history: HistoryState {
                ex: history.ex.iter().map(str::to_owned).collect(),
                search: history.search.iter().map(str::to_owned).collect(),
            },
            captured,
        })
    }
}

fn capture_jumps(editor: &Editor, buffers: &[BufferState]) -> JumpListState {
    let source = &editor.view().jumps;
    let mut entries = Vec::new();
    let mut position = None;
    for (index, record) in source.entries.iter().enumerate() {
        if source.position == Some(index) {
            position = Some(entries.len());
        }
        let Some(document) = editor.world.docs.get(record.document) else {
            continue;
        };
        if document.buf().readonly {
            continue;
        }
        let Some(path) = document.buf().path.as_ref() else {
            continue;
        };
        if !buffers.iter().any(|buffer| &buffer.path == path) {
            continue;
        }
        entries.push(JumpState {
            path: path.clone(),
            offset: record.offset,
            view_top: record.view_top,
            hscroll: record.hscroll,
            anchor: record.anchor,
            extras: record.extras.clone(),
        });
    }
    if source.position == Some(source.entries.len()) {
        position = Some(entries.len());
    }
    JumpListState {
        position: position
            .filter(|_| !entries.is_empty())
            .map(|p| p.min(entries.len() - 1)),
        entries,
    }
}

pub(crate) fn capture_save(editor: &Editor) -> Option<SaveRequest> {
    // Closing the last document captures before teardown. Finish must not
    // replace that capture with the now-dismantled editor.
    if editor.world.session_policy == SessionPolicy::Disabled || editor.world.docs.is_empty() {
        return None;
    }
    let path = session_path(editor.world.state_dir.as_deref(), &editor.world.cwd)?;
    let recent = editor.recent_files();
    Some(SaveRequest {
        path,
        session: capture(editor),
        recent: recent::path(editor.world.state_dir.as_deref(), &editor.world.cwd)
            .filter(|_| !recent.is_empty())
            .map(|path| (path, recent.clone())),
    })
}

impl SaveRequest {
    /// Blocking I/O; schedule on a worker, not the async executor thread.
    pub(crate) fn persist(self, fs: &dyn strop_core::fs::LocalFsPort) -> Result<(), SessionError> {
        if let Some(mut session) = self.session {
            session.finish_capture();
            session.validate()?;
            persistence::write(fs, &self.path, &session, FORMAT)?;
        } else {
            persistence::remove(fs, &self.path)?;
        }
        match &self.recent {
            Some((path, recent)) => recent::store(fs, path, recent),
            None => Ok(()),
        }
    }
}

fn content_hash(text: &ropey::Rope) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in text.chunks().flat_map(str::bytes) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Session {
    fn finish_capture(&mut self) {
        for (buffer, text) in self.buffers.iter_mut().zip(self.captured.drain(..)) {
            buffer.undo_hash = content_hash(&text);
        }
    }
}

/// Read/decode without an editor, suitable for a blocking worker.
/// Missing state and disabled persistence are ordinary absence, not errors.
pub fn load(
    fs: &dyn strop_core::fs::LocalFsPort,
    base_dir: Option<&Path>,
    cwd: &Path,
) -> Result<Option<Session>, SessionError> {
    let Some(path) = session_path(base_dir, cwd) else {
        return Ok(None);
    };
    let bytes = match persistence::read(fs, &path) {
        Ok(bytes) => bytes,
        Err(SessionError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(None)
        }
        Err(e) => return Err(e),
    };
    persistence::check_version(&path, &bytes, FORMAT)?;
    let mut session: Session = serde_json::from_slice(&bytes)?;
    session.version = FORMAT;
    session.validate()?;
    Ok(Some(session))
}

impl Session {
    fn validate(&self) -> Result<(), SessionError> {
        if self.buffers.is_empty() || self.current >= self.buffers.len() {
            return Err(SessionError::Invalid(
                "empty buffers or invalid current index".into(),
            ));
        }
        for b in &self.buffers {
            strop_core::path_serde::validate(&b.path)?;
            if let Some(h) = &b.undo {
                h.validate()?;
            }
        }
        for jump in &self.jumps.entries {
            strop_core::path_serde::validate(&jump.path)?;
        }
        Ok(())
    }

    /// Open and validate every buffer before changing any live editor state.
    pub fn restore(mut self, editor: &mut Editor) -> Result<(), SessionError> {
        self.finish_capture();
        self.validate()?;
        let mut documents = Vec::with_capacity(self.buffers.len());
        let mut warning = None;
        for b in &self.buffers {
            let path = if b.path.is_absolute() {
                b.path.clone()
            } else {
                editor.world.cwd.join(&b.path)
            };
            let mut buf = crate::editor::io::open_startup_file(
                editor.files.filesystem.local().port(),
                path.clone(),
            )
            .map_err(SessionError::Open)?;
            if let Some(h) = &b.undo {
                if content_hash(buf.text()) == b.undo_hash {
                    buf.restore_history(h.clone())?;
                } else {
                    warning = Some(format!(
                        "{}: changed since capture — undo history dropped",
                        b.path.display()
                    ));
                }
            }
            documents.push(Document::new(buf));
        }
        // All fallible work is complete. Insert first, then remove old IDs, so
        // arena generations cannot accidentally alias an outstanding old ID.
        // Preflight capacity (0056 AR13): refusal leaves every existing
        // document/edit untouched — no half-published restore.
        if (editor.world.docs.insert_capacity() as usize) < documents.len() {
            return Err(SessionError::Invalid(
                "document identity space exhausted".into(),
            ));
        }
        let old: Vec<_> = editor.world.docs.iter().map(|(id, _)| id).collect();
        for &id in &old {
            editor.lsp_close_document(id);
        }
        let mut ids = Vec::with_capacity(documents.len());
        for (doc, saved) in documents.into_iter().zip(&self.buffers) {
            let Ok(id) = editor.insert_document(doc) else {
                unreachable!("restore preflighted the arena's capacity");
            };
            if let Some(doc) = editor.world.docs.get_mut(id) {
                doc.last_view = Some(saved.place(id, doc.buf()));
            }
            ids.push(id);
        }
        let current = ids[self.current];
        let jumps = restore_jumps(&self.jumps, &self.buffers, &ids, &editor.world.docs);
        for pane in editor
            .world
            .windows
            .panes
            .iter_mut()
            .chain(editor.world.windows.tabs.panes_mut())
        {
            pane.jumps = Default::default();
            pane.seen.clear();
            pane.bind(current, editor.world.docs.get(current));
        }
        editor.view_mut().jumps = jumps;
        let history = std::mem::take(&mut self.history);
        editor.cmdline.history.ex =
            crate::editor::cmdline::history::History::from_lines(history.ex);
        editor.cmdline.history.search =
            crate::editor::cmdline::history::History::from_lines(history.search);
        for id in old {
            editor.world.docs.remove(id);
        }
        editor.world.mru = ids;
        editor.touch_mru(current);
        editor.clamp_cursor();
        editor.world.generation += 1;
        editor.world.focus_epoch += 1;
        if let Some(message) = warning {
            editor.world.message = message;
        }
        Ok(())
    }
}

fn restore_jumps(
    source: &JumpListState,
    buffers: &[BufferState],
    ids: &[strop_core::id::DocumentId],
    documents: &strop_core::id::Arena<strop_core::id::DocumentKind, Document>,
) -> JumpList {
    let mut entries = Vec::new();
    let mut position = None;
    for (index, record) in source.entries.iter().enumerate() {
        if source.position == Some(index) {
            position = Some(entries.len());
        }
        let Some(buffer_index) = buffers.iter().position(|buffer| buffer.path == record.path)
        else {
            continue;
        };
        let Some(id) = ids.get(buffer_index).copied() else {
            continue;
        };
        let Some(document) = documents.get(id) else {
            continue;
        };
        let buf = &document.buf();
        let clamp = |offset: usize| buf.clamp_boundary(offset.min(buf.len_bytes()));
        entries.push(JumpRecord {
            document: id,
            offset: clamp(record.offset),
            view_top: clamp(record.view_top),
            hscroll: record.hscroll,
            anchor: clamp(record.anchor),
            extras: record
                .extras
                .iter()
                .map(|selection| strop_core::selection::Selection {
                    anchor: clamp(selection.anchor),
                    head: clamp(selection.head),
                })
                .collect(),
        });
    }
    if source.position.is_some() && position.is_none() {
        position = Some(entries.len());
    }
    let excess = entries.len().saturating_sub(crate::editor::JUMP_LIST_CAP);
    if excess > 0 {
        entries.drain(..excess);
        position = position.map(|p| p.saturating_sub(excess));
    }
    JumpList {
        position: position
            .filter(|_| !entries.is_empty())
            .map(|p| p.min(entries.len() - 1)),
        entries,
        ..Default::default()
    }
}

pub fn restore(editor: &mut Editor) -> Result<bool, SessionError> {
    let Some(session) = load(
        editor.files.filesystem.local().as_port(),
        editor.world.state_dir.as_deref(),
        &editor.world.cwd,
    )?
    else {
        return Ok(false);
    };
    session.restore(editor)?;
    Ok(true)
}
