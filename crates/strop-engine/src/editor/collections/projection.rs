//! Source-to-view rendering and incremental projection updates.
use super::{Collection, CollectionRow, CollectionRowInfo, Document, Editor};
use strop_core::id::{Arena, DocumentId, DocumentKind};

/// The canonical rendering (0049 §6, worded by 0097 §3.4, drawn by 0100):
/// a title row saying what was collected and how much, then ONE BLOCK PER
/// FILE — an empty row, a heading row holding the path, and the excerpt
/// bodies with an "N lines not shown" row between disjoint spans. The
/// buffer holds words only; the rule, the hit count, the marks and the
/// `⋮` are drawn by the renderer. Row roles are recorded in
/// `collection.rows` for the renderer. Each excerpt's `view_line` is the
/// heading or gap row before its body.
pub(super) fn render(
    docs: &Arena<DocumentKind, Document>,
    cwd: &std::path::Path,
    collection: &mut Collection,
) -> String {
    let files = collection
        .excerpts
        .iter()
        .enumerate()
        .filter(|(index, excerpt)| {
            *index == 0 || collection.excerpts[index - 1].source != excerpt.source
        })
        .count();
    let mut hits = 0;
    for excerpt in &collection.excerpts {
        if let Some(source) = docs.get(excerpt.source) {
            hits += super::quickfix::excerpt_hits(excerpt, source.buf()).len();
        }
    }
    let left_out = match collection.skipped {
        0 => String::new(),
        skipped => format!(" · {} left out", super::counted(skipped, "hit")),
    };
    let mut text = format!(
        "{} — {}{left_out}\n",
        collection.title,
        super::hits_in_files(hits, files)
    );
    let mut rows = vec![CollectionRow::Title];
    let mut line = 1;
    let mut at = 0;
    while at < collection.excerpts.len() {
        let source = collection.excerpts[at].source;
        let mut block_end = at;
        while block_end + 1 < collection.excerpts.len()
            && collection.excerpts[block_end + 1].source == source
        {
            block_end += 1;
        }
        // A closed source has no text to show or write back to: its
        // excerpts leave with it, never with stale view ranges.
        let Some(doc) = docs.get(source) else {
            collection.excerpts.drain(at..=block_end);
            continue;
        };
        text.push('\n');
        rows.push(CollectionRow::Blank);
        text.push_str(&doc.label(cwd));
        text.push('\n');
        rows.push(CollectionRow::Heading(at));
        line += 2;
        for i in at..=block_end {
            if i > at {
                let prev = &collection.excerpts[i - 1];
                let here = &collection.excerpts[i];
                let gap_lines = doc
                    .buf()
                    .line_of(here.start)
                    .saturating_sub(doc.buf().line_of(prev.end));
                text.push_str(&format!(
                    "{} not shown\n",
                    super::counted(gap_lines, "line")
                ));
                rows.push(CollectionRow::Gap);
                line += 1;
            }
            let start = collection.excerpts[i].start;
            let end = collection.excerpts[i].end;
            let body = doc.buf().text().byte_slice(start..end).to_string();
            let excerpt = &mut collection.excerpts[i];
            excerpt.view_line = line - 1; // the chrome row before the body
            excerpt.view_start = text.len();
            // An emptied excerpt shows no rows; an unterminated last line
            // gets the terminator its source lacks.
            excerpt.view_lines = body.lines().count();
            text.push_str(&body);
            if !body.is_empty() && !body.ends_with('\n') {
                text.push('\n');
            }
            excerpt.view_end = text.len();
            for _ in 0..excerpt.view_lines {
                rows.push(CollectionRow::Body);
            }
            line += excerpt.view_lines;
        }
        at = block_end + 1;
    }
    collection.rows = rows;
    text
}

impl Editor {
    /// Re-render an unchanged excerpt list (for example, renamed file headings).
    pub(crate) fn collection_render_view(&mut self, id: DocumentId) {
        let previous = self.capture_rebuild_positions(id, None);
        self.rebuild_collection_sources(id, previous);
    }

    /// Drop a closing file's excerpts while every pane and navigation origin
    /// still addresses the old view (before close rebinds panes or jumps).
    pub(crate) fn remove_collection_source(&mut self, source: DocumentId) {
        let affected: Vec<_> = self
            .collect
            .collections
            .iter()
            .filter(|(_, c)| c.excerpts.iter().any(|e| e.source == source))
            .map(|(id, _)| *id)
            .collect();
        for id in affected {
            let previous = self.capture_rebuild_positions(id, None);
            if let Some(collection) = self.collect.collections.get_mut(&id) {
                collection.excerpts.retain(|e| e.source != source);
            }
            self.rebuild_collection_sources(id, previous);
        }
    }
}

impl Editor {
    /// Per-row source facts for the renderer (0049 §6): the row's role,
    /// and for body rows the source document + this row's source byte
    /// span + the query hits inside it (source bytes) + whether the
    /// caret sits in this block.
    pub(crate) fn collection_row_info(
        &self,
        doc: strop_core::id::DocumentId,
        line: usize,
    ) -> Option<CollectionRowInfo> {
        let collection = self.collect.collections.get(&doc)?;
        let kind = *collection.rows.get(line)?;
        let caret_line = if doc == self.current() {
            self.buf().line_of(self.head())
        } else {
            usize::MAX
        };
        let mut info = CollectionRowInfo {
            kind,
            source: None,
            source_matches: Vec::new(),
            block_active: false,
            hits: 0,
            source_dirty: false,
            source_readonly: false,
        };
        if let CollectionRow::Heading(first) = kind {
            let source = collection.excerpts.get(first).map(|excerpt| excerpt.source);
            if let Some(doc) = source.and_then(|source| self.world.docs.get(source)) {
                info.hits = collection.excerpts[first..]
                    .iter()
                    .take_while(|excerpt| Some(excerpt.source) == source)
                    .map(|excerpt| super::quickfix::excerpt_hits(excerpt, doc.buf()).len())
                    .sum();
            }
        }
        let index = collection
            .excerpts
            .partition_point(|excerpt| excerpt.view_line <= line);
        if let Some(excerpt) = index
            .checked_sub(1)
            .and_then(|index| collection.excerpts.get(index))
        {
            if let Some(source) = self.world.docs.get(excerpt.source) {
                info.source_dirty = source.buf().is_dirty();
                info.source_readonly = source.buf().readonly;
            }
            let active_index = collection
                .excerpts
                .partition_point(|excerpt| excerpt.view_line <= caret_line);
            info.block_active = caret_line != usize::MAX
                && active_index
                    .checked_sub(1)
                    .and_then(|index| collection.excerpts.get(index))
                    .is_some_and(|active| active.source == excerpt.source);
            if kind == CollectionRow::Body
                && line > excerpt.view_line
                && line <= excerpt.view_line + excerpt.view_lines
            {
                let source = self.world.docs.get(excerpt.source)?;
                let source_line =
                    source.buf().line_of(excerpt.start) + line - excerpt.view_line - 1;
                let start = source.buf().line_start(source_line);
                let end = source.buf().line_end(source_line);
                info.source = Some((excerpt.source, start, end));
                let first = excerpt
                    .matches
                    .partition_point(|(offset, length)| offset.saturating_add(*length) <= start);
                info.source_matches = excerpt.matches[first..]
                    .iter()
                    .copied()
                    .take_while(|(offset, _)| *offset < end)
                    .map(|(offset, length)| {
                        (
                            offset.max(start),
                            offset.saturating_add(length).min(end) - offset.max(start),
                        )
                    })
                    .collect();
            }
        }
        Some(info)
    }

    #[cfg(any(test, feature = "test-support"))]
    /// A collection view row's role (0049 §6) for the renderer —
    /// structure as data, never text parsing.
    pub fn collection_row_kind(
        &self,
        doc: strop_core::id::DocumentId,
        line: usize,
    ) -> Option<CollectionRow> {
        self.collect.collections.get(&doc)?.rows.get(line).copied()
    }

    /// The SOURCE line number for a collection view row (0049 §6):
    /// Some(Some(n)) for body rows, Some(None) for chrome (title,
    /// headers — the gutter stays blank there), None for ordinary
    /// buffers.
    pub(crate) fn collection_source_lineno(
        &self,
        doc: strop_core::id::DocumentId,
        line: usize,
    ) -> Option<Option<usize>> {
        let collection = self.collect.collections.get(&doc)?;
        let index = collection
            .excerpts
            .partition_point(|excerpt| excerpt.view_line < line);
        if let Some(excerpt) = index
            .checked_sub(1)
            .and_then(|index| collection.excerpts.get(index))
        {
            if line <= excerpt.view_line + excerpt.view_lines {
                let source = self.world.docs.get(excerpt.source)?;
                return Some(Some(
                    source.buf().line_of(excerpt.start) + line - excerpt.view_line,
                ));
            }
        }
        Some(None) // title row
    }

    /// What a collection was made from (`search token`): the subject at
    /// the start of its title row.
    pub(crate) fn collection_title(&self, doc: DocumentId) -> Option<&str> {
        self.collect
            .collections
            .get(&doc)
            .map(|collection| collection.title.as_str())
    }

    /// The largest source line number a collection's gutter shows (its
    /// width follows the files' numbers, not the view's row count).
    pub(crate) fn collection_largest_source_line(&self, doc: DocumentId) -> Option<usize> {
        let collection = self.collect.collections.get(&doc)?;
        let mut largest = 1;
        for excerpt in &collection.excerpts {
            if let Some(source) = self.world.docs.get(excerpt.source) {
                let last = source.buf().line_of(excerpt.start) + excerpt.view_lines;
                largest = largest.max(last);
            }
        }
        Some(largest)
    }

    pub(crate) fn collection_unsaved(&self, document: DocumentId) -> bool {
        self.collect
            .collections
            .get(&document)
            .is_some_and(|collection| {
                collection.excerpts.iter().any(|excerpt| {
                    self.world
                        .docs
                        .get(excerpt.source)
                        .is_some_and(|source| source.buf().is_dirty())
                })
            })
    }

    /// Map a real buffer byte to its authoritative source; chrome has no source byte.
    pub(crate) fn source_position(
        &self,
        document: DocumentId,
        byte: usize,
    ) -> Option<(DocumentId, usize)> {
        let view = self.world.docs.get(document)?;
        let Some(collection) = self.collect.collections.get(&document) else {
            return Some((
                document,
                view.buf().clamp_boundary(byte.min(view.buf().len_bytes())),
            ));
        };
        let after = collection
            .excerpts
            .partition_point(|excerpt| excerpt.view_start <= byte);
        let excerpt = collection.excerpts.get(after.checked_sub(1)?)?;
        if byte >= excerpt.view_end {
            return None;
        }
        let source = self.world.docs.get(excerpt.source)?;
        let offset = (excerpt.start + byte - excerpt.view_start).min(excerpt.end);
        Some((
            excerpt.source,
            source
                .buf()
                .clamp_boundary(offset.min(source.buf().len_bytes())),
        ))
    }
}
