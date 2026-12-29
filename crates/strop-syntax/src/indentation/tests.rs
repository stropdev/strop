use super::{literal_fragment, opaque, DelimiterKind, IndentContext, SyntaxTree, WINDOW};
use crate::Highlighter;
use ropey::Rope;
use strop_core::id::{BufferRevision, ByteOffset};

fn parsed(path: &str, text: &str) -> (Rope, SyntaxTree) {
    let rope = Rope::from_str(text);
    let mut highlighter = Highlighter::for_path(
        std::path::Path::new(path),
        &rope,
        crate::Queries::shared_for_tests(),
    )
    .unwrap();
    highlighter
        .indentation_contexts(&rope, BufferRevision::new(1), &[], || false)
        .unwrap();
    (rope, highlighter.syntax_tree().unwrap())
}

fn at(tree: &SyntaxTree, rope: &Rope, position: usize) -> IndentContext {
    tree.indentation_contexts(rope, &[ByteOffset::new(position)], usize::MAX)
        .unwrap()[0]
}

fn opener(context: IndentContext) -> Option<usize> {
    context.opener.map(|open| open.position.get())
}

#[test]
fn the_walk_is_bounded_by_depth_not_by_the_cursors_distance_from_the_top() {
    let mut text = String::new();
    for index in 0..100_000 {
        text.push_str(&format!("fn f{index}() {{\n    let x = {index};\n}}\n"));
    }
    text.push_str("fn last() {\n    if x {\n        call(1, 2");
    let (rope, tree) = parsed("big.rs", &text);
    let end = text.len();
    let mut depth = 0;
    let mut node = tree
        .tree
        .root_node()
        .descendant_for_byte_range(end - 1, end);
    while let Some(current) = node {
        depth += 1;
        node = current.parent();
    }
    let budget = depth * (2 * WINDOW + 2);
    let contexts = tree
        .indentation_contexts(&rope, &[ByteOffset::new(end)], budget)
        .expect("a lookup at the end of a 100k-function file fits depth × k");
    assert_eq!(opener(contexts[0]), text.rfind('('));
    assert!(contexts[0].code);
    // the same budget answers at the top and in the middle
    let middle = text.find("fn f50000").unwrap() + "fn f50000() {\n    let".len();
    let contexts = tree
        .indentation_contexts(&rope, &[ByteOffset::new(middle)], budget)
        .unwrap();
    assert_eq!(
        opener(contexts[0]),
        Some(text.find("fn f50000").unwrap() + 12)
    );
}

#[test]
fn a_long_block_finds_its_brace_past_the_examined_statements() {
    let mut text = String::from("fn main() {\n");
    for index in 0..1000 {
        text.push_str(&format!("    let v{index} = [{index}];\n"));
    }
    let (rope, tree) = parsed("block.rs", &text);
    let context = at(&tree, &rope, text.len() - 1);
    assert_eq!(opener(context), Some(10));
    assert!(context.code);
}

#[test]
fn literals_comments_and_their_ends() {
    let text = "fn f() {\n    let s = \"{\";\n    // {\n    /* { */\n}\n";
    let (rope, tree) = parsed("code.rs", text);
    let inside = text.find("\"{").unwrap() + 2;
    assert!(!at(&tree, &rope, inside).code);
    let after = text.find("\";").unwrap() + 1;
    let context = at(&tree, &rope, after);
    assert!(context.code);
    assert_eq!(opener(context), Some(7));
    let line_comment_end = text.find("// {").unwrap() + 4;
    assert!(!at(&tree, &rope, line_comment_end).code);
    let block_comment_end = text.find("*/").unwrap() + 2;
    assert!(at(&tree, &rope, block_comment_end).code);
}

#[test]
fn incomplete_code_reads_its_recovered_brackets() {
    // an unclosed call two statements up, then a complete statement
    let text = "fn f() {\n    call(a,\n        b);\n    let x = [1,\n";
    let (rope, tree) = parsed("code.rs", text);
    let context = at(&tree, &rope, text.len() - 1);
    assert_eq!(opener(context), text.rfind('['));
    let text = "    let text = r#\"{\n    {";
    let (rope, tree) = parsed("code.rs", text);
    let context = at(&tree, &rope, text.len());
    assert!(!context.code);
    assert_eq!(context.opener, None);
}

#[test]
fn positions_before_the_first_token_and_after_the_last() {
    let text = "\n\n{ x }\n\n";
    let (rope, tree) = parsed("code.json", text);
    let start = at(&tree, &rope, 0);
    assert!(start.code);
    assert_eq!(start.opener, None);
    let inside = at(&tree, &rope, 3);
    assert_eq!(opener(inside), Some(2));
    let end = at(&tree, &rope, text.len());
    assert!(end.code);
    assert_eq!(end.opener, None);
}

#[test]
fn delimiters_pair_their_opening_and_closing_characters() {
    let pairs = [
        (b'{', '}', DelimiterKind::Brace),
        (b'[', ']', DelimiterKind::Bracket),
        (b'(', ')', DelimiterKind::Parenthesis),
    ];
    for (open, close, kind) in pairs {
        assert_eq!(DelimiterKind::opening(open), Some(kind));
        assert_eq!(DelimiterKind::closing(close), Some(kind));
        assert_eq!(kind.closing_character(), close);
        for (_, other, other_kind) in pairs {
            assert_eq!(kind.closes(other), other_kind == kind);
        }
        assert!(!kind.closes('x'));
        assert!(!kind.closes(open as char));
    }
    assert_eq!(DelimiterKind::opening(b'}'), None);
    assert_eq!(DelimiterKind::opening(b'<'), None);
    assert_eq!(DelimiterKind::closing('{'), None);
    assert_eq!(DelimiterKind::closing('>'), None);
}

#[test]
fn text_a_scan_must_skip_is_a_comment_string_char_or_regex() {
    for kind in [
        "comment",
        "line_comment",
        "block_comment",
        "string",
        "string_literal",
        "raw_string_literal",
        "char_literal",
        "character_literal",
        "regex",
        "regex_pattern",
        "heredoc_body",
    ] {
        assert!(opaque(kind), "{kind}");
    }
    for kind in [
        "identifier",
        "block",
        "call_expression",
        "regexp",
        "heredoc",
    ] {
        assert!(!opaque(kind), "{kind}");
    }
}

#[test]
fn a_recovered_piece_of_a_literal_closes_no_extent() {
    for kind in [
        "string_start",
        "string_end",
        "string_close",
        "string_content",
        "string_fragment",
        "template_chars",
        "heredoc_body",
    ] {
        assert!(literal_fragment(kind), "{kind}");
    }
    // a whole literal, or a fragment name of something that is not a string
    for kind in [
        "string",
        "string_literal",
        "comment_end",
        "content",
        "fragment",
        "identifier",
    ] {
        assert!(!literal_fragment(kind), "{kind}");
    }
}

fn min_budget(tree: &SyntaxTree, rope: &Rope, position: usize) -> usize {
    (0..10_000)
        .find(|&budget| {
            tree.indentation_contexts(rope, &[ByteOffset::new(position)], budget)
                .is_some()
        })
        .expect("fits")
}

fn items_then_open(items: usize) -> String {
    let mut text = String::new();
    for index in 0..items {
        text.push_str(&format!("fn f{index}() {{ [{index}]; }}\n"));
    }
    text.push_str("fn last() {\n    call(1,");
    text
}

#[test]
fn a_lookup_examines_a_bounded_window_of_children() {
    // the least budget a lookup needs: it grows with the items before the
    // cursor until the first and last WINDOW are all that is read
    let expected = [
        (0, 33),
        (1, 34),
        (31, 64),
        (32, 65),
        (33, 66),
        (34, 67),
        (63, 96),
        (64, 97),
        (65, 97),
        (66, 97),
        (67, 97),
        (100, 97),
        (200, 97),
    ];
    for (items, budget) in expected {
        let text = items_then_open(items);
        let (rope, tree) = parsed("block.rs", &text);
        assert_eq!(
            min_budget(&tree, &rope, text.len()),
            budget,
            "{items} items"
        );
        assert_eq!(
            opener(at(&tree, &rope, text.len())),
            text.rfind('('),
            "{items} items"
        );
    }
}

#[test]
fn a_budget_of_zero_answers_nothing_and_cancellation_stops_a_lookup() {
    let text = "fn f() {\n    call(1,";
    let (rope, tree) = parsed("code.rs", text);
    assert!(tree
        .indentation_contexts(&rope, &[ByteOffset::new(text.len())], 0)
        .is_none());
    let mut highlighter = Highlighter::for_path(
        std::path::Path::new("code.rs"),
        &rope,
        crate::Queries::shared_for_tests(),
    )
    .unwrap();
    assert!(matches!(
        highlighter.indentation_contexts(
            &rope,
            BufferRevision::new(1),
            &[ByteOffset::new(text.len())],
            || true
        ),
        Err(crate::HighlightError::Cancelled)
    ));
}

#[test]
fn a_tree_names_its_revision_and_language() {
    let (_, tree) = parsed("code.rs", "fn f() {}\n");
    assert_eq!(tree.revision(), BufferRevision::new(1));
    assert_eq!(tree.language(), crate::languages::LanguageId::Rust);
    let shown = format!("{tree:?}");
    assert!(
        shown.contains("SyntaxTree") && shown.contains("Rust"),
        "{shown}"
    );
    assert!(shown.contains("revision"), "{shown}");
}

#[test]
fn text_past_the_parse_limit_is_never_code() {
    let limit = crate::PARSE_LIMIT;
    let mut text = String::from("{ ");
    text.push_str(&" ".repeat(limit - text.len()));
    assert_eq!(text.len(), limit);
    let rope = Rope::from_str(&text);
    let mut highlighter = Highlighter::for_path(
        std::path::Path::new("code.json"),
        &rope,
        crate::Queries::shared_for_tests(),
    )
    .unwrap();
    let inside = highlighter
        .indentation_contexts(&rope, BufferRevision::new(1), &[ByteOffset::new(5)], || {
            false
        })
        .unwrap();
    assert!(inside[0].code);
    assert_eq!(opener(inside[0]), Some(0));
    let over = Rope::from_str(&format!("{text} "));
    let beyond = highlighter
        .indentation_contexts(&over, BufferRevision::new(2), &[ByteOffset::new(5)], || {
            false
        })
        .unwrap();
    assert!(!beyond[0].code);
    assert_eq!(beyond[0].opener, None);
    assert!(highlighter.syntax_tree().is_none());
}

#[test]
fn the_end_of_a_literal_or_comment_is_code_only_when_it_is_complete() {
    let code_at_end = |path: &str, text: &str| {
        let (rope, tree) = parsed(path, text);
        at(&tree, &rope, text.len()).code
    };
    // complete block comments and strings end back in code
    assert!(code_at_end("a.c", "int a; /* x */"));
    assert!(code_at_end(
        "a.rs",
        "let s = \"x\";"[..12].trim_end_matches(';')
    ));
    assert!(code_at_end("a.py", "x = 'abc'"));
    // line and hash comments, and unfinished ones, do not
    assert!(!code_at_end("a.c", "int a; // x"));
    assert!(!code_at_end("a.py", "x = 1 # c"));
    for text in ["/* x", "/*/", "/* a */ /* b"] {
        assert!(!code_at_end("a.rs", text), "{text:?}");
    }
    for text in ["/**/", "/***/", "/* a */"] {
        assert!(code_at_end("a.rs", text), "{text:?}");
    }
    assert!(!code_at_end("a.py", "x = 'abc"));
    // inside is never code
    let text = "int a; /* x */ int b;";
    let (rope, tree) = parsed("a.c", text);
    assert!(!at(&tree, &rope, text.find("x").unwrap()).code);
    assert!(at(&tree, &rope, text.find("*/").unwrap() + 2).code);
    // a docstring or heredoc body is content, not a closed extent
    let text = "def f():\n    \"\"\"doc\"\"\"\n";
    let (rope, tree) = parsed("a.py", text);
    assert!(!at(&tree, &rope, text.find("doc").unwrap() + 1).code);
}

/// The innermost unclosed bracket by a plain scan.
fn scan_opener(prefix: &str) -> Option<usize> {
    let mut stack: Vec<(usize, u8)> = Vec::new();
    for (index, byte) in prefix.bytes().enumerate() {
        match byte {
            b'{' | b'[' | b'(' => stack.push((index, byte)),
            b'}' | b']' | b')' => {
                let want = match byte {
                    b'}' => b'{',
                    b']' => b'[',
                    _ => b'(',
                };
                if stack.last().is_some_and(|&(_, open)| open == want) {
                    stack.pop();
                } else {
                    stack.clear();
                }
            }
            _ => {}
        }
    }
    stack.last().map(|&(index, _)| index)
}

#[test]
fn every_cursor_in_bracketed_code_finds_the_innermost_open_bracket() {
    for (path, text) in [
        (
            "a.rs",
            "fn f(a: u8) -> u8 {\n    let v = [1, (2 + 3), 4];\n    if a > 1 {\n        g(v[0]);\n    }\n    a\n}\n",
        ),
        (
            "a.go",
            "func f() {\n\tx := []int{1,\n\t\t2}\n\tif x != nil {\n\t\ty := (1 +\n\t\t\t2)\n\t}\n}\n",
        ),
        (
            "a.py",
            "def f(a, b):\n    x = [1, 2,\n         3]\n    return {a: (b, x)}\n",
        ),
        (
            "a.js",
            "function f(a) {\n  const o = {k: [1, 2], g(x) { return x; }};\n  return o;\n}\n",
        ),
        ("a.json", "{\n  \"k\": [1, {\"a\": 2}],\n  \"b\": []\n}\n"),
        (
            "a.c",
            "int main(void) {\n  int a[3] = {1, 2, 3};\n  while (a[0]) {\n    f(a);\n  }\n  return 0;\n}\n",
        ),
    ] {
        let (rope, tree) = parsed(path, text);
        for position in 0..=text.len() {
            if !text.is_char_boundary(position) {
                continue;
            }
            let context = at(&tree, &rope, position);
            if !context.code {
                continue;
            }
            assert_eq!(
                opener(context),
                scan_opener(&text[..position]),
                "{path} at {position}: {:?}",
                &text[..position]
            );
        }
    }
}

#[test]
fn comments_and_literals_inside_broken_code_hide_their_brackets() {
    for (path, text) in [
        ("a.rs", "fn f() {\n    call(a, \"{\",\n"),
        ("a.rs", "fn f() {\n    call(a, '{', // {\n"),
        ("a.rs", "fn f() {\n    call(a, /* { */\n"),
        ("a.js", "function f() {\n  call(a, \"{\", `[`,\n"),
    ] {
        let (rope, tree) = parsed(path, text);
        let context = at(&tree, &rope, text.len());
        assert_eq!(
            opener(context),
            text.find("call(").map(|at| at + 4),
            "{text:?}"
        );
    }
}

#[test]
fn a_line_comment_is_not_code_at_its_end_in_every_language() {
    let (rope, tree) = parsed("a.lua", "x = 1 -- c");
    assert!(!at(&tree, &rope, 10).code);
    let (rope, tree) = parsed("a.sh", "cat <<EOF\nx {\nEOF\n");
    assert!(!at(&tree, &rope, 14).code);
}

#[test]
fn a_lookup_after_a_go_statement_break_costs_what_it_did() {
    let (rope, tree) = parsed("a.go", "package p\n\nfunc f() {}\n");
    assert_eq!(min_budget(&tree, &rope, 10), 4);
    assert!(at(&tree, &rope, 10).code);
}
