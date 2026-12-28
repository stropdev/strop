//! Protocol 2 (docs/specs/bridge.md): one local editor and one client. No native dependencies.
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
pub const PROTOCOL: u32 = 2;
/// The lowest it speaks. Protocol 2 is the floor: protocol 1 had no range (D-034).
pub const LOWEST: u32 = 2;

/// The first message of both sides, in both directions (D-033). Fields are only ever added,
/// each with a default, so a protocol 1 peer decodes it and a protocol 2 peer decodes
/// `{"Hello":{"protocol":1}}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WireHello")]
pub struct Hello {
    /// The highest protocol spoken; the one field protocol 1 reads.
    pub protocol: u32,
    /// The lowest; `protocol` when absent.
    pub lowest: u32,
    /// Capability names; an unknown name is ignored.
    pub capabilities: Vec<String>,
    /// Of the program that sent it.
    pub strop_version: String,
}
#[derive(Deserialize)]
struct WireHello {
    protocol: u32,
    #[serde(default)]
    lowest: Option<u32>,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    strop_version: String,
}
impl From<WireHello> for Hello {
    fn from(wire: WireHello) -> Self {
        Self {
            protocol: wire.protocol,
            lowest: wire.lowest.unwrap_or(wire.protocol),
            capabilities: wire.capabilities,
            strop_version: wire.strop_version,
        }
    }
}
impl Hello {
    /// This build's `Hello`, naming the capabilities it can use.
    pub fn local(capabilities: &[Capability]) -> Self {
        Self {
            protocol: PROTOCOL,
            lowest: LOWEST,
            capabilities: capabilities.iter().map(|c| c.name().to_owned()).collect(),
            strop_version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

/// The closed list of capability names (spec, "Capabilities").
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
}
impl Capability {
    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Theme => "theme",
            Self::MouseCapture => "mouse_capture",
            Self::Detach => "detach",
            Self::Open => "open",
            Self::ClipboardChunks => "clipboard_chunks",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Title,
            Self::Theme,
            Self::MouseCapture,
            Self::Detach,
            Self::Open,
            Self::ClipboardChunks,
        ]
        .into_iter()
        .find(|capability| capability.name() == name)
    }
}

/// How a session ended. The detail beside it is shown, never compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ByeKind {
    Quit,
    Detached,
    Mismatch,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
}

/// The one rule of the handshake, run by both sides over the same two `Hello`s: the highest
/// common protocol and the capabilities both named, or a `Bye(Mismatch)` that names both
/// ranges and both versions, says which side is older and how to update it.
pub fn negotiate(local: &Hello, peer: &Hello) -> Result<Agreed, Bye> {
    let protocol = local.protocol.min(peer.protocol);
    if protocol < local.lowest || protocol < peer.lowest {
        // The ranges can only fail to meet when the protocols differ: the lower is the older.
        let older = if local.protocol == protocol {
            "this side is the older one"
        } else {
            "the peer is the older one"
        };
        return Err(Bye::new(
            ByeKind::Mismatch,
            format!(
                "bridge protocol mismatch: this side speaks {}-{} (strop {}), the peer {}-{} \
                 (strop {}); {older}. Update the older side: `strop update` for the editor, \
                 the download page for the window",
                local.lowest,
                local.protocol,
                local.strop_version,
                peer.lowest,
                peer.protocol,
                peer.strop_version,
            ),
        ));
    }
    let named: BTreeSet<Capability> = local
        .capabilities
        .iter()
        .filter_map(|name| Capability::from_name(name))
        .collect();
    let capabilities = peer
        .capabilities
        .iter()
        .filter_map(|name| Capability::from_name(name))
        .filter(|capability| named.contains(capability))
        .collect();
    Ok(Agreed {
        protocol,
        capabilities,
    })
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// A paste in chunks: begins the reply to read `id` (`clipboard_chunks`; spec, "Chunked
    /// clipboard").
    ClipboardReplyBegin {
        id: u64,
        total: u64,
    },
    ClipboardReplyChunk {
        id: u64,
        text: String,
    },
    /// The window refuses the copy `transfer`.
    SetClipboardCancel {
        transfer: u64,
    },
    Close,
    /// Close the window and keep the session. Sent only when `detach` was agreed (BRIDGE-4);
    /// the server answers `Bye(Detached)`.
    Detach,
    /// Open this file in the session as `:e` would (bridge.md, "Opening a file"). Sent only
    /// when `open` was agreed (BRIDGE-4). `path` is an absolute path in the editor's file
    /// system; the client converts it. Never typed into anything.
    Open {
        path: String,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Server {
    Hello(Hello),
    Frame(Frame),
    SetClipboard {
        text: String,
    },
    ClipboardRead {
        id: u64,
    },
    /// A copy in chunks (`clipboard_chunks`; spec, "Chunked clipboard").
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
#[tauten::persisted]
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
    /// Present when the facts differ from the acknowledged frame's, or the frame is full
    /// (D-035). Absent from a peer that agreed no capability, and from every protocol 2
    /// frame before this field existed.
    #[serde(default)]
    pub facts: Option<Facts>,
}

/// The typed facts a window cannot read off the cells (#533). A field is `Some` exactly
/// when its capability was agreed: a side never sends what was not.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
/// The document the window shows: `name` at most `Title::MAX_NAME` bytes, no control
/// characters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
}
/// The theme's base colours as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub base: u32,
    pub text: u32,
    /// Required by protocol 2. The window tries this ink if `cursor` misses 3:1 on `base`.
    pub accent: u32,
    /// The editor uses `text` for the cursor; a block draws its glyph in `base`.
    pub cursor: u32,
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
