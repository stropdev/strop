//! Every registry entry. Where a grammar has no declarations, exercise
//! real uses or lookalikes instead of treating markup as source code.
use super::*;
use crate::languages::LanguageId;

#[test]
fn names_keep_their_roles_in_every_grammar() {
    use LanguageId as L;
    let queries = Queries::shared_for_tests();
    for id in languages::all() {
        // Every programming example names a function `build`, calls `fetch`,
        // and refers to `item`. A type declaration, where supported, is `Entry`.
        let source = match id {
            L::Rust => "struct Entry; fn build(item: Entry) { fetch(item); }",
            L::Python => "class Entry:\n    def build(self, item):\n        fetch(item)\n",
            L::JavaScript | L::TypeScript | L::Tsx => {
                "class Entry {} function build(item) { fetch(item); }"
            }
            L::Go => "package main\ntype Entry struct{}\nfunc build(item int) { fetch(item) }\n",
            L::C => "struct Entry { int x; }; void build(int item) { fetch(item); }",
            L::Cpp => "class Entry {}; void build(int item) { fetch(item); }",
            L::Java => "class Entry { void build(int item) { fetch(item); } }",
            L::Lean => "structure Entry where\n  n : Nat\ndef build (item : Nat) := fetch item\n",
            L::Bash => "build() { fetch \"$item\"; }\n",
            L::Fish => "function build\n fetch $item\nend\n",
            L::Lua => "function build(item) fetch(item) end\n",
            L::CMake => "function(build item)\n  fetch(${item})\nendfunction()\n",
            L::Markdown | L::MarkdownRustdoc => "# build\n\n`fetch(item)`\n",
            L::MarkdownInline => "*build* `fetch(item)`",
            L::Html => "<div id=\"build\">fetch(item)</div>",
            L::Css => ".build { color: rgb(12, 34, 56); }",
            L::Toml => "build = \"fetch(item)\"\n",
            L::Yaml => "build: 'fetch(item)'\n",
            L::Json => "{\"build\":\"fetch(item)\"}",
        };
        let mut highlighter =
            Highlighter::for_language(id, queries).unwrap_or_else(|| panic!("query for {id:?}"));
        let rope = Rope::from_str(source);
        let spans = highlighter
            .highlight(&rope, BufferRevision::new(0), 0, rope.len_bytes())
            .unwrap();
        assert!(!spans.is_empty(), "{id:?}");
        let at = |token: &str| {
            let offset = source.find(token).unwrap();
            spans
                .iter()
                .find(|s| s.start <= offset && offset < s.end)
                .map(|s| s.class)
        };
        if matches!(
            id,
            L::Markdown
                | L::MarkdownInline
                | L::MarkdownRustdoc
                | L::Html
                | L::Css
                | L::Json
                | L::Yaml
                | L::Toml
        ) {
            assert!(
                !spans
                    .iter()
                    .any(|s| matches!(s.class, Class::FunctionDefinition | Class::TypeDefinition)),
                "{id:?}"
            );
            if id == L::Css {
                assert_eq!(at("rgb"), Some(Class::Function));
            }
            continue;
        }
        for (name, class) in [
            ("build", Class::FunctionDefinition),
            ("fetch", Class::Function),
            ("item", Class::Variable),
        ] {
            assert_eq!(at(name), Some(class), "{id:?} {name}");
        }
        if source.contains("Entry") {
            assert_eq!(at("Entry"), Some(Class::TypeDefinition), "{id:?}");
        }
    }
}

#[test]
fn rust_method_calls_type_uses_and_macros_are_not_definitions() {
    let source = "struct Entry; impl Entry { fn total_cents(&self) {} } fn push(ledger: Entry) { ledger.total_cents(); format!(\"hi\"); }";
    let spans = clean_spans(std::path::Path::new("lib.rs"), &Rope::from_str(source));
    for (token, class) in [
        ("Entry;", Class::TypeDefinition),
        ("Entry)", Class::Type),
        ("total_cents(&", Class::FunctionDefinition),
        ("total_cents()", Class::Function),
        ("format!", Class::Function),
    ] {
        assert_eq!(capture_at(&spans, source, token).class, class, "{token}");
    }
}

#[test]
fn a_fenced_definition_uses_the_child_query() {
    let source = "```rust\nfn push() {}\n```\n";
    let spans = clean_spans(std::path::Path::new("a.md"), &Rope::from_str(source));
    assert_eq!(
        capture_at(&spans, source, "push").class,
        Class::FunctionDefinition
    );
}

#[test]
fn rust_path_qualifiers_and_sigils_do_not_take_the_name_ink() {
    let src = "use crate::ledger::Ledger; fn render(source: &Ledger) { format!(\"hi\"); }";
    let spans = clean_spans(std::path::Path::new("lib.rs"), &Rope::from_str(src));
    for (token, class) in [
        ("ledger", Class::Variable),
        ("&", Class::Operator),
        ("format!", Class::Function),
        ("!", Class::Punctuation),
    ] {
        assert_eq!(capture_at(&spans, src, token).class, class, "{token}");
    }
}
