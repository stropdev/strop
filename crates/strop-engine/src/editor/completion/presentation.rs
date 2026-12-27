//! Readonly presentation shared by terminal/headless/GUI consumers. Providers
//! prepare bounded data; painting never launches work or mutates ownership.
use super::model::{CompletionPayload, PreparedDocumentation};
use super::session::{Acceptance, Candidate, ProviderState, ResolveState, Session};
use crate::editor::Editor;
use strop_core::worker::Outcome;
use strop_lsp::completion::CompletionItemKind as Kind;

pub struct CompletionMenu<'a> {
    session: &'a Session,
    prefix: ropey::RopeSlice<'a>,
    pub(crate) displayed: ropey::RopeSlice<'a>,
}
pub struct CompletionRow<'a> {
    pub label: &'a str,
    pub kind: &'static str,
    pub source: &'static str,
    pub detail: &'a str,
    pub unsupported: Option<&'static str>,
}
pub struct CompletionDocumentation<'a> {
    pub text: &'a str,
    pub spans: &'a [strop_syntax::Span],
    pub truncated: bool,
}
#[derive(Clone, Copy)]
pub struct CompletionProviderStatus<'a> {
    pub source: &'static str,
    pub state: &'static str,
    pub explanation: &'a str,
}

impl CompletionRow<'_> {
    /// Protocol labels can include a call suffix, and a resolved detail can
    /// repeat the entire declaration. Show the name only once.
    pub(crate) fn signature(&self) -> (&str, &str) {
        if !matches!(self.kind, "method" | "function" | "constructor") {
            return (self.label, self.detail);
        }
        let (name, suffix) = self
            .label
            .find('(')
            .map_or((self.label, ""), |at| self.label.split_at(at));
        if let Some(at) = self.detail.find('(') {
            return (name, self.detail.split_at(at).1);
        }
        (
            name,
            if suffix.is_empty() {
                self.detail
            } else {
                suffix
            },
        )
    }
}

impl Editor {
    pub fn completion_menu(&self) -> Option<CompletionMenu<'_>> {
        let session = self.completion.session.as_ref()?;
        // An applied live preview is self-inflicted staleness (0059 §6.1):
        // the menu stays open and follows the previewed candidate's caret.
        let owns = session.preview.is_some()
            || session
                .query
                .context
                .still_owns(self, self.completion.settings_generation);
        if !owns
            || session.language().is_some_and(|language| {
                session.preview.is_none()
                    && !language
                        .owner
                        .owns(self, &session.query.context, language.origin.stamp)
            })
            || (!session.query.context.invocation.manual()
                && session.count() == 0
                && !session.trigger_pending())
        {
            return None;
        }
        let primary = session.query.context.primary()?;
        let source = self.docs.get(primary.source)?;
        let original = session
            .preview
            .as_ref()
            .map_or(source.buf().text(), |preview| &preview.original);
        let prefix = original.get_byte_slice(primary.start..primary.caret)?;
        let displayed = match &session.preview {
            None => prefix,
            Some(preview) => {
                let caret = self.head();
                let start = preview
                    .inverse
                    .iter()
                    .find(|edit| edit.range.end.get() == caret)
                    .map_or(caret, |edit| edit.range.start.get());
                let line = self.buf().line_start(self.buf().line_of(caret));
                self.buf().text().get_byte_slice(start.max(line)..caret)?
            }
        };
        Some(CompletionMenu {
            session,
            prefix,
            displayed,
        })
    }

    /// Bounded logical presentation for semantic UI and forensic observations.
    /// Metadata capture deliberately excludes labels, docs, edits and opaque data.
    pub(crate) fn completion_snapshot(&self, content: bool) -> serde_json::Value {
        use super::session::WorkerLifecycle;
        use serde_json::json;
        let session = self.completion.session.as_ref();
        let menu = self.completion_menu();
        let providers = session.map(|session| {
            [
                provider("lsp", &session.language),
                provider("buf", &session.words),
            ]
            .map(|provider| {
                json!({
                    "source": provider.source, "state": provider.state,
                    "explanation": content.then(|| bounded_label(provider.explanation)),
                })
            })
        });
        let work = session.and_then(|session| match &session.words {
            ProviderState::Settled(delivery) => match &delivery.payload {
                CompletionPayload::Words { work, .. } => Some(work),
                _ => None,
            },
            _ => None,
        });
        let visible = menu.as_ref().map(|menu| {
            let start = menu.selected().unwrap_or(0).saturating_sub(5);
            let rows = content.then(|| {
                (start..menu.len().min(start + 6))
                    .filter_map(|index| {
                        menu.row(index).map(|row| {
                            json!({
                                "index": index, "label": bounded_label(row.label),
                                "label_truncated": row.label.len() > 512,
                                "kind": row.kind, "source": row.source,
                                "detail": bounded_label(row.detail),
                                "detail_truncated": row.detail.len() > 512,
                                "unsupported": row.unsupported,
                            })
                        })
                    })
                    .collect::<Vec<_>>()
            });
            json!({
                "pane": menu.pane(), "anchor_byte": menu.anchor_byte(),
                "count": menu.len(), "selected": menu.selected(),
                "first_row": start, "rows": rows,
                "incomplete": menu.incomplete(), "limited": menu.limited(),
                "action": menu.action_status(),
                "documentation": content.then(|| menu.documentation().map(|docs| json!({
                    "text": docs.text, "spans": docs.spans, "truncated": docs.truncated,
                }))).flatten(),
            })
        });
        json!({
            "auto_popup": self.config.completion.auto_popup,
            "settings_generation": self.completion.settings_generation,
            "worker": match self.completion.worker {
                WorkerLifecycle::Idle => "idle",
                WorkerLifecycle::Failed(_) => "failed",
                WorkerLifecycle::Running { .. } => "running",
                WorkerLifecycle::Stopping { .. } => "retiring",
            },
            "query": session.map(|session| session.query.request),
            "source": session.and_then(|session| session.query.context.primary())
                .map(|primary| json!({"document": primary.source, "revision": primary.revision})),
            "invocation": session.map(|session| session.query.context.invocation),
            "providers": providers, "menu": visible,
            "publication": self.completion.metrics, "work": work,
        })
    }
}

impl<'a> CompletionMenu<'a> {
    pub(crate) fn anchor_byte(&self) -> usize {
        self.session
            .query
            .context
            .primary()
            .map_or(0, |target| target.view_start)
    }
    pub fn pane(&self) -> usize {
        self.session.query.context.scope.pane
    }
    pub fn prefix(&self) -> ropey::RopeSlice<'a> {
        self.prefix
    }
    pub fn len(&self) -> usize {
        self.session.count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn selected(&self) -> Option<usize> {
        self.session.selected().map(|(index, _)| index)
    }
    pub fn row(&self, index: usize) -> Option<CompletionRow<'a>> {
        let candidate = self.session.candidate(index)?;
        Some(match candidate {
            Candidate::Word(word) => CompletionRow {
                label: &word.text,
                kind: "word",
                source: "buf",
                detail: "",
                unsupported: None,
            },
            Candidate::Language { entry, .. } => {
                let item = entry.item.protocol();
                let resolved = self
                    .session
                    .selection
                    .owner()
                    .filter(|(key, _)| candidate.matches(key))
                    .and_then(|(key, _)| self.session.resolved_item(key))
                    .map(|item| item.protocol());
                let unsupported = super::acceptance::unsupported_item(&entry.item)
                    .or_else(|| {
                        resolved?
                            .command
                            .as_ref()
                            .map(|_| super::acceptance::UnsupportedItem::Command)
                    })
                    .map(|refusal| match refusal {
                        super::acceptance::UnsupportedItem::Snippet => "snippet unsupported",
                        super::acceptance::UnsupportedItem::WhitespaceMode => {
                            "whitespace adjustment unsupported"
                        }
                        super::acceptance::UnsupportedItem::Command => "server command unsupported",
                    });
                CompletionRow {
                    label: entry.item.label(),
                    kind: kind(item.kind),
                    source: "lsp",
                    detail: resolved
                        .and_then(|item| item.detail.as_deref())
                        .or(item.detail.as_deref())
                        .or_else(|| item.label_details.as_ref()?.detail.as_deref())
                        .unwrap_or(""),
                    unsupported,
                }
            }
        })
    }
    pub fn providers(&self) -> [CompletionProviderStatus<'a>; 2] {
        [
            provider("lsp", &self.session.language),
            provider("buf", &self.session.words),
        ]
    }
    pub fn incomplete(&self) -> bool {
        self.session
            .language()
            .is_some_and(|language| language.items.server_incomplete)
    }
    pub fn limited(&self) -> bool {
        self.session
            .language()
            .is_some_and(|language| language.items.client_truncated)
            || self.session.words().is_some_and(|words| {
                words.truncated || words.coverage == super::words::IndexCoverage::Limited
            })
    }
    pub(crate) fn previewing(&self) -> bool {
        self.session.preview.is_some()
    }
    pub(crate) fn action_status(&self) -> Option<&'static str> {
        match &self.session.acceptance {
            Acceptance::Resolving { .. } => return Some("resolving required edits"),
            Acceptance::Preparing { preview: true, .. } => {
                return Some("previewing completion edits")
            }
            Acceptance::Preparing { .. } => return Some("checking completion edits"),
            Acceptance::WaitingCapacity {
                candidate, work, ..
            } => {
                debug_assert!(
                    self.session
                        .selected()
                        .is_some_and(|(_, selected)| selected.matches(candidate))
                        && self.session.preparation == Some(*work)
                );
                return Some("waiting for edit preparation capacity");
            }
            Acceptance::Idle => {}
        }
        match &self.session.resolve {
            ResolveState::Pending(_) => Some("resolving selected item"),
            ResolveState::WaitingCapacity => Some("selected item: server busy"),
            ResolveState::Failed(reason) => Some(match reason {
                strop_lsp::RequestRefusal::Unsupported => "selected item cannot resolve",
                strop_lsp::RequestRefusal::Oversized => "selected item exceeds the resolve bound",
                _ => "selected item resolve unavailable",
            }),
            ResolveState::Complete(delivery) => match &delivery.payload {
                CompletionPayload::Resolved { reply, .. }
                    if matches!(reply.outcome, Outcome::Failed { .. }) =>
                {
                    Some("selected item resolve failed")
                }
                _ => None,
            },
            ResolveState::Idle => None,
        }
    }
    pub fn documentation(&self) -> Option<CompletionDocumentation<'a>> {
        let delivery = self.session.documentation.as_ref()?;
        let CompletionPayload::Documentation {
            outcome:
                Outcome::Success(PreparedDocumentation {
                    text,
                    spans,
                    truncated,
                }),
            ..
        } = &delivery.payload
        else {
            return None;
        };
        if text.is_empty() {
            return None;
        }
        Some(CompletionDocumentation {
            text,
            spans,
            truncated: *truncated,
        })
    }
}

fn provider<'a>(source: &'static str, provider: &'a ProviderState) -> CompletionProviderStatus<'a> {
    let (state, explanation) = match provider {
        ProviderState::Off => ("off", "not requested"),
        ProviderState::Pending => ("pending", "working"),
        ProviderState::WaitingCapacity => ("busy", "waiting for server capacity"),
        ProviderState::Initializing => ("pending", "language service starting"),
        ProviderState::Unavailable(reason) => ("unavailable", *reason),
        ProviderState::Failed(failure) => ("failed", failure.message.as_str()),
        ProviderState::Settled(delivery) => delivery.payload.provider_status(),
    };
    CompletionProviderStatus {
        source,
        state,
        explanation,
    }
}

fn bounded_label(text: &str) -> &str {
    &text[..text.floor_char_boundary(text.len().min(512))]
}

fn kind(kind: Option<Kind>) -> &'static str {
    match kind {
        Some(Kind::METHOD) => "method",
        Some(Kind::FUNCTION) => "function",
        Some(Kind::CONSTRUCTOR) => "constructor",
        Some(Kind::FIELD) => "field",
        Some(Kind::VARIABLE) => "variable",
        Some(Kind::CLASS) => "class",
        Some(Kind::INTERFACE) => "interface",
        Some(Kind::MODULE) => "module",
        Some(Kind::PROPERTY) => "property",
        Some(Kind::UNIT) => "unit",
        Some(Kind::VALUE) => "value",
        Some(Kind::ENUM) => "enum",
        Some(Kind::KEYWORD) => "keyword",
        Some(Kind::SNIPPET) => "snippet",
        Some(Kind::COLOR) => "color",
        Some(Kind::FILE) => "file",
        Some(Kind::REFERENCE) => "reference",
        Some(Kind::FOLDER) => "folder",
        Some(Kind::ENUM_MEMBER) => "enum",
        Some(Kind::CONSTANT) => "const",
        Some(Kind::STRUCT) => "struct",
        Some(Kind::EVENT) => "event",
        Some(Kind::OPERATOR) => "operator",
        Some(Kind::TYPE_PARAMETER) => "type",
        _ => "text",
    }
}
