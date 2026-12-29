//! Pure register store, register shapes, and clipboard port types (`#501`, RFC D3 `World`).

use std::sync::Arc;
use strop_core::id::DisplayColumn;
use strop_core::worker::{Completion, FailureKind, Outcome};

use crate::world::draft::FileRegister;

/// The document that asked for a clipboard read (R9): the terminal
/// result owns this ticket — a paste lands only in the buffer that
/// requested it, and failures surface instead of collapsing into
/// "empty clipboard".
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClipboardKey {
    pub document: strop_core::id::DocumentId,
}

/// The owned terminal clipboard-read result.
pub type ClipboardResult = Completion<ClipboardKey, String>;

/// Where register text lands — one delivery for every surface, so a
/// stored register and a late clipboard read paste identically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteDestination {
    /// Normal-mode `p`/`P` in the document.
    Put { before: bool, count: usize },
    /// Insert-mode `Ctrl-R {reg}`: literal text at every cursor.
    Insert,
    /// The open `: / ? |` line.
    Prompt,
    /// The open picker's focused field.
    Picker,
}

/// Supplies the `+` and `*` registers. Called on a clipboard worker,
/// never on the input path or during replay.
pub trait ClipboardSource: Send + Sync {
    fn read(&self) -> Outcome<String>;
}

/// The source an editor starts with: no provider installed, so `+` and
/// `*` reads report "unavailable". The binary installs the real one
/// through `Editor::set_clipboard_source`; the engine spawns nothing.
pub(crate) struct UnavailableClipboard;

impl ClipboardSource for UnavailableClipboard {
    fn read(&self) -> Outcome<String> {
        Outcome::failed(FailureKind::Unavailable, "no clipboard provider installed")
    }
}

/// How register text sits in the document when it lands — vim's
/// three register shapes. Blockwise carries the rectangle's cell
/// width, measured with the configured tab size at yank time, so
/// paste replays the same rectangle on any tab/wide-char mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterShape {
    Characterwise,
    Linewise,
    /// Rows joined by `\n` in [`Register::text`]; `width` is the
    /// rectangle's width in display cells.
    Blockwise {
        width: DisplayColumn,
    },
}

/// One register cell: text + shape (vim's unnamed register is `"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub shape: RegisterShape,
    pub file_provenance: Option<Arc<FileRegister>>,
    /// What each of several cursors yanked, in document order
    /// (many-selections RFC §4); empty for a yank from one. `text` is the
    /// pieces joined by newlines.
    pub pieces: Vec<String>,
}

impl Register {
    pub(crate) fn characterwise(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            shape: RegisterShape::Characterwise,
            file_provenance: None,
            pieces: Vec::new(),
        }
    }

    /// Whole lines. The text ends in a line break, as Vim's does: lines
    /// taken through a last line without one gain it here, and a put
    /// below such a line drops it again (`put.rs`).
    pub(crate) fn linewise(text: impl Into<String>) -> Self {
        let mut text = text.into();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        Self {
            text,
            shape: RegisterShape::Linewise,
            file_provenance: None,
            pieces: Vec::new(),
        }
    }

    /// `width` is the rectangle's width in display cells (the same
    /// streamed layout that measured it at yank).
    pub(crate) fn blockwise(text: impl Into<String>, width: DisplayColumn) -> Self {
        Self {
            text: text.into(),
            shape: RegisterShape::Blockwise { width },
            file_provenance: None,
            pieces: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The register as several cursors yanked it: one piece each, in
    /// document order (many-selections RFC §4).
    pub(crate) fn with_pieces(mut self, pieces: Vec<String>) -> Self {
        if pieces.len() > 1 {
            self.pieces = pieces;
        }
        self
    }

    /// `"Ayw`: vim's append. Linewise wins over the other shapes;
    /// charwise onto charwise continues the last line, anything else
    /// starts a new one.
    pub(crate) fn append(&mut self, more: &Register) {
        let linewise =
            self.shape == RegisterShape::Linewise || more.shape == RegisterShape::Linewise;
        if linewise {
            self.shape = RegisterShape::Linewise;
        } else if let RegisterShape::Blockwise { width } = self.shape {
            let more_width = match more.shape {
                RegisterShape::Blockwise { width } => width.get(),
                _ => more
                    .text
                    .lines()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or(0),
            };
            self.shape = RegisterShape::Blockwise {
                width: DisplayColumn::new(width.get().max(more_width)),
            };
        }
        if self.shape != RegisterShape::Characterwise && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        self.text.push_str(&more.text);
        if linewise && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        self.file_provenance = None;
        self.pieces.clear();
    }
}

/// A register as one-line field text: a linewise register of a single
/// line pastes that line (its break is the register's shape, not
/// content). Text with inner breaks stays whole so the field refuses
/// it visibly instead of truncating.
pub(crate) fn field_text(register: &Register) -> &str {
    if register.shape != RegisterShape::Linewise {
        return &register.text;
    }
    let line = register
        .text
        .strip_suffix('\n')
        .map_or(register.text.as_str(), |line| {
            line.strip_suffix('\r').unwrap_or(line)
        });
    if line.contains('\n') {
        &register.text
    } else {
        line
    }
}

/// What produced the text — the rules differ (`"0` is a yank's, the
/// numbered shift and `"-` are a delete's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Yank,
    /// A delete or change. `reg_one` is vim's `use_reg_one`: the motion
    /// was one of `% ( ) ` / ? n N { }`, which always fills `"1`.
    Delete {
        reg_one: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    #[error("register \"{0} is read-only")]
    ReadOnly(char),
    #[error("\"{0} is not a register")]
    Invalid(char),
}

static EMPTY: Register = Register {
    text: String::new(),
    shape: RegisterShape::Characterwise,
    file_provenance: None,
    pieces: Vec::new(),
};

#[derive(Debug, Default)]
pub(crate) struct RegisterStore {
    /// `""`: what the last write left (vim's `y_previous`).
    unnamed: Option<Register>,
    /// `"0` the last unnamed yank, `"1`–`"9` the delete history.
    digits: [Option<Register>; 10],
    /// `"-`: the last delete within one line.
    small: Option<Register>,
    named: [Option<Register>; 26],
    /// `"+`/`"*`: what this editor last wrote to the system clipboard.
    /// Reads of the live clipboard are a provider job, never this cell.
    clipboard: Option<Register>,
}

/// The vim-valid register a write may name, already lowercased.
enum Cell {
    Digit(usize),
    Named(usize),
    Small,
    Clipboard,
}

fn cell(name: char) -> Result<Cell, RegisterError> {
    match name {
        '0'..='9' => Ok(Cell::Digit(name as usize - '0' as usize)),
        'a'..='z' => Ok(Cell::Named(name as usize - 'a' as usize)),
        'A'..='Z' => Ok(Cell::Named(name as usize - 'A' as usize)),
        '-' => Ok(Cell::Small),
        '+' | '*' => Ok(Cell::Clipboard),
        '.' | ':' | '/' | '%' | '#' => Err(RegisterError::ReadOnly(name)),
        other => Err(RegisterError::Invalid(other)),
    }
}

impl RegisterStore {
    fn slot(&mut self, cell: &Cell) -> &mut Option<Register> {
        match cell {
            Cell::Digit(index) => &mut self.digits[*index],
            Cell::Named(index) => &mut self.named[*index],
            Cell::Small => &mut self.small,
            Cell::Clipboard => &mut self.clipboard,
        }
    }

    /// A stored register. `None`/`"` is the unnamed register; `_` and
    /// never-written registers read empty.
    pub(crate) fn get(&self, name: Option<char>) -> Result<&Register, RegisterError> {
        let slot = match name {
            None | Some('"') => &self.unnamed,
            Some('_') => return Ok(&EMPTY),
            Some(name) => match cell(name)? {
                Cell::Digit(index) => &self.digits[index],
                Cell::Named(index) => &self.named[index],
                Cell::Small => &self.small,
                Cell::Clipboard => &self.clipboard,
            },
        };
        Ok(slot.as_ref().unwrap_or(&EMPTY))
    }

    /// Whether an operator may name this register (`"_` and the unnamed
    /// register included): asked before the edit, so a refused name
    /// never deletes text it cannot keep.
    pub(crate) fn writable(name: Option<char>) -> Result<(), RegisterError> {
        match name.filter(|name| !matches!(name, '"' | '_')) {
            Some(name) => cell(name).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Direct content (a finished macro recording): the cell only —
    /// the unnamed register and the histories do not move. Names
    /// outside `a-z`/`0-9` are not recordable and are ignored.
    pub(crate) fn set(&mut self, name: char, register: Register) {
        if let Ok(target @ (Cell::Named(_) | Cell::Digit(_))) = cell(name) {
            *self.slot(&target) = Some(register);
        }
    }

    /// One yank/delete lands. Returns the text to publish to the system
    /// clipboard: a write that named `+`/`*`, or a plain yank.
    pub(crate) fn write(
        &mut self,
        name: Option<char>,
        register: Register,
        origin: Origin,
    ) -> Result<Option<String>, RegisterError> {
        let name = name.filter(|name| *name != '"');
        if name == Some('_') {
            return Ok(None);
        }
        let target = name.map(cell).transpose()?;
        let append = name.is_some_and(|name| name.is_ascii_uppercase());
        let mut published = None;
        if let Some(target) = &target {
            let slot = self.slot(target);
            match slot {
                Some(existing) if append && !existing.is_empty() => existing.append(&register),
                _ => *slot = Some(register.clone()),
            }
            let written = slot.clone();
            if matches!(target, Cell::Clipboard) {
                published = written.as_ref().map(|written| written.text.clone());
            }
            self.unnamed = written;
        }
        match origin {
            Origin::Yank => {
                if matches!(target, None | Some(Cell::Digit(0))) {
                    published = Some(register.text.clone());
                    self.clipboard = Some(register.clone());
                }
                if target.is_none() {
                    self.digits[0] = Some(register.clone());
                    self.unnamed = Some(register);
                }
            }
            Origin::Delete { reg_one } => {
                let within_line =
                    register.shape != RegisterShape::Linewise && !register.text.contains('\n');
                if !within_line || reg_one {
                    self.digits[1..].rotate_right(1);
                    self.digits[1] = Some(register.clone());
                    if !append {
                        self.unnamed = Some(register.clone());
                    }
                }
                if target.is_none() && within_line {
                    self.small = Some(register.clone());
                    self.unnamed = Some(register);
                }
            }
        }
        Ok(published)
    }
}
