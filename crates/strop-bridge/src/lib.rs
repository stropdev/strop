//! Version 1: one local editor and one client. No native dependencies.
pub mod codec;
pub mod frames;
pub mod input;
pub mod wirelog;
use input::Input;
use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Client {
    Hello {
        protocol: u32,
    },
    Bye {
        reason: String,
    },
    Input(Input),
    Resize {
        cols: u16,
        rows: u16,
    },
    Focus(bool),
    FrameAck {
        seq: u64,
    },
    ClipboardReply {
        id: u64,
        result: Result<String, ClipboardError>,
    },
    Close,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Server {
    Hello {
        protocol: u32,
        strop_version: String,
    },
    Frame(Frame),
    SetClipboard {
        text: String,
    },
    ClipboardRead {
        id: u64,
    },
    Bye {
        reason: String,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardError {
    Unavailable,
    TooLarge,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    pub pane: u32,
    pub document: u64,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorStyle {
    pub shape: CursorShape,
    pub blinking: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

/// Same positional representation as the recorded cell observation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run(
    pub u16,
    pub String,
    pub u32,
    pub u32,
    pub u32,
    pub u16,
    pub bool,
);
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub seq: u64,
    pub size: (u16, u16),
    pub rows: Vec<(u16, Vec<Run>)>,
    pub cursor: Option<(u16, u16)>,
    pub cursor_style: CursorStyle,
    pub focus: Focus,
    pub text_input: bool,
}

/// The scalar values a cell symbol keeps when a frame does not fit one message (#436).
pub const FIRST_CAP: usize = 16;
/// The last cap: the base character alone. A frame capped here fits `codec::MAX_PAYLOAD`
/// whatever its cells hold (see `a_frame_of_base_characters_fits_in_one_message`).
pub const LAST_CAP: usize = 1;

impl Frame {
    /// Keep at most `scalars` scalar values of every cell symbol (the base character and
    /// the first marks of a grapheme cluster). Colours and attributes are untouched.
    ///
    /// A symbol is the only part of a cell with no bound on the wire: a cluster with
    /// thousands of combining marks is 2 or 3 bytes per mark. With `scalars == 1`, the
    /// worst cell is `[1,"<4 bytes>",16843267,16843267,16843267,65535,false],`, which is
    /// 46 bytes plus the symbol (at most 6, an escaped control character): 52. A grid
    /// has at most 131072 cells and a row costs at most 11 bytes (`[65534,[` and `]],`), so
    /// a frame is at most 131072 x 63 + 200 = 8,257,736 bytes, under the 8,388,608 of
    /// `codec::MAX_PAYLOAD`.
    pub fn cap_symbols(&mut self, scalars: usize) {
        for (_, row) in &mut self.rows {
            for Run(_, symbol, ..) in row {
                if let Some((end, _)) = symbol.char_indices().nth(scalars) {
                    symbol.truncate(end);
                }
            }
        }
    }
}

pub fn mismatch(peer: u32) -> Option<String> {
    (peer != PROTOCOL).then(|| format!("bridge protocol mismatch: local {PROTOCOL}, peer {peer}"))
}
