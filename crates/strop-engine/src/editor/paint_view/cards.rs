//! The small cards' data: each is `Some` only while its card is up.

use strop_paint::{BlameView, Cards};

use super::super::{DocumentSource, Editor, InputOwner};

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
        under: (owner == InputOwner::HoverCard)
            .then(|| editor.hover_card.as_ref().map(|card| card.under.clone()))
            .flatten(),
        welcome: matches!(editor.cur().source, DocumentSource::Scratch)
            && editor.buf().path.is_none()
            && editor.buf().len_bytes() == 0
            && !editor.picker_open(),
    }
}
