//! Compiled queries, shared per language (0111 decision 3). Compiling a
//! highlight query costs tens of milliseconds; every injected block of a
//! language used to pay it again. A query is immutable once compiled and
//! tree-sitter marks it `Send + Sync`, so each language compiles at most
//! once per cache and every highlighter — host or injected, on any
//! thread — shares the same copy. Highlighters own only their parser and
//! tree.
use crate::languages::{self, LanguageId};
use crate::spans::{CaptureStyle, Emphasis};
use crate::Class;
use std::sync::{Arc, Mutex, PoisonError};
use tree_sitter::{Language, Query};

pub(crate) struct Compiled {
    pub language: Language,
    pub highlights: Query,
    /// Capture index → class, resolved once.
    pub classes: Vec<CaptureStyle>,
    /// Injection patterns scoped to the requested window.
    pub windowed: Option<Query>,
    /// `injection.combined` patterns. A combined injection is one parse
    /// over all of its ranges in the document, so these patterns run over
    /// the whole tree: a closing tag keeps its colour when its opener is
    /// off-screen (0111 decision 4).
    pub combined: Option<Query>,
    /// Structural text-object query (`@function.{outer,inner}`,
    /// `@class.{outer,inner}`, `@parameter.{outer,inner}`, `@comment.outer`).
    pub textobjects: Option<Query>,
}

/// The compiled-query cache, one slot per registry entry, filled on first
/// use. A value, not a process global: the session owns one and hands it to
/// every highlighter it builds, on any thread; clones share the slots. A
/// grammar whose query fails to compile stays `None` for the cache's life:
/// the failure is as deterministic as the vendored query text.
/// One language's slot: empty until first use, then the compiled queries
/// (`None` when the grammar's query does not compile).
type Slot = Mutex<Option<Option<Arc<Compiled>>>>;

#[derive(Clone)]
pub struct Queries {
    table: Arc<[Slot]>,
}

impl Queries {
    pub fn new() -> Self {
        Self {
            table: (0..languages::count()).map(|_| Mutex::new(None)).collect(),
        }
    }

    #[cfg(test)]
    pub(crate) fn shared_for_tests() -> &'static Self {
        static SHARED: std::sync::OnceLock<Queries> = std::sync::OnceLock::new();
        SHARED.get_or_init(Queries::new)
    }

    pub(crate) fn compiled(&self, id: LanguageId) -> Option<Arc<Compiled>> {
        let mut slot = self
            .table
            .get(languages::index(id))?
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        slot.get_or_insert_with(|| compile(id).map(Arc::new))
            .clone()
    }
}

impl Default for Queries {
    fn default() -> Self {
        Self::new()
    }
}

fn compile(id: LanguageId) -> Option<Compiled> {
    let spec = id.spec()?;
    // The Lean grammar supplies a constant rather than a vendored file,
    // so only this query needs to be joined at cache fill instead of by concat!.
    let lean;
    let source = if id == LanguageId::Lean {
        lean = [
            spec.highlights,
            "\n",
            include_str!("../queries/lean/definitions.scm"),
        ]
        .concat();
        lean.as_str()
    } else {
        spec.highlights
    };
    let highlights = Query::new(&spec.language, source).ok()?;
    let classes = highlights
        .capture_names()
        .iter()
        .map(|name| CaptureStyle {
            class: Class::from_capture(name),
            emphasis: Emphasis::from_capture(name),
        })
        .collect();
    let (windowed, combined) = if spec.injections.is_empty() {
        (None, None)
    } else {
        // Two copies of one query, each with the other half's patterns
        // disabled: pattern indices (and so property settings) agree.
        let mut windowed = Query::new(&spec.language, spec.injections).ok()?;
        let mut combined = Query::new(&spec.language, spec.injections).ok()?;
        let mut any_windowed = false;
        let mut any_combined = false;
        for pattern in 0..windowed.pattern_count() {
            let is_combined = windowed
                .property_settings(pattern)
                .iter()
                .any(|property| property.key.as_ref() == "injection.combined");
            if is_combined {
                windowed.disable_pattern(pattern);
                any_combined = true;
            } else {
                combined.disable_pattern(pattern);
                any_windowed = true;
            }
        }
        (
            any_windowed.then_some(windowed),
            any_combined.then_some(combined),
        )
    };
    let textobjects = if spec.textobjects.is_empty() {
        None
    } else {
        Query::new(&spec.language, spec.textobjects).ok()
    };
    Some(Compiled {
        language: spec.language,
        highlights,
        classes,
        windowed,
        combined,
        textobjects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_markdown_has_combined_injections() {
        let queries = Queries::new();
        for id in languages::all() {
            let Some(compiled) = queries.compiled(id) else {
                continue;
            };
            let combined = matches!(
                id,
                LanguageId::Markdown | LanguageId::MarkdownInline | LanguageId::MarkdownRustdoc
            );
            assert_eq!(compiled.combined.is_some(), combined, "{id:?}");
            let injects = combined
                || matches!(
                    id,
                    LanguageId::Rust
                        | LanguageId::Python
                        | LanguageId::JavaScript
                        | LanguageId::TypeScript
                        | LanguageId::Tsx
                        | LanguageId::Go
                        | LanguageId::C
                        | LanguageId::Cpp
                        | LanguageId::Java
                        | LanguageId::Html
                );
            assert_eq!(compiled.windowed.is_some(), injects, "{id:?}");
        }
    }

    #[test]
    fn all_non_empty_textobject_queries_compile() {
        for id in languages::all() {
            let Some(spec) = id.spec() else {
                continue;
            };
            if spec.textobjects.is_empty() {
                continue;
            }
            Query::new(&spec.language, spec.textobjects)
                .unwrap_or_else(|err| panic!("{id:?} textobjects.scm failed to compile: {err}"));
        }
    }
}
