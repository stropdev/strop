//! Synchronous incremental tree-sitter state for `< SYNC_SYNTAX_LIMIT` (2 MiB)
//! documents (`#1181`, RFC D2), stored in `AnalysisState` keyed by `DocumentId`
//! so `Document` stays pure and free of runtime parser state (`TAU-P001`).
//!
//! Keeps `syntax_tree(doc).revision() == doc.buf().revision()` immediately after
//! every `Editor::transact` (edits, undo, redo) so `strop-grammar` AST text
//! objects, structural indentation, and viewport highlighting never observe a
//! stale parse tree. Buffers at or above `SYNC_SYNTAX_LIMIT` switch cleanly to
//! `DisabledTooLarge` without blocking input→render.

use super::{AnalysisKey, FrameAnalysis};
use crate::editor::Editor;
use std::sync::Arc;
use strop_core::{
    id::{BufferRevision, DocumentId, LineIndex},
    Buffer, Change,
};
use strop_syntax::{
    languages::LanguageId, GuideFrame, HighlightError, Highlighter, IndentGuides, Queries, Span,
    SyntaxTree, SYNC_SYNTAX_LIMIT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum SyntaxMode {
    #[default]
    Active,
    DisabledTooLarge,
}

#[derive(Default)]
pub(super) struct SyncSyntax {
    highlighter: Option<Highlighter>,
    tree: Option<SyntaxTree>,
    mode: SyntaxMode,
}

impl SyncSyntax {
    pub(super) fn is_too_large(&self) -> bool {
        self.mode == SyntaxMode::DisabledTooLarge
    }

    pub(super) fn tree(
        &self,
        revision: BufferRevision,
        language: Option<LanguageId>,
    ) -> Option<&SyntaxTree> {
        if self.mode == SyntaxMode::DisabledTooLarge {
            return None;
        }
        let lang = language?;
        self.tree
            .as_ref()
            .filter(|t| t.revision() == revision && t.language() == lang)
    }

    pub(super) fn refresh(
        &mut self,
        buf: &Buffer,
        language: Option<LanguageId>,
        changes: &[Change],
        queries: &Queries,
    ) -> bool {
        if buf.len_bytes() >= SYNC_SYNTAX_LIMIT {
            let crossed = self.mode != SyntaxMode::DisabledTooLarge;
            self.highlighter = None;
            self.tree = None;
            self.mode = SyntaxMode::DisabledTooLarge;
            return crossed;
        }
        self.mode = SyntaxMode::Active;
        let Some(lang) = language else {
            self.highlighter = None;
            self.tree = None;
            return false;
        };
        let revision = buf.revision();
        let reuse = self
            .highlighter
            .as_ref()
            .is_some_and(|hl| hl.language() == lang);
        if !reuse {
            self.highlighter = Highlighter::for_language(lang, queries);
            self.tree = None;
        }
        let Some(hl) = self.highlighter.as_mut() else {
            self.tree = None;
            return false;
        };
        if reuse {
            for change in changes {
                hl.apply_edits(&[change.edit], change.revision);
            }
        }
        match hl.parse_sync(buf.text(), revision) {
            Ok(tree) => {
                self.tree = tree;
                debug_assert!(
                    self.tree
                        .as_ref()
                        .is_some_and(|t| t.revision() == revision && t.language() == lang),
                    "SYN-1: synchronous syntax tree must match document revision immediately after refresh"
                );
            }
            Err(HighlightError::Parse | HighlightError::Cancelled) => {
                self.tree = None;
            }
        }
        false
    }

    pub(super) fn highlight_viewport(
        &mut self,
        buf: &Buffer,
        language: Option<LanguageId>,
        first: usize,
        last: usize,
        queries: &Queries,
    ) -> Option<Vec<Span>> {
        if buf.len_bytes() >= SYNC_SYNTAX_LIMIT {
            self.highlighter = None;
            self.tree = None;
            self.mode = SyntaxMode::DisabledTooLarge;
            return None;
        }
        let lang = language?;
        let revision = buf.revision();
        if self.tree(revision, Some(lang)).is_none() {
            self.refresh(buf, Some(lang), &[], queries);
        }
        let hl = self.highlighter.as_mut()?;
        hl.highlight(buf.text(), revision, first, last).ok()
    }
}

/// Synchronously build and cache `FrameAnalysis` when `document` is under
/// `SYNC_SYNTAX_LIMIT`, has a detected syntax language, and has no active search
/// query. Runs identically during live recording and replay (pure CPU).
pub(super) fn try_sync_document_analysis(
    editor: &mut Editor,
    document: DocumentId,
    key: &AnalysisKey,
) -> Option<Arc<FrameAnalysis>> {
    if key.language.is_none() || key.search.is_some() {
        return None;
    }
    if editor.analysis.pending.contains_key(&key.target) {
        return None;
    }
    let len = editor.world.docs.get(document)?.buf().len_bytes();
    if len >= SYNC_SYNTAX_LIMIT {
        return None;
    }
    let spans = {
        let doc = editor.world.docs.get(document)?;
        let queries = &editor.analysis.queries;
        let entry = editor.analysis.sync_syntax.entry(document).or_default();
        entry.highlight_viewport(
            doc.buf(),
            doc.syntax_language(),
            key.first,
            key.last,
            queries,
        )?
    };
    let (guides, layouts) = {
        let doc = editor.world.docs.get(document)?;
        let buf = doc.buf();
        let rope = buf.text();
        let first_line = rope.byte_to_line(key.first.min(len));
        let last_line = rope
            .byte_to_line(key.last.min(len))
            .saturating_add(1)
            .min(rope.len_lines());
        let mut layouts = Vec::new();
        for line in first_line..last_line {
            if let Some(prepared) = buf.prepare_line_layout(LineIndex::new(line), key.tab, || false)
            {
                layouts.push(prepared);
            }
        }
        let guides = if key.guides {
            IndentGuides::build(rope, key.tab, || false)
                .map(|index| index.frame(first_line, last_line, key.left, key.right))
                .unwrap_or_default()
        } else {
            GuideFrame::default()
        };
        (guides, layouts)
    };
    if let Some(doc) = editor.world.docs.get_mut(document) {
        let _ = doc.meta().install_line_layouts(key.revision, &layouts);
    }
    let frame = Arc::new(FrameAnalysis {
        spans,
        guides,
        search: None,
        layouts,
        tree: None,
    });
    editor.analysis.remember(key.clone(), Some(frame.clone()));
    Some(frame)
}
