//! The query field's last parse, and everything derived from it: they are
//! replaced together, so the card never describes two different queries.

use std::sync::Arc;

use strop_picker::query::{
    ContentPlan, HighlightSpan, QueryDiagnostic, QueryState, Role, SearchQuery,
};

#[derive(Default)]
pub(crate) struct FieldQuery {
    parsed: Option<Arc<SearchQuery>>,
    /// One polarity decision for With and for the search register.
    content_plan: Option<Arc<ContentPlan>>,
    highlights: Vec<HighlightSpan>,
    /// The row under the field: what this search does differently from
    /// the default, in words; empty when nothing (0088 rule 4).
    status_row: String,
}

impl FieldQuery {
    /// Take a new parse. Only a content search compiles a plan.
    pub(crate) fn set(&mut self, query: Arc<SearchQuery>, content: bool, status_row: String) {
        self.content_plan = content
            .then(|| ContentPlan::compile(&query).ok().flatten())
            .flatten()
            .map(Arc::new);
        self.highlights = query.highlights.clone();
        self.status_row = status_row;
        self.parsed = Some(query);
    }

    /// The parse, made now from `input` if the field was never evaluated.
    pub(crate) fn parsed_or_insert_with(
        &mut self,
        parse: impl FnOnce() -> SearchQuery,
    ) -> &SearchQuery {
        self.parsed.get_or_insert_with(|| Arc::new(parse()))
    }

    pub(crate) fn parsed(&self) -> Option<&Arc<SearchQuery>> {
        self.parsed.as_ref()
    }

    pub(crate) fn content_plan(&self) -> Option<&Arc<ContentPlan>> {
        self.content_plan.as_ref()
    }

    /// The one term With may replace.
    pub(crate) fn single_target(&self) -> Option<&regex::Regex> {
        self.content_plan.as_ref()?.single_target()
    }

    /// The field holds a query that is not Ready: its first diagnostic
    /// is on the card and the list stays as it was (0109 decision 3).
    pub(crate) fn diagnosed(&self) -> bool {
        self.parsed
            .as_ref()
            .is_some_and(|query| query.state != QueryState::Ready)
    }

    pub(crate) fn highlights(&self) -> &[HighlightSpan] {
        &self.highlights
    }

    pub(crate) fn status_row(&self) -> &str {
        &self.status_row
    }

    /// Paint `range` of the field as the source of an error.
    fn mark_error(&mut self, range: std::ops::Range<usize>) {
        self.highlights.push(HighlightSpan {
            range,
            role: Role::Error,
        });
    }

    /// The ranking pass refused the query: its content is at fault.
    pub(crate) fn mark_content_error(&mut self) {
        if let Some(query) = &self.parsed {
            self.mark_error(query.content_range());
        }
    }

    /// A source refused what `sent` asked for; mark the same term in the
    /// field as it reads now.
    pub(crate) fn mark_source_error(
        &mut self,
        sent: Option<&SearchQuery>,
        diagnostic: &QueryDiagnostic,
    ) {
        let range = match (&self.parsed, sent) {
            (Some(current), Some(sent)) => current.diagnostic_range_from(sent, diagnostic),
            _ => diagnostic.range.clone(),
        };
        self.mark_error(range);
    }
}
