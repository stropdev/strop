//! A successful Search landing owns a walk independent of the editable picker.
//! Share its catalog and row order, not a second list of paths and lines.
use super::{OpenDestination, Payload, PickerGlue, ReplacementHit, SearchScope};
use crate::editor::{feedback::Notice, io::OpenIntent, Editor, LastSearch};
use crate::files::FileTarget;
use std::sync::Arc;
use strop_paint::{EchoKind, KeyHint};
use strop_picker::{query::ContentPlan, Catalog, Row, Rows};

#[cfg(test)]
mod tests;

struct Hits {
    scope: SearchScope,
    items: Catalog,
    rows: Arc<Vec<Row>>,
    plan: Arc<ContentPlan>,
}

pub(crate) struct Walk {
    hits: Arc<Hits>,
    index: usize,
}

enum Reason {
    Accept(Option<LastSearch>),
    Step,
}

/// Lives alongside the foreground request, never on the wire. Replaying the
/// same acceptance reconstructs it before the recorded read completes.
pub(crate) struct Visit {
    walk: Walk,
    reason: Reason,
}

impl Walk {
    pub(super) fn accept(glue: &mut PickerGlue) -> Result<Visit, String> {
        let scope = glue
            .search
            .as_ref()
            .ok_or("Search has no captured workspace scope")?
            .scope
            .clone();
        let plan = glue
            .content_plan
            .clone()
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
        let picker = &mut glue.picker;
        let rows = match &mut picker.rows {
            Rows::Ranked(rows) => Arc::new(std::mem::take(rows)),
            Rows::Prepared(rows) => Arc::clone(rows),
        };
        picker.rows = Rows::Prepared(rows.clone());
        let hits = Arc::new(Hits {
            scope,
            items: picker.items.clone(),
            rows,
            plan,
        });
        Ok(Visit {
            walk: Walk {
                hits,
                index: picker.selected,
            },
            reason: Reason::Accept(search),
        })
    }

    pub(crate) fn step(editor: &mut Editor, forward: bool) {
        let Some(current) = &editor.changes.walk else {
            editor.quickfix_step(forward);
            return;
        };
        let next = if forward {
            current.index.checked_add(1)
        } else {
            current.index.checked_sub(1)
        };
        let Some(index) = next.filter(|&index| index < current.hits.rows.len()) else {
            editor.message = if forward { "last hit" } else { "first hit" }.into();
            return;
        };
        let walk = Walk {
            hits: current.hits.clone(),
            index,
        };
        Visit {
            walk,
            reason: Reason::Step,
        }
        .open(editor, OpenDestination::Current);
    }

    fn target(&self) -> Result<(FileTarget, ReplacementHit), String> {
        let item = self
            .hits
            .rows
            .get(self.index)
            .and_then(|row| self.hits.items.get(row.item));
        let Some(Payload::Grep {
            location,
            line,
            col,
            match_len,
            line_text,
        }) = item.map(|item| &item.payload)
        else {
            return Err("Search result has no supported source witness".into());
        };
        let root = &self.hits.scope.root;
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
            ReplacementHit {
                line: *line,
                col: *col,
                match_len: *match_len,
                text: line_text.clone(),
            },
        ))
    }
}

impl Visit {
    pub(super) fn open(self, editor: &mut Editor, destination: OpenDestination) {
        let (target, hit) = match self.walk.target() {
            Ok(target) => target,
            Err(message) => {
                editor.message = message;
                return;
            }
        };
        editor.close_picker();
        editor.request_with_visit(target, OpenIntent::SearchHit(hit), destination, Some(self));
    }

    /// A cold open must not evict the pristine scratch before this check.
    pub(crate) fn admits(&self, text: &ropey::Rope, hit: &ReplacementHit) -> bool {
        match self.reason {
            Reason::Accept(_) => super::checked_hit_range(text, hit).is_some(),
            Reason::Step => hit
                .line
                .checked_sub(1)
                .and_then(|line| text.get_line(line))
                .is_some_and(|line| line.len_bytes() != 0),
        }
    }

    /// Only walking tolerates a changed source. Never use this fallback for
    /// replacement, collection construction, or the initial picker jump.
    pub(crate) fn position(&self, text: &ropey::Rope, hit: &ReplacementHit) -> Option<usize> {
        if let Some(range) = super::checked_hit_range(text, hit) {
            return Some(range.start.get());
        }
        if !matches!(self.reason, Reason::Step) {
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
        let offset = self
            .walk
            .hits
            .plan
            .nearest_positive(body, hit.col.checked_sub(1)?)
            .unwrap_or(0);
        start.checked_add(offset)
    }

    pub(crate) fn publish(self, editor: &mut Editor) {
        let index = self.walk.index.saturating_add(1);
        let total = self.walk.hits.rows.len();
        editor.changes.walk = Some(self.walk);
        match self.reason {
            Reason::Accept(Some(search)) => editor.repeat.last_search = Some(search),
            Reason::Accept(None) => {
                editor.message = "n needs one search term; ]q walks the hits".into();
                return;
            }
            Reason::Step => {}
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
            second: None,
        });
    }
}
