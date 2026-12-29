//! Pure Ex command-line completion & remote-path completion types owned by the
//! editing reducer (`#501`, RFC D3).

use std::sync::LazyLock;

use nucleo_matcher::{Config, Matcher, Utf32Str};
use parking_lot::Mutex;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::Completion as WorkerCompletion;

use crate::view::MenuKind;

pub(crate) static MATCHER: LazyLock<Mutex<Matcher>> =
    LazyLock::new(|| Mutex::new(Matcher::new(Config::DEFAULT)));

/// The fuzzy score of `word` in `text` (smart case), and the matched
/// character positions as a bitmask of the first 64 characters.
pub(crate) fn fuzzy(word: &str, text: &str, indices: &mut Vec<u32>) -> Option<(u16, u64)> {
    if !word.is_ascii() || !text.is_ascii() {
        return fuzzy_unicode(word, text);
    }
    let mut matcher = MATCHER.lock();
    matcher.config.ignore_case = !word.bytes().any(|b| b.is_ascii_uppercase());
    indices.clear();
    let score = matcher.fuzzy_indices(
        Utf32Str::Ascii(text.as_bytes()),
        Utf32Str::Ascii(word.as_bytes()),
        indices,
    )?;
    Some((score, mask(indices)))
}

/// Names and paths past ASCII take the allocating path (never a command).
fn fuzzy_unicode(word: &str, text: &str) -> Option<(u16, u64)> {
    let (score, columns) = strop_picker::fuzzy_score(word, text)?;
    Some((
        u16::try_from(score.max(0)).unwrap_or(u16::MAX),
        mask(&columns),
    ))
}

fn mask(indices: &[u32]) -> u64 {
    indices
        .iter()
        .filter(|&&at| at < 64)
        .fold(0, |mask, &at| mask | 1 << at)
}

/// The first `count` characters matched.
pub(crate) fn prefix_mask(count: usize) -> u64 {
    if count >= 64 {
        u64::MAX
    } else {
        (1u64 << count) - 1
    }
}

/// Scratch kept between keys so ranking never allocates once warm.
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    pub(crate) indices: Vec<u32>,
    /// (score, table index, matched) for the fuzzy tier.
    pub(crate) fuzzy: Vec<(u16, usize, u64, &'static str)>,
}

/// Row text: borrowed from the registry, or owned (paths, buffers).
#[derive(Debug, Clone)]
pub(crate) enum Text {
    Static(&'static str),
    Owned(Box<str>),
}

impl Text {
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Static(text) => text,
            Self::Owned(text) => text,
        }
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::Static("")
    }
}

/// One menu row.
#[derive(Debug, Clone)]
pub struct Row {
    /// What `Tab` writes into the line.
    pub(crate) text: Text,
    /// What the menu shows, when not `text` (a path's last segment).
    pub(crate) label: Option<Text>,
    /// The shortest abbreviation (commands) or the buffer number.
    pub(crate) abbrev: Text,
    pub(crate) doc: Text,
    /// The Normal key that does the same.
    pub(crate) key: Option<&'static str>,
    /// Matched characters of the label, as a bitmask of the first 64.
    pub(crate) matched: u64,
    /// A buffer with unsaved changes.
    pub(crate) mark: bool,
}

impl Row {
    pub fn text(&self) -> &str {
        self.text.as_str()
    }
    pub(crate) fn label(&self) -> &str {
        self.label.as_ref().unwrap_or(&self.text).as_str()
    }
    pub(crate) fn abbrev(&self) -> &str {
        self.abbrev.as_str()
    }
    pub fn doc(&self) -> &str {
        self.doc.as_str()
    }
    pub fn key(&self) -> Option<&'static str> {
        self.key
    }
    /// Whether the label's `index`-th character matched what was typed.
    pub fn matched(&self, index: usize) -> bool {
        index < 64 && self.matched & (1 << index) != 0
    }
    pub(crate) fn modified(&self) -> bool {
        self.mark
    }
}

/// Which local question a completion asked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RemoteCompletionQuery {
    /// Complete the endpoint token typed after `ssh://` (no `/` yet).
    Hosts { partial: String },
    /// Complete the final path segment of `ssh://<authority>/dir/seg…`.
    Path {
        authority: String,
        directory: String,
        segment: String,
    },
    Directory {
        location: strop_core::workspace::ResourceLocation,
        segment: Vec<u8>,
        #[serde(default)]
        typed: Option<String>,
    },
}

impl RemoteCompletionQuery {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Hosts { .. } => "hosts",
            Self::Path { .. } => "path",
            Self::Directory { .. } => "directory",
        }
    }
}

/// One completion answer item: the canonical URI text that replaces
/// the typed `ssh://…` token.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteCandidate {
    pub uri: String,
    pub directory: bool,
}

/// Where candidates came from — surfaced so cache is never mistaken
/// for live state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CandidateSource {
    Config,
    Connection,
    Cache,
    Directory,
}

/// The typed moment a request owns; every delivery re-checks it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteCompletionKey {
    pub focus: u64,
    pub document: DocumentId,
    pub revision: BufferRevision,
    /// Full prompt text (sigil included) at request time.
    pub text: String,
    pub cursor: usize,
    pub query: RemoteCompletionQuery,
    pub prefix_body: String,
}

/// The worker's terminal answer.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum RemoteCompletionResult {
    Candidates {
        items: Vec<RemoteCandidate>,
        source: CandidateSource,
        notes: Vec<String>,
        listed_directory: Option<String>,
    },
    ConnectRequired {
        endpoint: String,
    },
}

/// One worker delivery, ticket-stamped like every other service.
pub(crate) type RemoteCompletionEvent =
    WorkerCompletion<RemoteCompletionKey, RemoteCompletionResult>;

/// A landed listing, refiltered as the user types in the same directory.
#[derive(Debug, Clone)]
pub(crate) struct Listing {
    /// Body offset of the completed token.
    pub(crate) start: usize,
    /// The token up to the segment the listing filters (`src/`, `ssh://build/var/`, `ssh://`).
    pub(crate) base: String,
    /// The segment the worker filtered by; typing past it refilters.
    pub(crate) segment: String,
    pub(crate) items: Vec<RemoteCandidate>,
    /// The worker's answer is in.
    pub(crate) landed: bool,
    /// `:cd` lists directories only.
    pub(crate) directories: bool,
}

/// The menu's state: refilled in place as the line changes.
#[derive(Debug, Default)]
pub struct Completion {
    pub(crate) open: bool,
    pub(crate) kind: MenuKind,
    pub(crate) title: Text,
    pub(crate) note: Option<Box<str>>,
    pub(crate) rows: Vec<Row>,
    /// The body bytes the rows replace.
    pub(crate) span: (usize, usize),
    /// What was typed there, put back after the last row.
    pub(crate) typed: String,
    pub(crate) selected: Option<usize>,
    /// How the command on the line is typed (`:w[!] [file]`).
    pub(crate) usage: Option<&'static str>,
    pub(crate) listing: Option<Listing>,
    /// `Tab` asked for a path listing: select its first row when it lands.
    pub(crate) select_on_arrival: bool,
    pub(crate) scratch: Scratch,
}

impl Completion {
    /// Whether the menu shows (open, with rows).
    pub(crate) fn is_open(&self) -> bool {
        self.open && !self.rows.is_empty()
    }
    pub(crate) fn kind(&self) -> MenuKind {
        self.kind
    }
    pub(crate) fn title(&self) -> &str {
        self.title.as_str()
    }
    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }
    /// How the command on the line is typed, when one is named.
    pub(crate) fn usage(&self) -> Option<&'static str> {
        self.usage
    }
    /// The body offset the menu's rows start at (it hangs under it).
    pub fn anchor(&self) -> usize {
        self.span.0
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.selected = None;
        self.rows.clear();
    }

    /// The line closed: forget everything.
    pub(crate) fn reset(&mut self) {
        self.close();
        self.usage = None;
        self.listing = None;
        self.select_on_arrival = false;
        self.note = None;
    }

    /// Show `kind` rows (already in `self.rows`) for `[start, end)`.
    pub(crate) fn show(
        &mut self,
        kind: MenuKind,
        title: Text,
        body: &str,
        start: usize,
        end: usize,
    ) {
        self.open = true;
        self.kind = kind;
        self.title = title;
        self.span = (start, end);
        if self.typed.capacity() == 0 {
            self.typed.reserve(64);
        }
        self.typed.clear();
        self.typed.push_str(&body[start..end]);
        self.selected = None;
    }
}

/// `Tab`-family steps through the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Next,
    Previous,
    /// `Ctrl-D`: open without selecting.
    List,
    /// `Ctrl-Y`: keep the selected row, close.
    Accept,
    /// `Ctrl-E`: put back what was typed, close.
    Dismiss,
}
