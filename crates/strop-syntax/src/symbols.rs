//! 0063 §2 syntax-definition fallback: declaration extraction over the
//! statically linked grammars (Rust, Python, C, C++, Lua, Go, Java,
//! JavaScript, TypeScript/TSX — 0107 §9). This is the
//! bounded, honest tier — useful when a semantic server is unavailable
//! or still loading — never a promise of semantic truth: macro-expanded
//! and inferred declarations are not found.
//!
//! Every extracted declaration carries its full line span (first
//! through last line, both 1-based), so a `kind:` atom can decide
//! whether a candidate line lies inside a declaration of that kind.

use crate::languages::LanguageId;
use streaming_iterator::StreamingIterator;
use strop_core::symbol_kind::SymbolKind;
use tree_sitter::{Parser, Query, QueryCursor};

/// One extracted declaration: kind, name and inclusive line span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub kind: SymbolKind,
    pub name: String,
    /// Half-open (zero-based line, byte column) ranges from the grammar.
    pub enclosing: [(u32, u32); 2],
    pub selection: [(u32, u32); 2],
}

impl Declaration {
    /// Inclusive one-based lines for `kind:` and the whole-line breadcrumb.
    pub fn lines(&self) -> (usize, usize) {
        let [(first, _), (end, column)] = self.enclosing;
        let last = if column == 0 && end > first {
            end.saturating_sub(1)
        } else {
            end
        };
        let line = |row: u32| usize::try_from(row).unwrap_or(usize::MAX).saturating_add(1);
        (line(first), line(last))
    }
}

/// Producer identity for this binary's linked symbols grammar and query.
/// Both selection and enclosing ranges, half-open in UTF-8 byte columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationSchema {
    ByteRangesV2(LanguageId),
}

/// One language's extraction state: parser and compiled query are
/// reused across files by the symbol index.
pub struct DeclExtractor {
    language: LanguageId,
    parser: Parser,
    query: Query,
}

impl DeclExtractor {
    pub fn schema(&self) -> DeclarationSchema {
        DeclarationSchema::ByteRangesV2(self.language)
    }

    /// Whether this build can extract `language`: a table lookup, no
    /// parser or query is built (0099: asked on the event loop).
    pub fn supports(language: LanguageId) -> bool {
        Self::grammar(language).is_some()
    }

    /// The linked grammar and its symbols query.
    fn grammar(language: LanguageId) -> Option<(tree_sitter::Language, &'static str)> {
        Some(match language {
            LanguageId::Rust => (
                tree_sitter_rust::LANGUAGE.into(),
                include_str!("../queries/rust/symbols.scm"),
            ),
            LanguageId::Python => (
                tree_sitter_python::LANGUAGE.into(),
                include_str!("../queries/python/symbols.scm"),
            ),
            LanguageId::C => (
                tree_sitter_c::LANGUAGE.into(),
                include_str!("../queries/c/symbols.scm"),
            ),
            LanguageId::Cpp => (
                tree_sitter_cpp::LANGUAGE.into(),
                include_str!("../queries/cpp/symbols.scm"),
            ),
            LanguageId::Lua => (
                tree_sitter_lua::LANGUAGE.into(),
                include_str!("../queries/lua/symbols.scm"),
            ),
            LanguageId::Go => (
                tree_sitter_go::LANGUAGE.into(),
                include_str!("../queries/go/symbols.scm"),
            ),
            LanguageId::Java => (
                tree_sitter_java::LANGUAGE.into(),
                include_str!("../queries/java/symbols.scm"),
            ),
            LanguageId::JavaScript => (
                tree_sitter_javascript::LANGUAGE.into(),
                include_str!("../queries/javascript/symbols.scm"),
            ),
            LanguageId::TypeScript => (
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                include_str!("../queries/typescript/symbols.scm"),
            ),
            LanguageId::Tsx => (
                tree_sitter_typescript::LANGUAGE_TSX.into(),
                include_str!("../queries/typescript/symbols.scm"),
            ),
            LanguageId::Json
            | LanguageId::Bash
            | LanguageId::Fish
            | LanguageId::CMake
            | LanguageId::Markdown
            | LanguageId::MarkdownInline
            | LanguageId::MarkdownRustdoc
            | LanguageId::Toml
            | LanguageId::Yaml
            | LanguageId::Html
            | LanguageId::Css
            | LanguageId::Lean => return None,
        })
    }

    /// The languages this build can extract. `None` for everything
    /// else — the index then simply has no entry for those files.
    pub fn for_language(language: LanguageId) -> Option<Self> {
        let (ts, source) = Self::grammar(language)?;
        let mut parser = Parser::new();
        parser
            .set_language(&ts)
            .map_err(|error| format!("static grammar rejected: {error}"))
            .ok()?;
        let query = Query::new(&ts, source)
            .map_err(|error| format!("static symbols query rejected: {error}"))
            .ok()?;
        Some(Self {
            language,
            parser,
            query,
        })
    }

    /// Extract declarations from one source. `None` means no evidence
    /// — the parse failed or was cancelled — which stays Unknown at
    /// admission (0063 §4); an empty `Some` is real evidence that the
    /// file declares nothing.
    pub fn extract(
        &mut self,
        source: &[u8],
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Vec<Declaration>> {
        let mut progress = |_: &tree_sitter::ParseState| cancelled();
        let tree = self.parser.parse_with_options(
            &mut |offset: usize, _| source.get(offset..).unwrap_or(&[]),
            None,
            Some(tree_sitter::ParseOptions::new().progress_callback(&mut progress)),
        )?;
        if cancelled() {
            return None;
        }
        let root = tree.root_node();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&self.query, root, source);
        let names = self.query.capture_names();
        let mut found: Vec<Declaration> = Vec::new();
        while let Some(matched) = matches.next() {
            if cancelled() {
                return None;
            }
            let mut kind = None;
            let mut decl = None;
            let mut name = None;
            let mut implemented = None;
            for capture in matched.captures {
                match names
                    .get(usize::try_from(capture.index).unwrap_or(usize::MAX))
                    .copied()
                    .unwrap_or_default()
                {
                    "name" => name = Some(capture.node),
                    "trait" => implemented = Some(capture.node),
                    other => {
                        if let Some(value) = other.strip_suffix(".decl") {
                            kind = Some(kind_of(value));
                            decl = Some(capture.node);
                        }
                    }
                }
            }
            let (Some(kind), Some(decl), Some(name)) = (kind, decl, name) else {
                continue;
            };
            let mut kind = kind;
            if kind == SymbolKind::Function && (self.lua_method(name) || self.member_context(decl))
            {
                kind = SymbolKind::Method;
            }
            let text_of = |node: tree_sitter::Node<'_>| {
                source
                    .get(node.byte_range())
                    .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            };
            let (text, selection) = if kind == SymbolKind::Impl {
                // named as rust-analyzer names it: `impl Type`,
                // `impl Trait for Type`, one line
                let target = text_of(name).map(|text| one_line(&text));
                let text = match implemented.map(text_of) {
                    Some(Some(implemented)) => {
                        target.map(|target| format!("impl {} for {target}", one_line(&implemented)))
                    }
                    _ => target.map(|target| format!("impl {target}")),
                };
                // The "impl" keyword is the jump token, not the type name.
                (text, decl.child(0).unwrap_or(decl))
            } else {
                (text_of(name), name)
            };
            let Some(name) = text else {
                continue;
            };
            let range = |node: tree_sitter::Node<'_>| {
                [node.start_position(), node.end_position()].map(|p| {
                    (
                        u32::try_from(p.row).unwrap_or(u32::MAX),
                        u32::try_from(p.column).unwrap_or(u32::MAX),
                    )
                })
            };
            found.push(Declaration {
                kind,
                name,
                enclosing: range(decl),
                selection: range(selection),
            });
        }
        found.sort_by_key(Declaration::lines);
        Some(found)
    }

    /// Lua method syntax: `function a:b()` names are
    /// method_index_expression nodes.
    fn lua_method(&self, name: tree_sitter::Node<'_>) -> bool {
        self.language == LanguageId::Lua && name.kind() == "method_index_expression"
    }

    /// A function nested inside a member container (Rust impl/trait,
    /// Python class, C/C++ class/struct body) classifies as a method.
    fn member_context(&self, decl: tree_sitter::Node<'_>) -> bool {
        let container: &[&str] = match self.language {
            LanguageId::Rust => &["impl_item", "trait_item"],
            LanguageId::Python => &["class_definition"],
            LanguageId::C | LanguageId::Cpp => &["class_specifier", "struct_specifier"],
            LanguageId::JavaScript
            | LanguageId::TypeScript
            | LanguageId::Tsx
            | LanguageId::Go
            | LanguageId::Json
            | LanguageId::Bash
            | LanguageId::Fish
            | LanguageId::Lua
            | LanguageId::CMake
            | LanguageId::Markdown
            | LanguageId::MarkdownInline
            | LanguageId::MarkdownRustdoc
            | LanguageId::Java
            | LanguageId::Toml
            | LanguageId::Yaml
            | LanguageId::Html
            | LanguageId::Css
            | LanguageId::Lean => &[],
        };
        let mut node = decl.parent();
        while let Some(parent) = node {
            if container.contains(&parent.kind()) {
                return true;
            }
            node = parent.parent();
        }
        false
    }
}

/// Source text on one line: every run of whitespace is one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn kind_of(capture: &str) -> SymbolKind {
    match capture {
        "function" => SymbolKind::Function,
        "method" => SymbolKind::Method,
        "impl" => SymbolKind::Impl,
        "class" => SymbolKind::Class,
        "struct" => SymbolKind::Struct,
        "enum" => SymbolKind::Enum,
        "interface" => SymbolKind::Interface,
        "module" => SymbolKind::Module,
        _ => SymbolKind::Constant,
    }
}

#[cfg(test)]
mod line_tests {
    use super::*;

    fn declaration(enclosing: [(u32, u32); 2]) -> Declaration {
        Declaration {
            kind: SymbolKind::Function,
            name: "f".into(),
            enclosing,
            selection: enclosing,
        }
    }

    #[test]
    fn a_range_ending_at_a_line_start_stops_on_the_line_before() {
        // lines are zero-based half-open in the grammar, one-based inclusive here
        assert_eq!(declaration([(2, 0), (5, 0)]).lines(), (3, 5));
        assert_eq!(declaration([(2, 4), (5, 1)]).lines(), (3, 6));
        assert_eq!(declaration([(2, 0), (5, 7)]).lines(), (3, 6));
        // a range that starts and ends on the same line stays on it
        assert_eq!(declaration([(3, 0), (3, 0)]).lines(), (4, 4));
        assert_eq!(declaration([(3, 2), (3, 9)]).lines(), (4, 4));
        assert_eq!(declaration([(3, 0), (4, 0)]).lines(), (4, 4));
        assert_eq!(declaration([(0, 0), (1, 0)]).lines(), (1, 1));
    }

    #[test]
    fn only_languages_with_a_symbols_query_are_supported() {
        for language in [
            LanguageId::Rust,
            LanguageId::Python,
            LanguageId::Go,
            LanguageId::Tsx,
        ] {
            assert!(DeclExtractor::supports(language), "{language:?}");
        }
        for language in [
            LanguageId::Json,
            LanguageId::Markdown,
            LanguageId::Lean,
            LanguageId::Css,
        ] {
            assert!(!DeclExtractor::supports(language), "{language:?}");
        }
    }
}
