//! Pure dot-repeat (`Change`, `Dot`, `Put`, `VisualRepeat`) models (`#501`, RFC D3).

use strop_core::id::DisplayColumn;
use strop_grammar::{Command, Op};

use crate::world::input::VisualVerb;

/// How a Normal-mode put places the register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PutKind {
    Plain,
    /// The cursor passes the new text.
    Pass,
    /// Lines take the current line's indent.
    Indented,
}

/// A Normal put, as `.` repeats it: with its register and its count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Put {
    pub(crate) kind: PutKind,
    pub(crate) before: bool,
    pub(crate) register: Option<char>,
    pub(crate) count: usize,
}

impl Put {
    /// The put `.` makes: a count replaces the count, and a numbered
    /// register gives way to the next one (Vim's `"1p...`).
    pub(crate) fn again(self, count: Option<usize>) -> Self {
        let register = match self.register {
            Some(digit @ '1'..='8') => Some(char::from(digit as u8 + 1)),
            register => register,
        };
        Self {
            register,
            count: count.unwrap_or(self.count),
            ..self
        }
    }
}

/// How much text a Visual repeat covers, measured from the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VisualExtent {
    /// `V`: this many whole lines.
    Lines(usize),
    /// `v` within one line: this many cells.
    Cells(usize),
    /// `v` over several lines, the last one ending on this cell.
    ToCell { lines: usize, cell: DisplayColumn },
    /// `v` after `$`: to the end of the last of these lines.
    ToLineEnd { lines: usize },
}

impl VisualExtent {
    pub(crate) fn lines(self) -> usize {
        match self {
            VisualExtent::Lines(lines)
            | VisualExtent::ToCell { lines, .. }
            | VisualExtent::ToLineEnd { lines } => lines,
            VisualExtent::Cells(_) => 1,
        }
    }
}

/// A Visual verb as `.` repeats it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VisualRepeat {
    pub(crate) extent: VisualExtent,
    pub(crate) verb: VisualVerb,
    pub(crate) count: Option<usize>,
    pub(crate) register: Option<char>,
    pub(crate) arg: char,
}

/// What `.` does again.
#[derive(Debug, Clone)]
pub(crate) enum Change {
    /// A grammar command, resolved afresh from the cursor (0014): `.`
    /// never replays a stale key string through a changed keymap.
    Command(Command),
    /// A direct command's keys (`J`, `gp`, `R`, an Insert entry, …).
    Keys(String),
    /// A Visual verb over the same extent from the cursor.
    Visual(VisualRepeat),
    /// A Normal put, with its register and count.
    Put(Put),
}

impl Change {
    /// A change that opens Insert: when it finds nothing to change,
    /// there is no Insert to type the recorded text into.
    pub(crate) fn opens_insert(&self) -> bool {
        match self {
            Change::Command(command) => command.op == Some(Op::Change),
            Change::Visual(repeat) => matches!(
                repeat.verb,
                VisualVerb::Operator(Op::Change) | VisualVerb::Lines(Op::Change)
            ),
            Change::Keys(_) | Change::Put(_) => false,
        }
    }
}

/// The last change and the text its Insert session typed.
#[derive(Debug, Clone, Default)]
pub(crate) struct Dot {
    pub(crate) change: Option<Change>,
    /// What the last Insert session typed: replayed after the change,
    /// and the `".` register.
    pub(crate) insert: Option<String>,
}

impl Dot {
    /// A new change: an earlier Insert's text is not part of it.
    pub(crate) fn record(&mut self, change: Change) {
        self.change = Some(change);
        self.insert = None;
    }

    /// An Insert entry (`i`, `A`, `o`, …): Esc adds the typed text.
    pub(crate) fn enter(&mut self, change: Change) {
        self.change = Some(change);
    }
}
