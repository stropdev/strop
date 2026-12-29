//! The small cards' data: each is `Some` only while its card is up.

use crate::view::{BlameView, Cards, WelcomeLastHere, WelcomeView};

use super::super::{Editor, InputOwner};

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
            .then(|| {
                editor
                    .lsp_state
                    .hover_card
                    .as_ref()
                    .map(|card| card.under.clone())
            })
            .flatten(),
        hunk: (owner == InputOwner::HunkCard)
            .then(|| editor.hunk_card())
            .flatten(),
        welcome: editor.welcome_shown().then(|| welcome_view(editor)),
    }
}

fn welcome_view(editor: &Editor) -> WelcomeView {
    WelcomeView {
        version: env!("CARGO_PKG_VERSION"),
        git_summary: editor.git.work.summary.clone(),
        last_here: editor.editing.places.last_here.as_ref().map(|last| {
            let relative = last
                .path
                .strip_prefix(editor.cwd())
                .ok()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or(&last.path);
            let (dir, name) = match relative.file_name() {
                Some(name) => {
                    let mut dir = relative
                        .parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .map_or_else(String::new, |parent| parent.to_string_lossy().into_owned());
                    if !dir.is_empty() {
                        dir.push(std::path::MAIN_SEPARATOR);
                    }
                    (dir, name.to_string_lossy().into_owned())
                }
                None => (String::new(), relative.to_string_lossy().into_owned()),
            };
            WelcomeLastHere {
                dir: strop_core::layout::printable_text(dir).into_owned(),
                name: strop_core::layout::printable_text(name).into_owned(),
                line: last.line.max(1),
                more_buffers: last.more_buffers,
            }
        }),
    }
}
