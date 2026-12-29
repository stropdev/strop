//! The open picker as the paint model sees it: the picker's own state,
//! borrowed, plus the few facts the engine derives around it. Everything
//! here lives below the engine, so the presentation reads no `Editor`.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use strop_core::theme::ThemeId;
use strop_core::workspace::ResourceLocation;
use strop_picker::query::suggest::Suggestion;
use strop_picker::query::HighlightSpan;
use strop_picker::{Picker, Replacer};

use crate::view::geometry::PreparedPicker;

/// The tab width of a location, as pure data derived from open documents.
#[derive(Debug, Clone)]
pub struct TabWidths {
    default: usize,
    overrides: Vec<(ResourceLocation, usize)>,
}

impl TabWidths {
    /// Answer every location with `default`, except open-document `overrides`.
    pub fn new(default: usize, overrides: Vec<(ResourceLocation, usize)>) -> Self {
        Self { default, overrides }
    }

    /// Answer every location with one fixed `width`.
    pub fn fixed(width: usize) -> Self {
        Self {
            default: width,
            overrides: Vec::new(),
        }
    }

    /// The tab width to expand `location`'s text with.
    pub fn of(&self, location: &ResourceLocation) -> usize {
        self.overrides
            .iter()
            .find(|(loc, _)| loc == location)
            .map_or(self.default, |(_, width)| *width)
    }
}

/// The manual query-suggestion list.
#[derive(Debug, Clone, Copy)]
pub struct SuggestionsView<'a> {
    pub items: &'a [Suggestion],
    pub selected: usize,
}

/// One open picker, as painted.
#[derive(Clone)]
pub struct PickerView<'a> {
    pub picker: &'a Picker,
    /// The list's heading, including any action-specific context.
    pub title: &'a str,
    /// Results are still arriving or being ranked.
    pub streaming: bool,
    /// Enter broadens a settled Buffers miss to Files with the same query.
    pub search_all_files: bool,
    pub query_highlights: &'a [HighlightSpan],
    /// The query parsed with a located error.
    pub query_diagnosed: bool,
    /// What this search does differently from the default, in words.
    pub status_row: &'a str,
    /// Active Search expression toggle state (`Aa`, `.*`, `\b`) for Search pickers.
    pub search_modes: Option<strop_picker::query::SearchModes>,
    pub suggestions: Option<SuggestionsView<'a>>,
    /// The layout preparation committed for this picker.
    pub prepared: Option<PreparedPicker>,
    /// Inline edits are only available with a single target and nonempty With.
    pub replacer: Option<Replacer>,
    /// Enter in the empty With field would review deletion of included hits.
    pub review_deletion: bool,
    pub cwd: &'a Path,
    pub tab_widths: TabWidths,
    /// The theme currently applied, for the theme chooser's detail.
    pub applied_theme: ThemeId,
    /// Cached per-path Git status letters (`M`, `A`, `?`, `D`, `U`) for Find File rows.
    pub git_marks: &'a HashMap<String, char>,
    /// The source preview beside the results; `None` paints the blank pane.
    pub preview: Option<PreviewView>,
}

/// The preview pane, resolved for the pane's size.
#[derive(Debug, Clone)]
pub struct PreviewView {
    /// The authority (`ssh:host`), kept whole when the path clips.
    pub authority: Option<String>,
    /// The path, workspace-relative when it is under the root.
    pub path: String,
    /// Detected language display name (`Rust`, `TOML`, …), when known.
    pub language: Option<&'static str>,
    /// The focused one-based source line.
    pub focus_line: Option<usize>,
    pub body: PreviewBody,
}

/// What fills the preview pane under its header.
#[derive(Debug, Clone)]
pub enum PreviewBody {
    /// The source vanished mid-stream: nothing is painted, not even the header.
    Absent,
    Loading,
    /// One plain line: a failure, a cancellation or a bad range.
    Message(String),
    /// A window of source lines.
    Source {
        rope: ropey::Rope,
        /// The tab width hard tabs expand to.
        tab: usize,
        /// The lines to paint.
        window: std::ops::Range<usize>,
        /// The syntax spans, ordered by start, covering the window.
        spans: Vec<strop_syntax::Span>,
        /// The hit to emphasise.
        matched: Option<strop_core::Range>,
        /// Live replacement text for the focused included hit in With mode.
        live_replace: Option<String>,
    },
}

impl fmt::Debug for PickerView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickerView")
            .field("kind", &self.picker.kind)
            .field("streaming", &self.streaming)
            .finish_non_exhaustive()
    }
}
