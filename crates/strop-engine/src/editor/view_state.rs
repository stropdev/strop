//! What only painting reads (`docs/specs/state.md`, owner "view"; #501 group 2).
//! No command reads it; preparation and painting do.

use std::collections::HashMap;

use super::{prepare, presentation, Previews};

/// The view's own state, held beside the reducer's until `Engine` owns both.
pub(crate) struct ViewState {
    /// What the next frame paints beyond the documents: palette and yank
    /// flash (0088 §3). Presentation-only state.
    pub(crate) presentation: presentation::Presentation,
    /// Picker preview file cache.
    pub(crate) previews: Previews,
    /// Insertion order for bounded preview cache eviction.
    pub(crate) preview_cache_order:
        std::collections::VecDeque<strop_core::workspace::ResourceLocation>,
    /// Last view-preparation stamp (AR01): preparation runs only when the
    /// view-relevant state or geometry changed; unchanged repaints stay pure.
    /// `None` until the first [`Editor::prepare_view`].
    pub(crate) frame_stamp: Option<u64>,
    /// Accepted-preparation generation (AR03): bumps on every meaningful
    /// state/geometry change; the prepared view is keyed by it.
    pub(crate) view_generation: u64,
    /// The published prepared view (AR03), rebuilt by preparation and
    /// borrowed by the frontend per frame.
    pub(crate) prepared: prepare::PreparedView,
    /// The cursor row's exclusive choice of an inline note or an echo.
    pub(super) cursor_diagnostic: Option<crate::world::CursorDiagnostic>,
}

impl ViewState {
    pub(crate) fn new() -> Self {
        Self {
            presentation: presentation::Presentation::default(),
            previews: HashMap::new(),
            preview_cache_order: std::collections::VecDeque::new(),
            frame_stamp: None,
            view_generation: 0,
            prepared: prepare::PreparedView::empty(),
            cursor_diagnostic: None,
        }
    }

    pub(crate) fn theme(&self) -> strop_core::theme::ThemeId {
        self.presentation.theme
    }

    pub(crate) fn set_theme(&mut self, id: strop_core::theme::ThemeId) {
        self.presentation.theme = id;
    }

    pub(crate) fn apply_theme(
        &mut self,
        world: &mut crate::world::World,
        id: strop_core::theme::ThemeId,
    ) {
        self.presentation.theme = id;
        world.message = format!("theme: {} palette", id.name());
    }

    pub(crate) fn theme_command(
        &mut self,
        world: &mut crate::world::World,
        arg: &str,
    ) -> Option<strop_picker::Picker> {
        use strop_core::theme::ThemeId;
        use strop_picker::{Item, Payload, Picker};
        let arg = arg.trim();
        if arg.is_empty() {
            let items: Vec<Item> = ThemeId::ALL
                .into_iter()
                .map(|id| Item {
                    badge: None,
                    text: format!("{} — {}", id.label(), id.name()),
                    payload: Payload::ThemeChoice(id),
                    facts: Default::default(),
                })
                .collect();
            return Some(Picker::new(strop_picker::Kind::Theme, items, false));
        }
        match ThemeId::from_name(arg) {
            Some(id) => self.apply_theme(world, id),
            None => {
                world.message = format!("theme takes {} — not {arg:?}", ThemeId::choices());
            }
        }
        None
    }
}
