use super::*;
use strop_syntax::Class;

fn render(source: &str, markdown: bool) -> PreparedDocumentation {
    let mut worker = DocumentationWorker::new(Queries::new());
    let result = worker.render(source, markdown, WorkerId::new(1), || false);
    let Outcome::Success(doc) = result else {
        panic!("expected prepared documentation: {result:?}");
    };
    for span in &doc.spans {
        assert!(span.start < span.end && doc.text.get(span.start..span.end).is_some());
    }
    doc
}

fn style(doc: &PreparedDocumentation, token: &str) -> Span {
    let start = doc.text.find(token).unwrap();
    *doc.spans
        .iter()
        .find(|s| s.start <= start && start < s.end)
        .unwrap()
}

#[test]
fn markdown_preserves_styles_after_marker_deletion_and_bullet_expansion() {
    let source =
        "## Étude ##\n\n- **café** and _π_ in `foo_bar`\n\n1. δ\n\n```rust\nfn café() {}\n```";
    let doc = render(source, true);
    assert_eq!(
        &*doc.text,
        "Étude\n\n• café and π in foo_bar\n\n• δ\n\nfn café() {}\n"
    );
    assert_eq!(style(&doc, "Étude").class, Class::Heading);
    assert!(style(&doc, "café").emphasis.bold);
    assert!(style(&doc, "π").emphasis.italic);
    assert_eq!(style(&doc, "foo_bar").class, Class::Code);
    let keyword = style(&doc, "fn café");
    assert_eq!(keyword.class, Class::Keyword);
    assert_eq!(&doc.text[keyword.start..keyword.end], "fn");
    assert!(!doc.truncated);
}

#[test]
fn only_markdown_delimiters_are_removed() {
    let source = "# C#\n\n<b>Hi</b> a * b * c snake_case_id `**x**` and ``a`b``\n\n~~~unknown-language\n# text\n- `value` *word*\nfn not_rust() {}\n~~~\n\n*unclosed and `unclosed";
    let doc = render(source, true);
    assert_eq!(&*doc.text, "C#\n\n<b>Hi</b> a * b * c snake_case_id **x** and a`b\n\n# text\n- `value` *word*\nfn not_rust() {}\n\n*unclosed and `unclosed");
    assert_eq!(style(&doc, "fn not_rust").class, Class::Code);
    let plain = render(source, false);
    assert_eq!(&*plain.text, source);
    assert!(plain.spans.is_empty());
}

#[test]
fn server_dividers_do_not_duplicate_the_card_rule_or_erase_code() {
    let source = "\n```rust\nmodèle::Entries\n```\n\n```rust\npub fn push(&mut self)\n```\n\n---\n\nPush the entry.\n\n```txt\n---\n```";
    let doc = render(source, true);
    let (_, body) = doc.text.split_at(signature_end(source).unwrap());
    assert_eq!(body.trim(), "Push the entry.\n\n---");
}

#[test]
fn setext_headings_keep_literal_leading_symbols() {
    let doc = render("#define\n=======\n\n-1\n+π\n", true);
    assert_eq!(&*doc.text, "#define\n\n-1\n+π\n");
    assert_eq!(style(&doc, "#define").class, Class::Heading);
}

#[test]
fn leading_namespace_and_signature_split_at_the_rendered_byte_boundary() {
    let source = " \r\n```rust\r\nmodèle\r\n```\r\n\r\n~~~~rust\r\nfn π() {}\r\n// ~~~\r\n~~~~\r\n\r\n# Usage\r\n```rust\r\nπ();\r\n```";
    let doc = render(source, true);
    let (head, body) = doc.text.split_at(signature_end(source).unwrap());
    assert_eq!(head, " \r\nmodèle\r\n\r\nfn π() {}\r\n// ~~~\r\n");
    assert_eq!(body, "\r\nUsage\r\nπ();\r\n");
    assert_eq!(
        signature_end("```rust\nfn π() {}\n```"),
        Some("fn π() {}\n".len())
    );
    assert_eq!(signature_end("\n`inline`\n```rust\nfn π() {}\n```"), None);
    assert_eq!(signature_end(" \n"), None);
}

#[test]
fn byte_budget_applies_to_both_input_and_projected_text() {
    let source = format!("{}π", "x".repeat(MAX_DOCUMENTATION_BYTES - 1));
    let doc = render(&source, false);
    assert_eq!(doc.text.len(), MAX_DOCUMENTATION_BYTES - 1);
    assert!(doc.truncated);
    let source = format!("- {}π", "x".repeat(MAX_DOCUMENTATION_BYTES - 5));
    let doc = render(&source, true);
    assert!(doc.text.starts_with("• "));
    assert_eq!(doc.text.len(), MAX_DOCUMENTATION_BYTES - 1);
    assert!(doc.truncated);
}

#[test]
fn superseded_work_never_returns_documentation() {
    let mut worker = DocumentationWorker::new(Queries::new());
    for markdown in [true, false] {
        assert!(matches!(
            worker.render("# hover", markdown, WorkerId::new(1), || true),
            Outcome::Cancelled(CancelReason::Superseded)
        ));
    }
}
