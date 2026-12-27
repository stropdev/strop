//! One bounded retained Search investigation, independent of its visible card.
use super::*;
use strop_core::worker::Outcome;
use strop_workspace::{Filesystem, ResourceLocation};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchScope {
    pub root: ResourceLocation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SearchStamp {
    pub session: WorkerId,
    pub dataset: u64,
    pub intent: u64,
}

pub(crate) struct SearchContext {
    pub scope: SearchScope,
    pub stamp: SearchStamp,
    pub origin: super::super::jumps::JumpRecord,
    pub refreshing: bool,
    pub refresh_requested: bool,
    pub policy: (bool, bool),
    restore: Option<RestoreView>,
}

impl SearchContext {
    pub(super) fn discard_view_restore(&mut self) {
        self.restore = None;
    }
    pub(super) fn begin_view_restore(&mut self) {
        if let Some(restore) = self.restore.as_mut() {
            restore.selected_item = None;
            restore.top_item = None;
        }
    }
}
struct RestoreView {
    selected: Option<HitWitness>,
    top: Option<HitWitness>,
    selected_item: Option<usize>,
    top_item: Option<usize>,
}
struct HitWitness {
    path: ResourceLocation,
    line: usize,
    column: usize,
    length: usize,
    text: std::sync::Arc<str>,
}
impl HitWitness {
    fn from_item(item: &Item) -> Option<Self> {
        let Payload::Grep {
            location: path,
            line,
            col,
            match_len,
            line_text,
        } = &item.payload
        else {
            return None;
        };
        Some(Self {
            path: path.clone(),
            line: *line,
            column: *col,
            length: *match_len,
            text: line_text.clone(),
        })
    }
    fn matches(&self, item: &Item) -> bool {
        matches!(&item.payload, Payload::Grep {location: path,line,col,match_len,line_text}
            if self.path == *path && self.line == *line && self.column == *col
                && self.length == *match_len && self.text == *line_text)
    }
}

impl Editor {
    pub(crate) fn search_scope(&self) -> Option<&SearchScope> {
        self.picker
            .as_ref()?
            .search
            .as_ref()
            .map(|context| &context.scope)
    }

    fn captured_picker_root(&self) -> Option<&ResourceLocation> {
        self.picker.as_ref().and_then(|glue| {
            glue.search
                .as_ref()
                .map(|context| &context.scope.root)
                .or(glue.file_root.as_ref())
        })
    }

    pub(crate) fn picker_path(&self, path: &std::path::Path) -> PathBuf {
        self.captured_picker_root()
            .map_or(&self.cwd, |root| &root.path)
            .join(path)
    }

    pub(crate) fn picker_file_target(
        &self,
        path: &std::path::Path,
    ) -> Result<crate::files::FileTarget, String> {
        let Some(root) = self.captured_picker_root() else {
            return Err("Files has no captured workspace scope".into());
        };
        if path
            .components()
            .any(|component| component == std::path::Component::ParentDir)
        {
            return Err("Files result escaped its captured namespace/root".into());
        }
        let path = if path.is_absolute() {
            if !path.starts_with(&root.path) {
                return Err("Files result escaped its captured namespace/root".into());
            }
            path.to_path_buf()
        } else {
            root.path.join(path)
        };
        crate::files::FileTarget::from_location(&ResourceLocation {
            filesystem: root.filesystem.clone(),
            path,
        })
        .map_err(|error| error.to_string())
    }

    pub(crate) fn search_stamp(&self, session: WorkerId) -> Option<SearchStamp> {
        self.picker
            .iter()
            .chain(self.retained_search.iter())
            .filter_map(|glue| glue.search.as_ref())
            .find(|context| context.stamp.session == session)
            .map(|context| context.stamp)
    }
    pub(super) fn open_search_hit(&mut self, payload: Payload, destination: OpenDestination) {
        let Payload::Grep {
            location,
            line,
            col,
            match_len,
            line_text,
        } = payload
        else {
            self.message = "Search result has no supported source witness".into();
            return;
        };
        let Some(scope) = self.search_scope() else {
            self.message = "Search has no captured workspace scope".into();
            return;
        };
        if location.filesystem != scope.root.filesystem
            || !location.path.starts_with(&scope.root.path)
        {
            self.message = "Search result escaped its captured namespace/root".into();
            return;
        }
        let target = match crate::files::FileTarget::from_location(&location) {
            Ok(target) => target,
            Err(error) => {
                self.message = error.to_string();
                return;
            }
        };
        let hit = ReplacementHit {
            line,
            col,
            match_len,
            text: line_text,
        };
        self.close_picker();
        self.request_target_in(
            target,
            super::super::io::OpenIntent::SearchHit(hit),
            destination,
        );
    }

    pub(super) fn new_search_context(
        &mut self,
        scope: SearchScope,
    ) -> Result<SearchContext, String> {
        let session = self
            .scheduler
            .ids
            .allocate()
            .map_err(|error| error.message)?;
        Ok(SearchContext {
            scope,
            stamp: SearchStamp {
                session,
                dataset: 0,
                intent: 0,
            },
            origin: self.jump_record(),
            refreshing: false,
            refresh_requested: false,
            policy: {
                let policy = modes::policy(Default::default());
                (policy.hidden, policy.respect_ignore)
            },
            restore: None,
        })
    }

    pub fn open_search(&mut self, replacement: bool) {
        let scope = self
            .picker
            .iter()
            .chain(self.retained_search.iter())
            .find_map(|glue| glue.search.as_ref().map(|context| context.scope.clone()))
            .unwrap_or_else(|| SearchScope {
                root: self.current_workspace_root(),
            });
        self.open_search_in(scope, replacement);
    }

    pub(crate) fn open_search_in(&mut self, scope: SearchScope, replacement: bool) {
        if !scope.root.path.is_absolute() {
            self.message = "Search requires an absolute workspace root".into();
            return;
        }
        if replacement && scope.root.filesystem != Filesystem::Local {
            self.message = "SSH Search is read-only; With and Review are unavailable".into();
            return;
        }
        self.cancel_open(CancelReason::Superseded);
        if let Some(glue) = self.picker.as_mut().filter(|glue| {
            glue.search
                .as_ref()
                .is_some_and(|context| context.scope == scope)
        }) {
            if replacement {
                glue.picker.replacement_visible = true;
                if !glue.picker.input.text().is_empty() {
                    glue.picker.field = strop_picker::Field::Replace;
                }
                glue.suggestions = None;
                glue.deferred = None;
            }
            return;
        }
        self.close_picker();
        let mut glue = match self.retained_search.take() {
            Some(mut glue)
                if glue
                    .search
                    .as_ref()
                    .is_some_and(|context| context.scope == scope) =>
            {
                if let Some(context) = glue.search.as_mut() {
                    context.origin = self.jump_record();
                    context.refresh_requested = true;
                }
                glue
            }
            old => {
                if let Some(old) = old {
                    self.retire_picker_model(old.picker);
                }
                let context = match self.new_search_context(scope) {
                    Ok(context) => context,
                    Err(error) => {
                        self.message = error;
                        return;
                    }
                };
                let mut glue =
                    PickerGlue::diagnostics(Picker::search(Vec::new(), false, replacement));
                glue.search = Some(context);
                glue
            }
        };
        if replacement {
            glue.picker.replacement_visible = true;
            glue.picker.field = if glue.picker.input.text().is_empty() {
                strop_picker::Field::Search
            } else {
                strop_picker::Field::Replace
            };
        }
        self.set_picker(glue);
        // Refresh has query ownership even when With retains keyboard focus.
        self.restart_search_query();
    }

    pub(super) fn retain_search(&mut self, mut glue: PickerGlue) {
        if let Some(context) = glue.search.as_mut() {
            if glue.picker.current().is_some() || context.restore.is_none() {
                context.restore = Some(RestoreView {
                    selected: glue.picker.current().and_then(HitWitness::from_item),
                    top: glue
                        .picker
                        .rows
                        .get(glue.picker.scroll_top)
                        .and_then(|row| glue.picker.items.get(row.item))
                        .and_then(HitWitness::from_item),
                    selected_item: None,
                    top_item: None,
                });
            }
        }
        glue.rank_pending = None;
        glue.rank_dirty = false;
        glue.rank_alive = false;
        glue.deferred = None;
        glue.suggestions = None;
        if let Some(old) = self.retained_search.replace(glue) {
            self.retire_picker_model(old.picker);
        }
    }

    pub(super) fn retire_picker_model(&mut self, picker: Picker) {
        self.retire_model(None, picker);
    }

    /// Hand `picker` to its ranking actor to reclaim off the event loop, under
    /// a ticket of its own that ends on the actor's `Stopped`. `actor` is the
    /// live actor of a closed picker; without one a reclaim actor is started.
    pub(super) fn retire_model(&mut self, actor: Option<PickerId>, picker: Picker) {
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        let id = actor.unwrap_or(PickerId(issued.id));
        self.picker_ranking.retiring.insert(id, issued.id);
        let start = self.scheduler.rank_starter();
        let port = self.scheduler.port().clone();
        let sent = std::sync::Arc::new(parking_lot::Mutex::new(None::<String>));
        let state = sent.clone();
        let job = crate::effect::EngineJob::new("picker.reclaim", &id, move |failure| {
            let error = match failure {
                Some(failure) => Some(failure.message),
                None => actor
                    .map_or_else(|| start(id), |_| Ok(()))
                    .and_then(|()| port.rank_retire(id, picker))
                    .err()
                    .map(|error| error.to_string()),
            };
            *state.lock() = error;
        })
        .key_only();
        self.launch_engine_job(issued.id, job);
        // A replay starts nothing and leaves the ticket for the recorded
        // `Stopped`; a launch that failed ends it here.
        let error = sent.lock().take();
        if let Some(error) = error {
            self.picker_ranking.retiring.remove(&id);
            self.message = format!("search retirement failed: {error}");
            self.end_engine_ticket(
                issued.id,
                &Outcome::<()>::failed(strop_core::worker::FailureKind::Protocol, error),
            );
        }
    }

    pub(super) fn search_intent_changed(&mut self) {
        let session = if let Some(glue) = self.picker.as_mut() {
            glue.deferred = None;
            let Some(context) = glue.search.as_mut() else {
                return;
            };
            let Some(next) = context.stamp.intent.checked_add(1) else {
                glue.picker.error = Some("search edit generation exhausted".into());
                return;
            };
            context.stamp.intent = next;
            context.stamp.session
        } else {
            return;
        };
        self.invalidate_search_review(session);
    }

    pub(super) fn toggle_search_replacement(&mut self) {
        if let Some(glue) = self
            .picker
            .as_mut()
            .filter(|glue| glue.picker.kind == Kind::Search)
        {
            if glue
                .search
                .as_ref()
                .is_some_and(|context| context.scope.root.filesystem != Filesystem::Local)
            {
                self.message = "SSH Search is read-only; With and Review are unavailable".into();
                return;
            }
            glue.picker.toggle_replacement();
            glue.deferred = None;
            glue.suggestions = None;
        }
    }

    pub(super) fn observe_search_items(&mut self, items: &[Item]) {
        let Some(glue) = self.picker.as_mut() else {
            return;
        };
        let Some(restore) = glue
            .search
            .as_mut()
            .and_then(|context| context.restore.as_mut())
        else {
            return;
        };
        let base = glue.picker.items.len();
        for (offset, item) in items.iter().enumerate() {
            if restore
                .selected
                .as_ref()
                .is_some_and(|wanted| wanted.matches(item))
            {
                restore.selected_item = Some(base + offset);
            }
            if restore
                .top
                .as_ref()
                .is_some_and(|wanted| wanted.matches(item))
            {
                restore.top_item = Some(base + offset);
            }
        }
    }

    pub(super) fn finish_search_refresh(&mut self) {
        let Some(glue) = self.picker.as_mut().filter(|glue| {
            glue.picker.kind == Kind::Search
                && !glue.picker.streaming
                && glue.active.is_none()
                && glue.rank_pending.is_none()
                && glue.picker.error.is_none()
        }) else {
            return;
        };
        let Some(context) = glue.search.as_mut().filter(|context| context.refreshing) else {
            return;
        };
        context.refreshing = false;
        let lost = glue.picker.finish_workset_refresh();
        let mut lost_selection = false;
        if let Some(restore) = context.restore.take() {
            let row_of = |item| glue.picker.rows.iter().position(|row| row.item == item);
            let selected = restore.selected_item.and_then(row_of);
            let top = restore.top_item.and_then(row_of);
            if let Some(row) = selected {
                glue.picker.select(row);
            } else {
                lost_selection = restore.selected.is_some();
            }
            if let Some(row) = top {
                glue.picker.scroll_top = row;
            }
        }
        if lost > 0 || lost_selection {
            glue.picker.warning = Some(format!(
                "refresh: {lost} workset decision(s) no longer matched{}",
                if lost_selection {
                    "; selected hit changed"
                } else {
                    ""
                }
            ));
        }
    }

    pub(crate) fn resume_search_after_review(&mut self, stamp: SearchStamp) {
        let Some(glue) = self.retained_search.as_ref().filter(|glue| {
            glue.search
                .as_ref()
                .is_some_and(|context| context.stamp.session == stamp.session)
        }) else {
            self.message = "the original Search investigation is no longer retained".into();
            return;
        };
        let Some(context) = glue.search.as_ref() else {
            return;
        };
        let scope = context.scope.clone();
        let origin = context.origin.clone();
        if self.docs.get(origin.document).is_some() {
            self.jump_to(origin);
        }
        self.open_search_in(scope, false);
    }
}
