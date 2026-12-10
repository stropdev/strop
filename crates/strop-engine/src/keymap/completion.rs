//! Insert completion bindings: the insert table lists these rows and the
//! completion card's compact hints read their keys, so both agree.
use super::{Binding, Handler};

pub const REQUEST: Binding = Binding {
    keys: "ctrl-space",
    desc: "code completion: language service + current source words",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-request",
    handler: Handler::Contextual,
};
pub const LANGUAGE: Binding = Binding {
    keys: "ctrl-x ctrl-o",
    desc: "language-service completion",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-language",
    handler: Handler::Contextual,
};
pub const WORDS: Binding = Binding {
    keys: "ctrl-n ctrl-p",
    desc: "source words; choose next/previous completion",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-words",
    handler: Handler::Contextual,
};
pub(crate) const ARROWS: Binding = Binding {
    keys: "up down",
    desc: "choose completion when open; otherwise move the caret",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-arrows",
    handler: Handler::Contextual,
};
pub const ACCEPT: Binding = Binding {
    keys: strop_paint::chords::ACCEPT,
    desc: "accept choice",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-accept",
    handler: Handler::Contextual,
};
pub const DISMISS: Binding = Binding {
    keys: strop_paint::chords::DISMISS,
    desc: "dismiss",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "completion-dismiss",
    handler: Handler::Contextual,
};
pub const CYCLE: Binding = Binding {
    keys: strop_paint::chords::CYCLE,
    desc: "indent/dedent; with the menu open, cycle candidates with a live preview",
    labels: &[],
    sections: &["insert"],
    live: true,
    readonly: false,
    id: "insert-tab",
    handler: Handler::Contextual,
};
