//! Shared request ownership, diagnostics and negotiated coordinate domains.
use std::path::PathBuf;
use strop_core::id::{BufferRevision, ByteColumn, DocumentId, LineIndex};
use strop_core::workspace::ResourceLocation;

/// Diagnostic severity (R13): a named domain, never a raw u8. Variant
/// order matches the LSP rank, so `min_by_key` keeps the worst entry.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}

impl Severity {
    /// Gutter/picker letter.
    pub(crate) const fn char(self) -> char {
        match self {
            Self::Error => 'E',
            Self::Warning => 'W',
            Self::Information => 'I',
            Self::Hint => 'H',
        }
    }
}

/// A text-document wire version on one connection. Monotonic across
/// reopens so a stale versioned diagnostic can never relabel itself as
/// belonging to a new document incarnation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct WireVersion(i32);

impl WireVersion {
    pub const fn new(value: i32) -> Self {
        Self(value)
    }
    pub const fn get(self) -> i32 {
        self.0
    }
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// A diagnostic as the server sent it: server-domain columns until the
/// editor resolves them against its rope with the negotiated encoding.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Diag {
    pub line: LineIndex,
    pub col: ServerColumn,
    pub end_line: LineIndex,
    pub end_col: ServerColumn,
    pub severity: Severity,
    pub message: String,
}

impl Diag {
    /// Convert to the editor's byte domain. Lines beyond the current
    /// document (the server computed on older content) clamp instead of
    /// panicking; empty documents resolve to line 0.
    pub fn resolve(self, encoding: PositionEncoding, buffer: &strop_core::Buffer) -> ResolvedDiag {
        let last = buffer.len_lines().saturating_sub(1);
        let line = LineIndex::new(self.line.get().min(last));
        let end_line = LineIndex::new(self.end_line.get().min(last));
        let start_text = buffer.line_text(line);
        let end_text = if end_line == line {
            start_text.clone()
        } else {
            buffer.line_text(end_line)
        };
        ResolvedDiag {
            line,
            col: to_byte_col(&start_text, self.col, encoding),
            end_line,
            end_col: to_byte_col(&end_text, self.end_col, encoding),
            severity: self.severity,
            message: self.message,
        }
    }
}

/// A diagnostic in the editor's byte domain: columns are UTF-8 byte
/// offsets into the line, ready for gutter/underline math.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedDiag {
    pub line: LineIndex,
    pub col: ByteColumn,
    pub end_line: LineIndex,
    pub end_col: ByteColumn,
    pub severity: Severity,
    pub message: String,
}

impl ResolvedDiag {
    pub fn severity_char(&self) -> char {
        self.severity.char()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ServerId(u64);
impl ServerId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
    pub fn allocate() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        match NEXT.fetch_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |n| n.checked_add(1),
        ) {
            Ok(value) => Self(value),
            Err(_) => panic!("LSP server identity exhausted"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RequestId(u64);
impl RequestId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequestStamp {
    pub request: RequestId,
    pub server: ServerId,
    pub document: DocumentId,
    pub revision: BufferRevision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PositionEncoding {
    Utf8,
    Utf16,
}

#[cfg(test)]
/// Byte column → server column for one line's text.
pub(crate) fn to_server_col(
    line: &str,
    byte_col: ByteColumn,
    enc: PositionEncoding,
) -> ServerColumn {
    crate::to_server_col_slice(line.into(), byte_col, enc)
}

/// Server column → byte column for one line's text.
pub(crate) fn to_byte_col(
    line: &str,
    server_col: ServerColumn,
    enc: PositionEncoding,
) -> ByteColumn {
    crate::to_byte_col_slice(line.into(), server_col, enc)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum LocKind {
    References,
    Implementation,
    TypeDefinition,
    Declaration,
}
impl LocKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::References => "references",
            Self::Implementation => "implementation",
            Self::TypeDefinition => "type definition",
            Self::Declaration => "declaration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequestKind {
    Goto,
    Hover,
    SwitchHeader,
    Locations(LocKind),
    Format,
    Rename,
    CodeAction,
    /// All symbols in one document — no position rides the request.
    DocumentSymbols,
    /// `workspace/willRenameFiles` — a file rename about to happen.
    WillRenameFiles,
    /// All symbols in the workspace matching a query string —
    /// document-free (0063 §2).
    WorkspaceSymbols,
    Completion,
    CompletionResolve,
}

impl RequestKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Goto => "goto definition",
            Self::Hover => "hover",
            Self::SwitchHeader => "switch source/header",
            Self::Locations(kind) => kind.label(),
            Self::Format => "format",
            Self::Rename => "rename",
            Self::CodeAction => "code action",
            Self::DocumentSymbols => "document symbols",
            Self::WillRenameFiles => "file rename preparation",
            Self::WorkspaceSymbols => "workspace symbols",
            Self::Completion => "completion",
            Self::CompletionResolve => "completion item resolve",
        }
    }
}

/// Why a request was never admitted (R9: no silent `None`). Refused
/// requests get no stamp and no wire traffic; the caller reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequestRefusal {
    /// The document is not open on this connection.
    NotOpen,
    /// The buffer moved past the captured revision — re-request.
    StaleRevision,
    /// The server advertised no provider for this request kind.
    Unsupported,
    /// The server has not finished initializing — ask again later.
    NotReady,
    /// The monotonic request-id domain has no unused identity.
    IdentityExhausted,
    /// The bounded wire queue is full — the connection is not
    /// draining (0056 AR06). Visible refusal, never a silent drop.
    Overloaded,
    /// Payload/coordinate shape does not match the typed request method.
    InvalidInput,
    /// One captured request exceeds its retained byte budget.
    Oversized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct ServerColumn(usize);
impl ServerColumn {
    pub const fn new(value: usize) -> Self {
        Self(value)
    }
    pub const fn get(self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ServerPosition {
    pub line: LineIndex,
    pub column: ServerColumn,
}

/// One document-symbol row, flattened from either reply shape:
/// hierarchical `DocumentSymbol[]` (container = ancestor path) or
/// legacy flat `SymbolInformation[]` (container = its containerName).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProtoSymbol {
    pub name: String,
    pub container: String,
    pub kind: strop_core::symbol_kind::SymbolKind,
    pub location: ServerLocation,
    /// The lines the whole declaration covers (0107 §6.1).
    pub span: LineSpan,
}

/// The first and last line (0-based, inclusive) of a declaration, from
/// its first attribute or doc comment (when the source includes them) to
/// the line of its closing token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LineSpan {
    pub first: LineIndex,
    pub last: LineIndex,
    /// Exact half-open `(line, column)` pairs in the producer's encoding.
    /// Old trace rows carried only their inclusive lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranges: Option<SymbolRanges>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SymbolRanges {
    pub enclosing: [(u32, u32); 2],
    pub selection: [(u32, u32); 2],
}

impl LineSpan {
    /// One line: a symbol whose extent is only its name.
    pub const fn line(line: LineIndex) -> Self {
        Self {
            first: line,
            last: line,
            ranges: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ServerLocation {
    /// Endpoint-scoped identity of the target: a remote location can
    /// never alias the analogous local path.
    pub doc: ResourceLocation,
    pub position: ServerPosition,
}

/// One text replacement in the server domain: lines/columns are the
/// server's negotiated coordinates until the editor resolves them
/// against its rope, exactly like [`Diag`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ServerEdit {
    pub start: ServerPosition,
    pub end: ServerPosition,
    pub new_text: String,
}

/// A code action's usable payload. Command-only actions carry
/// `edits: None` with `has_external_command: true`. An action whose
/// edit cannot be applied (file operations, unverifiable versions)
/// keeps its title with `edits: None` and `has_external_command:
/// false` — the editor lists it but marks it inapplicable.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProtoAction {
    pub title: String,
    pub edits: Option<Vec<(ResourceLocation, Vec<ServerEdit>)>>,
    pub has_external_command: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReplyContext {
    pub stamp: RequestStamp,
    pub encoding: PositionEncoding,
    pub kind: RequestKind,
}

/// Source position remains byte-native until initialize negotiates
/// encoding. Serializable: the replay tape records admissions and
/// relaunches against the identical payload.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RequestInput {
    pub document: DocumentId,
    pub revision: BufferRevision,
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
    pub line: LineIndex,
    pub byte_col: ByteColumn,
    pub line_text: crate::FrozenLine,
    pub kind: RequestKind,
    /// The rename target; `None` for every non-rename request. Old
    /// tapes decode without it.
    #[serde(default)]
    pub rename_to: Option<String>,
    /// `willRenameFiles` pairs (old PATH, new PATH — the wire encodes
    /// URIs at launch); `None` otherwise.
    #[serde(default)]
    pub rename_files: Option<Vec<(std::path::PathBuf, std::path::PathBuf)>>,
}

/// An admitted request: its owning stamp plus the captured input.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PendingRequest {
    pub stamp: RequestStamp,
    pub input: RequestInput,
    /// Format options ride the admission record, not the input: a
    /// formatting request has no cursor position, and the tape
    /// serializes this record at `lsp.launch`, so a replayed format
    /// relaunches with the recorded tab width. `None` for non-format
    /// requests; old tapes decode without it.
    #[serde(default)]
    pub tab_width: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiagnosticContext {
    pub server: ServerId,
    pub document: DocumentId,
    /// Current sent revision at receipt, not proof of computation freshness
    /// for versionless diagnostics.
    pub revision: BufferRevision,
    pub encoding: PositionEncoding,
    pub version: Option<WireVersion>,
}

/// The server's hover before any rendering. An empty source is a successful
/// reply with no hover information, not a request failure.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HoverSource {
    /// Text for Enter: the original markup or the legacy values joined by LF.
    pub page: String,
    /// Card source, with legacy code blocks fenced. `None` means literal text.
    pub markdown: Option<String>,
}

impl From<String> for HoverSource {
    fn from(page: String) -> Self {
        Self {
            page,
            markdown: None,
        }
    }
}

impl From<&str> for HoverSource {
    fn from(page: &str) -> Self {
        page.to_owned().into()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum LspEvent {
    Diagnostics {
        context: DiagnosticContext,
        /// The diagnosed document: endpoint-scoped, so remote
        /// diagnostics never collide with same-bytes local paths.
        doc: ResourceLocation,
        diags: Vec<Diag>,
    },
    Ready {
        server: ServerId,
        name: String,
    },
    Failed {
        server: ServerId,
        name: String,
        hint: String,
    },
    /// A notification from the server was over the decode budget and was
    /// dropped unread (0101 §4.2). Sent once per connection: the first one
    /// is what the user is told about; the rest go to the trace.
    NotificationDropped {
        server: ServerId,
        name: String,
        tokens: usize,
    },
    /// A server-initiated `window/showMessage`: user-facing, from the
    /// owning server. `window/logMessage` stays in the trace — it is
    /// logging, not a message.
    ServerMessage {
        server: ServerId,
        name: String,
        text: String,
    },
    HoverText {
        context: ReplyContext,
        text: HoverSource,
    },
    GotoLocation {
        context: ReplyContext,
        location: ServerLocation,
    },
    Locations {
        context: ReplyContext,
        kind: LocKind,
        items: Vec<ServerLocation>,
        /// The source line each item points at, read from disk where the
        /// reply was decoded — off the editor's thread. Index-aligned
        /// with `items`; an entry is empty when the line was not read
        /// (a remote file, a missing one, or past the read bounds).
        #[serde(default)]
        sources: Vec<String>,
    },
    /// Formatting reply: the document's replacement spans in
    /// server-domain positions (empty when the server has no changes).
    Edits {
        context: ReplyContext,
        edits: Vec<ServerEdit>,
    },
    /// Rename or an edit-bearing code action: per-resource edit groups
    /// in server-domain positions.
    WorkspaceEdits {
        context: ReplyContext,
        edits: Vec<(ResourceLocation, Vec<ServerEdit>)>,
    },
    /// Code-action reply: the server's listed actions with their
    /// usable payloads.
    ActionList {
        context: ReplyContext,
        actions: Vec<ProtoAction>,
    },
    /// Document-symbol reply: the flattened tree (0047 §1) — both
    /// server reply shapes land in the same row form.
    Symbols {
        context: ReplyContext,
        symbols: Vec<ProtoSymbol>,
    },
    /// Workspace-symbol reply (0063 §2): document-free, so ownership
    /// rides the caller's generation, not a document stamp.
    WorkspaceSymbols {
        server: ServerId,
        encoding: PositionEncoding,
        generation: u64,
        symbols: Vec<ProtoSymbol>,
    },
    /// The workspace-symbol request failed on this server (R9: the
    /// request still ends in exactly one terminal event).
    WorkspaceSymbolsFailed {
        server: ServerId,
        generation: u64,
        reason: String,
    },
    /// context is the ORIGINAL request's — never re-derived.
    Note {
        context: ReplyContext,
        text: String,
    },
    /// Server-initiated `workspace/applyEdit` request (#74): routes through
    /// ONE unified ExcerptSet review buffer; the user's decision replies via
    /// `LspClient::reply_apply_edit`.
    ServerApplyEdit {
        server: ServerId,
        request_id: u64,
        encoding: PositionEncoding,
        label: Option<String>,
        edits: Vec<(ResourceLocation, Vec<ServerEdit>)>,
    },
}
