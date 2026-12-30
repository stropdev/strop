//! A successful landing owns a walk independent of the editable picker.
//! Share its catalog and row order, not a second list of paths and lines.
use super::{Kind, OpenDestination, Payload, PickerGlue, ReplacementHit, SearchScope};
use crate::editor::{Editor, LastSearch};
use crate::files::FileTarget;
use crate::reducers::files::io::OpenIntent;
use crate::reducers::lsp::Binding;
use crate::view::{EchoKind, KeyHint};
use crate::world::status::Notice;
use std::sync::Arc;
use strop_core::workspace::ResourceLocation;
use strop_lsp::{LocKind, ReplyContext, RequestKind};
use strop_picker::{query::ContentPlan, Catalog, Row, Rows};

#[cfg(test)]
mod tests;

enum Source {
    Search {
        scope: SearchScope,
        plan: Arc<ContentPlan>,
    },
    References {
        context: ReplyContext,
        root: ResourceLocation,
    },
    Diagnostics,
}

struct Hits {
    source: Source,
    items: Catalog,
    rows: Arc<Vec<Row>>,
}

#[derive(Clone)]
pub(crate) struct Walk {
    hits: Arc<Hits>,
    index: usize,
}

enum Reason {
    Search(Option<LastSearch>),
    Location,
    Step { forward: bool },
}

/// Lives alongside the foreground request, never on the wire. Replaying the
/// same acceptance reconstructs it before the recorded read completes.
pub(crate) struct Visit {
    walk: Walk,
    reason: Reason,
}

impl Walk {
    pub(super) fn accept(
        glue: &mut PickerGlue,
        bindings: &std::collections::HashMap<strop_core::id::DocumentId, Binding>,
    ) -> Result<Option<Visit>, String> {
        let (source, reason) = match glue.picker.kind {
            Kind::Search => Self::search(glue)?,
            Kind::Diagnostics => (Source::Diagnostics, Reason::Location),
            Kind::Locations => {
                let Some(context) = glue
                    .lsp_context
                    .filter(|context| context.kind == RequestKind::Locations(LocKind::References))
                else {
                    return Ok(None);
                };
                let binding = bindings
                    .get(&context.stamp.document)
                    .ok_or("references changed — reopen the list")?;
                let root = ResourceLocation {
                    filesystem: binding.target.clone(),
                    path: binding.root.clone(),
                };
                (Source::References { context, root }, Reason::Location)
            }
            Kind::Files
            | Kind::Buffers
            | Kind::Symbols
            | Kind::WorkspaceSymbols
            | Kind::Jumps
            | Kind::RemoteHosts
            | Kind::RemoteAddress
            | Kind::Actions
            | Kind::TabSize
            | Kind::Theme
            | Kind::Branches => return Ok(None),
        };
        let picker = &mut glue.picker;
        let rows = match &mut picker.rows {
            Rows::Ranked(rows) => Arc::new(std::mem::take(rows)),
            Rows::Prepared(rows) => Arc::clone(rows),
        };
        picker.rows = Rows::Prepared(rows.clone());
        let hits = Arc::new(Hits {
            source,
            items: picker.items.clone(),
            rows,
        });
        Ok(Some(Visit {
            walk: Walk {
                hits,
                index: picker.selected,
            },
            reason,
        }))
    }

    fn search(glue: &PickerGlue) -> Result<(Source, Reason), String> {
        let scope = glue
            .search
            .as_ref()
            .ok_or("Search has no captured workspace scope")?
            .scope
            .clone();
        let plan = glue
            .field_query
            .content_plan()
            .cloned()
            .ok_or("Search has no active expression")?;
        let search = plan
            .continuing_term()
            .map(|term| {
                strop_grammar::compile_project(term.source, term.pattern, term.case_insensitive)
                    .map(|query| LastSearch {
                        query,
                        backward: false,
                    })
                    .map_err(|error| error.to_string())
            })
            .transpose()?;
        Ok((Source::Search { scope, plan }, Reason::Search(search)))
    }

    pub(crate) fn step(&self, forward: bool) -> Visit {
        Visit {
            walk: self.clone(),
            reason: Reason::Step { forward },
        }
    }

    fn search_target(
        payload: &Payload,
        root: &ResourceLocation,
    ) -> Result<(FileTarget, OpenIntent), String> {
        let Payload::Grep {
            location,
            line,
            col,
            match_len,
            line_text,
        } = payload
        else {
            return Err("Search result has no supported source witness".into());
        };
        if location.filesystem != root.filesystem
            || !location.path.starts_with(&root.path)
            || location
                .path
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            return Err("Search result escaped its captured namespace/root".into());
        }
        let target = FileTarget::from_location(location).map_err(|error| error.to_string())?;
        Ok((
            target,
            OpenIntent::SearchHit(ReplacementHit {
                line: *line,
                col: *col,
                match_len: *match_len,
                text: line_text.clone(),
            }),
        ))
    }
}

impl Visit {
    /// Only a step in a frozen location list may pass over a stale place.
    pub(crate) fn can_skip(&self) -> bool {
        matches!(self.reason, Reason::Step { .. })
            && !matches!(self.walk.hits.source, Source::Search { .. })
    }

    pub(crate) fn reference_step_root(&self) -> Option<&std::path::Path> {
        match (&self.walk.hits.source, &self.reason) {
            (Source::References { root, .. }, Reason::Step { .. }) => Some(&root.path),
            _ => None,
        }
    }

    fn advance(&mut self, editor: &mut Editor) -> bool {
        let Reason::Step { forward } = self.reason else {
            return false;
        };
        let next = if forward {
            self.walk.index.checked_add(1)
        } else {
            self.walk.index.checked_sub(1)
        };
        let Some(index) = next.filter(|&index| index < self.walk.hits.rows.len()) else {
            editor.world.message = if forward { "last hit" } else { "first hit" }.into();
            return false;
        };
        self.walk.index = index;
        true
    }

    pub(crate) fn next(mut self, editor: &mut Editor) {
        if self.advance(editor) {
            self.open(editor, OpenDestination::Current);
        }
    }

    fn target(&self, editor: &Editor) -> Result<(FileTarget, OpenIntent), String> {
        let hits = &self.walk.hits;
        let payload = hits
            .rows
            .get(self.walk.index)
            .and_then(|row| hits.items.get(row.item))
            .map(|item| &item.payload)
            .ok_or("result no longer available")?;
        let context = match &hits.source {
            Source::Search { scope, .. } => return Walk::search_target(payload, &scope.root),
            Source::References { context, .. } => Some(*context),
            Source::Diagnostics => None,
        };
        let (location, intent) = super::accept::location(payload, context)?;
        if let Source::References { root, .. } = &hits.source {
            if location.filesystem != root.filesystem {
                return Err("reference changed filesystem".into());
            }
        }
        let target = editor.navigation_target(location)?;
        if editor
            .existing_target(&target)
            .is_some_and(|id| !self.admits(editor.doc(id), &intent))
        {
            return Err("location changed — reopen the list".into());
        }
        Ok((target, intent))
    }

    pub(super) fn open(mut self, editor: &mut Editor, destination: OpenDestination) {
        if matches!(self.reason, Reason::Location) {
            editor.close_picker();
            if let Source::References { context, .. } = &self.walk.hits.source {
                if !editor.lsp_context_fresh(context) {
                    editor.world.message = "references changed — reopen the list".into();
                    return;
                }
            }
        }
        // A run of stale rows in live buffers must not recurse. A cold
        // target resumes on delivery, under the same foreground owner.
        let (target, intent) = loop {
            match self.target(editor) {
                Ok(target) => break target,
                Err(_) if self.can_skip() => {
                    if !self.advance(editor) {
                        return;
                    }
                }
                Err(message) => {
                    editor.world.message = message;
                    return;
                }
            }
        };
        if matches!(self.reason, Reason::Search(_)) {
            editor.close_picker();
        }
        editor.request_with_visit(target, intent, destination, Some(self));
    }

    /// Neither Vim's phantom line after a final LF nor a column in the
    /// middle of a character is a substitute for the selected place.
    pub(crate) fn admits(&self, doc: &crate::editor::Document, intent: &OpenIntent) -> bool {
        let (position, encoding) = match intent {
            OpenIntent::SearchHit(hit) => {
                return match self.reason {
                    Reason::Search(_) => super::checked_hit_range(doc.buf().text(), hit).is_some(),
                    Reason::Step { .. } => hit
                        .line
                        .checked_sub(1)
                        .and_then(|line| doc.buf().text().get_line(line))
                        .is_some_and(|line| line.len_bytes() != 0),
                    Reason::Location => false,
                }
            }
            OpenIntent::Grep { line, column } => (
                strop_lsp::ServerPosition {
                    line: *line,
                    column: strop_lsp::ServerColumn::new(column.get()),
                },
                strop_lsp::PositionEncoding::Utf8,
            ),
            OpenIntent::LspLocation { context, position } => (*position, context.encoding),
            OpenIntent::Switch { .. }
            | OpenIntent::Split { .. }
            | OpenIntent::Tab
            | OpenIntent::AtLine { .. }
            | OpenIntent::Refresh
            | OpenIntent::Browse
            | OpenIntent::DirectoryParent { .. }
            | OpenIntent::RemoteDestination
            | OpenIntent::Symbol { .. }
            | OpenIntent::Jump(_)
            | OpenIntent::CollectionSource { .. } => return false,
        };
        doc.directory_metadata_ref().is_none()
            && position.line.get() <= doc.buf().last_content_line()
            && strop_lsp::checked_byte_offset(doc.buf().text(), position, encoding).is_ok()
    }

    /// Only walking tolerates a changed source. Never use this fallback for
    /// replacement, collection construction, or the initial picker jump.
    pub(crate) fn position(&self, text: &ropey::Rope, hit: &ReplacementHit) -> Option<usize> {
        if let Some(range) = super::checked_hit_range(text, hit) {
            return Some(range.start.get());
        }
        let Source::Search { plan, .. } = &self.walk.hits.source else {
            return None;
        };
        if !matches!(self.reason, Reason::Step { .. }) {
            return None;
        }
        let line = hit.line.checked_sub(1)?;
        let slice = text.get_line(line)?;
        let start = text.line_to_byte(line);
        if start == text.len_bytes() {
            return None;
        }
        let body = std::borrow::Cow::<str>::from(slice);
        let body = body.strip_suffix('\n').unwrap_or(&body);
        let offset = plan
            .nearest_positive(body, hit.col.checked_sub(1)?)
            .unwrap_or(0);
        start.checked_add(offset)
    }

    pub(crate) fn set_walk_list(self, editor: &mut Editor) {
        let index = self.walk.index.saturating_add(1);
        let total = self.walk.hits.rows.len();
        editor.collect.changes.walk = Some(self.walk);
        match self.reason {
            Reason::Search(Some(search)) => editor.editing.repeat.last_search = Some(search),
            Reason::Search(None) => {
                editor.world.message = "n needs one search term; ]q walks the hits".into();
                return;
            }
            Reason::Location | Reason::Step { .. } => {}
        }
        editor.say(Notice {
            kind: EchoKind::Message,
            text: format!("hit {index} of {total}"),
            hints: vec![KeyHint {
                keys: "]q",
                label: "next".into(),
                short: None,
                rank: 0,
            }],
            right: None,
            second: matches!(
                editor.buf().readonly_reason,
                Some(strop_core::ReadonlyReason::OutsideWorkspace)
            )
            .then(|| Editor::OUTSIDE_WORKSPACE.into()),
        });
    }
}
