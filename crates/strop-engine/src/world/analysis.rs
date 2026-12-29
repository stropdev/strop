//! Pure background-analysis slot, layout cache, tree handle, and worker start
//! status (`#501`, RFC D3 `World`).

use std::collections::HashMap;
use std::sync::Arc;
use strop_core::{
    id::{BufferRevision, ByteOffset, DocumentId, LineIndex},
    layout::{LineLayoutIndex, PreparedLineLayout},
    Buffer,
};
use strop_syntax::languages::LanguageId;
use strop_syntax::{HighlightError, Highlighter, IndentGuides};

use crate::world::matching::AnalysisTarget;

pub(crate) enum Started<T> {
    /// A replay runs no job: the recorded events carry on.
    Replayed,
    Up(T),
    Failed(strop_core::worker::Failure),
}

/// Native workers retain long-line indexes across cursor and viewport requests.
/// Only immutable sparse checkpoints are published to the editor.
#[derive(Default)]
pub(crate) struct LayoutCache {
    owner: Option<(AnalysisTarget, BufferRevision, usize)>,
    lines: HashMap<LineIndex, Arc<LineLayoutIndex>>,
}

impl LayoutCache {
    pub(crate) fn prepare(
        &mut self,
        buffer: &Buffer,
        target: &AnalysisTarget,
        revision: BufferRevision,
        tab: usize,
        lines: impl IntoIterator<Item = LineIndex>,
        cancelled: impl Fn() -> bool,
    ) -> Option<Vec<PreparedLineLayout>> {
        let owner = (target.clone(), revision, tab);
        if self.owner.as_ref() != Some(&owner) {
            self.lines.clear();
            self.owner = Some(owner);
        }
        let mut result = Vec::new();
        for line in lines {
            if cancelled() {
                return None;
            }
            if let Some(index) = self.lines.get(&line) {
                result.push(PreparedLineLayout {
                    line,
                    index: index.clone(),
                });
            } else if let Some(prepared) = buffer.prepare_line_layout(line, tab, &cancelled) {
                if self.lines.len() == 256 {
                    self.lines.clear();
                }
                self.lines.insert(line, prepared.index.clone());
                result.push(prepared);
            }
        }
        (!cancelled()).then_some(result)
    }
}

pub(crate) struct Slot {
    pub(crate) highlighter: Option<Highlighter>,
    pub(crate) language: Option<LanguageId>,
    /// Structure for indentation when it reads another grammar than the
    /// display (a scratch indents as Rust and shows plain); same journal.
    pub(crate) indentation: Option<Highlighter>,
    pub(crate) guides: Option<(BufferRevision, usize, IndentGuides)>,
    pub(crate) layouts: LayoutCache,
}

/// The owner's trees, lent to a `SyntaxJob`.
pub(crate) struct Trees<'a> {
    pub(crate) slots: &'a mut HashMap<AnalysisTarget, Slot>,
    pub(crate) queries: &'a strop_syntax::Queries,
}

impl Trees<'_> {
    /// Indent contexts on the document's kept tree, reparsed incrementally
    /// up to `revision`.
    pub(crate) fn indentation_contexts(
        &mut self,
        document: DocumentId,
        language: LanguageId,
        rope: &ropey::Rope,
        revision: BufferRevision,
        positions: &[ByteOffset],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<strop_syntax::IndentContext>, HighlightError> {
        let slot = slot_for(
            self.slots,
            self.queries,
            &AnalysisTarget::Document(document),
            Some(language),
            false,
        );
        let highlighter = if slot.language == Some(language) {
            slot.highlighter.as_mut()
        } else {
            if slot
                .indentation
                .as_ref()
                .is_none_or(|highlighter| highlighter.language() != language)
            {
                slot.indentation = Highlighter::for_language(language, self.queries);
            }
            slot.indentation.as_mut()
        };
        highlighter
            .ok_or(HighlightError::Parse)?
            .indentation_contexts(rope, revision, positions, cancelled)
    }
}

/// The target's parser slot, created on first use and rebound when the
/// display's syntax identity changes. Guides/layouts survive a rebind: they
/// key on revision, not on the language. An indentation lookup creates the
/// slot but never rebinds the display's parser (`display: false`).
pub(crate) fn slot_for<'a>(
    slots: &'a mut HashMap<AnalysisTarget, Slot>,
    queries: &strop_syntax::Queries,
    target: &AnalysisTarget,
    language: Option<LanguageId>,
    display: bool,
) -> &'a mut Slot {
    let slot = slots.entry(target.clone()).or_insert_with(|| Slot {
        highlighter: language.and_then(|language| Highlighter::for_language(language, queries)),
        language,
        indentation: None,
        guides: None,
        layouts: LayoutCache::default(),
    });
    if display && slot.language != language {
        slot.highlighter =
            language.and_then(|language| Highlighter::for_language(language, queries));
        slot.language = language;
    }
    slot
}
