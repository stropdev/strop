//! Presentation state: what the next frame paints beyond the documents
//! themselves. None of it is part of the recorded observation except the
//! palette, which the replay seed carries explicitly.
use strop_core::trace::replay::Tick;
use strop_core::Range;

#[derive(Default)]
pub(crate) struct Presentation {
    /// The session palette (0088 §3): config supplies the startup choice,
    /// `--theme` overrides it, `:theme` switches it. Nothing is process-global.
    pub(crate) theme: strop_core::theme::ThemeId,
    /// The yank/put flash range and the tick it started.
    pub(crate) flash: Option<(Range, Tick)>,
}
