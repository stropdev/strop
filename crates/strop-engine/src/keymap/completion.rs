//! Insert completion bindings: the insert table lists these rows and the
//! completion card's compact hints read their keys, so both agree.
use super::{Binding, Handler};

pub(crate) const REQUEST: Binding = Binding {
    keys: "ctrl-space",
    desc: "code completion: language service + current source words",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: true,
    id: "completion-request",
    handler: Handler::Contextual,
};
pub(crate) const LANGUAGE: Binding = Binding {
    keys: "ctrl-x ctrl-o",
    desc: "language-service completion",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: true,
    id: "completion-language",
    handler: Handler::Contextual,
};
pub(crate) const WORDS: Binding = Binding {
    keys: "ctrl-n ctrl-p",
    desc: "source words; choose next/previous completion",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: true,
    id: "completion-words",
    handler: Handler::Contextual,
};
pub(crate) const ARROWS: Binding = Binding {
    keys: "up down",
    desc: "choose completion when open; otherwise move the caret",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: true,
    id: "completion-arrows",
    handler: Handler::Contextual,
};
pub(crate) const ACCEPT: Binding = Binding {
    keys: strop_paint::chords::ACCEPT,
    desc: "accept the choice or first suggestion",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-accept",
    handler: Handler::Contextual,
};
pub(crate) const DISMISS: Binding = Binding {
    keys: strop_paint::chords::DISMISS,
    desc: "dismiss",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: true,
    id: "completion-dismiss",
    handler: Handler::Contextual,
};
pub(crate) const CYCLE: Binding = Binding {
    keys: strop_paint::chords::CYCLE,
    desc: "indent/dedent; with the menu open, choose and cycle (preview buffer words)",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "insert-tab",
    handler: Handler::Contextual,
};
