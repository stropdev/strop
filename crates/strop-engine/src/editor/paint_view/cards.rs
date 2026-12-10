//! The small cards' data: each is `Some` only while its card is up.

use super::super::recovery::RecoveryOffer;
use super::super::{DocumentSource, Editor, InputOwner};

/// The recovery, blame, hover and welcome cards.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cards {
    /// The offer of an unsaved draft; it owns input until answered.
    pub recovery: Option<RecoveryOffer>,
    pub blame: Option<BlameView>,
    /// The server's hover text.
    pub hover: Option<String>,
    /// First launch on an empty scratch buffer.
    pub welcome: bool,
}

/// The commit card for the cursor line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameView {
    pub short_sha: String,
    pub author: String,
    pub age: String,
    pub summary: String,
    pub line: usize,
    /// Whether the line is not committed yet: there is no commit to dive into.
    pub uncommitted: bool,
}

/// The cards of `editor`.
pub fn cards(editor: &Editor) -> Cards {
    let owner = editor.input_owner();
    Cards {
        recovery: (owner == InputOwner::RecoveryOffer)
            .then(|| editor.recovery_offer())
            .flatten(),
        blame: (owner == InputOwner::BlameCard)
            .then(|| editor.blame_card())
            .flatten()
            .map(|card| BlameView {
                short_sha: card.short_sha.clone(),
                author: card.author.clone(),
                age: card.age.clone(),
                summary: card.summary.clone(),
                line: card.line,
                uncommitted: card.is_uncommitted(),
            }),
        hover: (owner == InputOwner::HoverCard)
            .then(|| editor.hover_card().map(str::to_owned))
            .flatten(),
        welcome: matches!(editor.cur().source, DocumentSource::Scratch)
            && editor.buf().path.is_none()
            && editor.buf().len_bytes() == 0
            && !editor.picker_open(),
    }
}
