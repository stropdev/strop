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

pub fn mismatch(peer: u32) -> Option<String> {
    (peer != PROTOCOL).then(|| format!("bridge protocol mismatch: local {PROTOCOL}, peer {peer}"))
}
