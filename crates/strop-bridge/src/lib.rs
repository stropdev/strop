//! Protocol 3 (docs/specs/bridge.md): compact binary styled-span protocol between one
//! editor session and one client. Pure safe Rust, no native dependencies.
#![forbid(unsafe_code)]
#![deny(unreachable_pub)]

pub mod cell;
pub mod clipboard;
pub mod codec;
pub mod frames;
pub mod input;
pub mod refined;
pub mod wirelog;

use input::Input;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The highest protocol this build speaks.
pub const PROTOCOL: u32 = 3;
/// The lowest it speaks (`strop-gui` was retired before release, #1171).
pub const LOWEST: u32 = 3;
/// Maximum number of cells in a bridge grid (`cols * rows <= 131_072`).
pub const MAX_CELLS: u32 = 131_072;

/// Color depth capability advertised in `Hello` and negotiated symmetrically (#1148).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum ColorDepth {
    #[default]
    TrueColor = 0,
    Ansi256 = 1,
    Ansi16 = 2,
}

impl ColorDepth {
    pub fn to_u8(self) -> u8 {
        self as u8
    }

    pub fn from_u8(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::TrueColor),
            1 => Some(Self::Ansi256),
            2 => Some(Self::Ansi16),
            _ => None,
        }
    }

    /// Return the narrower of two color depths (symmetric: `Ansi16` < `Ansi256` < `TrueColor`).
    pub fn narrower(self, other: Self) -> Self {
        if self.to_u8() >= other.to_u8() {
            self
        } else {
            other
        }
    }
}

/// The closed list of capability bits in `Hello::cap_bits` (docs/specs/bridge.md, "Capabilities").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capability {
    Title,
    Theme,
    MouseCapture,
    /// A session server names it; a client names it when it can send `Client::Detach` and
    /// show `Bye(Detached)` (bridge.md, "Detach and reattach").
    Detach,
    /// A client names it when it can send `Client::Open`; the server names it when it
    /// handles one (bridge.md, "Opening a file").
    Open,
    /// Clipboard texts over `clipboard::CHUNK` bytes cross in chunks (#408).
    ClipboardChunks,
    /// TUI client supports clipboard writes via OSC-52 or a host clipboard provider (#1148).
    /// Unless `ClipboardRead` is also agreed, the server treats clipboard reads as unavailable
    /// without a network round-trip.
    Osc52Clipboard,
    /// Client can answer `Server::ClipboardRead` (#1148).
    ClipboardRead,
}

impl Capability {
    pub const ALL: [Self; 8] = [
        Self::Title,
        Self::Theme,
        Self::MouseCapture,
        Self::Detach,
        Self::Open,
        Self::ClipboardChunks,
        Self::Osc52Clipboard,
        Self::ClipboardRead,
    ];

    pub const fn bit(self) -> u64 {
        match self {
            Self::Title => 1 << 0,
            Self::Theme => 1 << 1,
            Self::MouseCapture => 1 << 2,
            Self::Detach => 1 << 3,
            Self::Open => 1 << 4,
            Self::ClipboardChunks => 1 << 5,
            Self::Osc52Clipboard => 1 << 6,
            Self::ClipboardRead => 1 << 7,
        }
    }

    pub fn bits_of(capabilities: &[Self]) -> u64 {
        let mut bits = 0u64;
        for &cap in capabilities {
            bits |= cap.bit();
        }
        bits
    }

    pub fn from_bits(bits: u64) -> BTreeSet<Self> {
        Self::ALL
            .into_iter()
            .filter(|cap| bits & cap.bit() != 0)
            .collect()
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Theme => "theme",
            Self::MouseCapture => "mouse_capture",
            Self::Detach => "detach",
            Self::Open => "open",
            Self::ClipboardChunks => "clipboard_chunks",
            Self::Osc52Clipboard => "osc52_clipboard",
            Self::ClipboardRead => "clipboard_read",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|capability| capability.name() == name)
    }
}

/// The first message of both sides, in both directions (`msg_tag = 0x01`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The highest protocol spoken.
    pub protocol: u32,
    /// The lowest protocol spoken.
    pub lowest: u32,
    /// Capability bitmask; unknown bits are ignored by `negotiate`.
    pub cap_bits: u64,
    /// Color depth ceiling advertised by this side.
    pub color_depth: ColorDepth,
    /// Version string of the program that sent it.
    pub strop_version: String,
}

impl Hello {
    /// This build's `Hello`, naming the capabilities it can use.
    pub fn local(capabilities: &[Capability]) -> Self {
        Self {
            protocol: PROTOCOL,
            lowest: LOWEST,
            cap_bits: Capability::bits_of(capabilities),
            color_depth: ColorDepth::TrueColor,
            strop_version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    /// Return this `Hello` with an explicit `ColorDepth`.
    pub fn with_color_depth(mut self, color_depth: ColorDepth) -> Self {
        self.color_depth = color_depth;
        self
    }

    /// Known capability names set in `cap_bits`, in bit order (for wire logging).
    pub fn capability_names(&self) -> Vec<&'static str> {
        Capability::ALL
            .into_iter()
            .filter(|cap| self.cap_bits & cap.bit() != 0)
            .map(Capability::name)
            .collect()
    }
}

/// How a session ended. The detail beside it is shown, never compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByeKind {
    Quit,
    Detached,
    Mismatch,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bye {
    pub kind: ByeKind,
    pub detail: String,
}

impl Bye {
    pub fn new(kind: ByeKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

/// What both sides agreed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agreed {
    pub protocol: u32,
    pub capabilities: BTreeSet<Capability>,
    pub color_depth: ColorDepth,
}

/// The one rule of the handshake, run by both sides over the same two `Hello`s: the highest
/// common protocol, intersected capabilities, and narrower color depth, or a `Bye(Mismatch)`
/// naming both ranges and versions and which side is older. Lowered through
/// `strop_kernel::bridge::negotiate` (`BRIDGE-3`, #514).
pub fn negotiate(local: &Hello, peer: &Hello) -> Result<Agreed, Bye> {
    let known_mask = Capability::bits_of(&Capability::ALL);
    let Some(agreed) = strop_kernel::bridge::negotiate(
        strop_kernel::bridge::HelloCaps {
            protocol: local.protocol,
            lowest: local.lowest,
            cap_bits: local.cap_bits,
            color_depth: local.color_depth.to_u8(),
        },
        strop_kernel::bridge::HelloCaps {
            protocol: peer.protocol,
            lowest: peer.lowest,
            cap_bits: peer.cap_bits,
            color_depth: peer.color_depth.to_u8(),
        },
        known_mask,
    ) else {
        let protocol = local.protocol.min(peer.protocol);
        let older = if local.protocol == protocol {
            "this side is the older one"
        } else {
            "the peer is the older one"
        };
        return Err(Bye::new(
            ByeKind::Mismatch,
            format!(
                "bridge protocol mismatch: this side speaks {}-{} (strop {}), the peer {}-{} \
                 (strop {}); {older}. Update the older side with `strop update`",
                local.lowest,
                local.protocol,
                local.strop_version,
                peer.lowest,
                peer.protocol,
                peer.strop_version,
            ),
        ));
    };
    Ok(Agreed {
        protocol: agreed.protocol,
        capabilities: Capability::from_bits(agreed.cap_bits),
        color_depth: ColorDepth::from_u8(agreed.color_depth).unwrap_or(ColorDepth::TrueColor),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Client {
    Hello(Hello),
    Bye(Bye),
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
    /// A paste in chunks: begins the reply to read `id` (`clipboard_chunks`).
    ClipboardReplyBegin {
        id: u64,
        total: u64,
    },
    ClipboardReplyChunk {
        id: u64,
        text: String,
    },
    /// The client refuses the copy `transfer`.
    SetClipboardCancel {
        transfer: u64,
    },
    Close,
    /// Detach and keep the session. Sent only when `detach` was agreed (`BRIDGE-4`).
    Detach,
    /// Open this file in the session as `:e` would. Sent only when `open` was agreed (`BRIDGE-4`).
    Open {
        path: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Server {
    Hello(Hello),
    Frame(Frame),
    SetClipboard {
        text: String,
    },
    ClipboardRead {
        id: u64,
    },
    /// A copy in chunks (`clipboard_chunks`).
    SetClipboardBegin {
        transfer: u64,
        total: u64,
    },
    SetClipboardChunk {
        transfer: u64,
        text: String,
    },
    /// The editor abandons the copy `transfer`.
    SetClipboardCancel {
        transfer: u64,
    },
    /// The editor stops waiting for the reply to read `id`.
    ClipboardReadCancel {
        id: u64,
    },
    Bye(Bye),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClipboardError {
    Unavailable,
    TooLarge,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    pub pane: u32,
    pub document: u64,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorStyle {
    pub shape: CursorShape,
    pub blinking: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Block,
    Bar,
    Underline,
}

/// Deduplicated cell style entry in a Protocol 3 frame's style table (14 bytes on the wire).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StyleEntry {
    pub fg: u32,
    pub bg: u32,
    pub underline: u32,
    pub modifiers: u16,
}

/// Wire styled text span on one row. When `text.is_empty()` (`utf8_len == 0`), it is a
/// blank RLE run of `cell_width` spaces in `Frame::styles[style_idx]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyledSpan {
    pub style_idx: u16,
    pub cell_width: u16,
    pub text: String,
}

/// Resolved styled span used inside `frames::Grid` and `frames::Mirror` (independent of any
/// single frame's style table). Empty `text` is a blank RLE run of `cell_width` spaces.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CellSpan {
    pub style: StyleEntry,
    pub cell_width: u16,
    pub text: String,
}

/// Cell-run JSON observation retained for `strop headless --frames=FILE` and `mock-compare.py`.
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

/// Protocol 3 row-diffed binary styled-span frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub seq: u64,
    pub size: (u16, u16),
    pub full: bool,
    pub styles: Vec<StyleEntry>,
    pub rows: Vec<(u16, Vec<StyledSpan>)>,
    pub cursor: Option<(u16, u16)>,
    pub cursor_style: CursorStyle,
    pub focus: Focus,
    pub text_input: bool,
    /// Present when the facts differ from the acknowledged frame's, or the frame is full.
    pub facts: Option<Facts>,
}

/// Typed facts a client cannot read off the cells (#533). A field is `Some` exactly when
/// its capability was agreed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub title: Option<Title>,
    pub theme: Option<Theme>,
    pub mouse_capture: Option<bool>,
}

impl Facts {
    /// No field set: nothing to send.
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.theme.is_none() && self.mouse_capture.is_none()
    }

    /// Keep only the fields whose capability was agreed.
    pub fn only(mut self, agreed: &Agreed) -> Self {
        let has = |capability| agreed.capabilities.contains(&capability);
        self.title = self.title.filter(|_| has(Capability::Title));
        self.theme = self.theme.filter(|_| has(Capability::Theme));
        self.mouse_capture = self.mouse_capture.filter(|_| has(Capability::MouseCapture));
        self
    }
}

/// The document title: `name` at most `Title::MAX_NAME` bytes, no control characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    pub dirty: bool,
}

impl Title {
    pub const MAX_NAME: usize = 256;

    pub fn new(name: &str, dirty: bool) -> Self {
        let mut name: String = name.chars().filter(|c| !c.is_control()).collect();
        if let Some((end, _)) = name
            .char_indices()
            .find(|(at, c)| at.saturating_add(c.len_utf8()) > Self::MAX_NAME)
        {
            name.truncate(end);
        }
        Self { name, dirty }
    }

    /// Whether `self` satisfies the wire bounds (at most `MAX_NAME` bytes, no control chars).
    pub fn is_valid(&self) -> bool {
        self.name.len() <= Self::MAX_NAME && !self.name.chars().any(char::is_control)
    }
}

/// The theme's base colours as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub base: u32,
    pub text: u32,
    pub accent: u32,
    pub cursor: u32,
}

/// The scalar values per cell a span keeps when a frame does not fit one message (#436).
pub const FIRST_CAP: usize = 16;
/// The last cap: one scalar per cell. A frame capped here provably fits `codec::MAX_PAYLOAD`
/// (at most ~2.4 MiB for 131,072 cells vs 8 MiB limit).
pub const LAST_CAP: usize = 1;

impl Frame {
    /// Keep at most `scalars` scalar values per cell column in every non-blank span (and
    /// never exceed `u16::MAX` UTF-8 bytes per span). Colours and attributes are untouched.
    pub fn cap_symbols(&mut self, scalars: usize) {
        for (_, row) in &mut self.rows {
            for span in row {
                let limit = usize::from(span.cell_width).saturating_mul(scalars);
                if let Some((end, _)) = span.text.char_indices().nth(limit) {
                    span.text.truncate(end);
                }
                if span.text.len() > usize::from(u16::MAX) {
                    let mut end = usize::from(u16::MAX);
                    while end > 0 && !span.text.is_char_boundary(end) {
                        end -= 1;
                    }
                    span.text.truncate(end);
                }
            }
        }
    }
}
