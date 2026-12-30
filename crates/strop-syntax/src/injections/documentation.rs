//! Query-selected documentation containers, expressed in host-rope byte ranges.
use super::HighlightError;
use ropey::{Rope, RopeSlice};
use tree_sitter::{Node, Point, Range};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Policy {
    RustLine,
    Block,
    GoBlock,
    Python,
}

/// Only repeated captures from the same query pattern share an owning group.
/// Other patterns may select the same bytes with a different extraction policy.
pub(super) struct Group {
    pattern: usize,
    start: usize,
    end: usize,
}

impl Policy {
    pub(super) fn from_property(value: Option<&str>) -> Option<Self> {
        match value {
            Some("rust-line") => Some(Self::RustLine),
            Some("block") => Some(Self::Block),
            Some("python") => Some(Self::Python),
            Some("go-block") => Some(Self::GoBlock),
            _ => None,
        }
    }

    pub(super) fn ranges(
        self,
        rope: &Rope,
        node: Node<'_>,
        pattern: usize,
        seen: &mut Vec<Group>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<Range>, HighlightError> {
        if seen.iter().any(|group| {
            group.pattern == pattern
                && group.start <= node.start_byte()
                && node.end_byte() <= group.end
        }) {
            return Ok(Vec::new());
        }
        let mut ranges = Vec::new();
        let owned = match self {
            Self::RustLine => Some(rust_line(rope, node, cancelled, &mut ranges)?),
            // a Go block documents only the declaration right under it
            Self::GoBlock if !precedes_a_declaration(node) => None,
            Self::Block | Self::GoBlock => Some(block(rope, node, cancelled, &mut ranges)?),
            Self::Python => python(rope, node, cancelled, &mut ranges)?,
        };
        if let Some((start, end)) = owned {
            seen.push(Group {
                pattern,
                start,
                end,
            });
        }
        Ok(ranges)
    }
}

fn check(cancelled: &dyn Fn() -> bool) -> Result<(), HighlightError> {
    if cancelled() {
        return Err(HighlightError::Cancelled);
    }
    Ok(())
}

/// The whole run of line docs `node` is in; the bytes it spans.
fn rust_line(
    rope: &Rope,
    node: Node<'_>,
    cancelled: &dyn Fn() -> bool,
    ranges: &mut Vec<Range>,
) -> Result<(usize, usize), HighlightError> {
    let marker = rope.byte(node.start_byte().saturating_add(2));
    let same_kind = |other: Node<'_>| {
        other.kind() == "line_comment"
            && other.child_by_field_name("doc").is_some()
            && rope.byte(other.start_byte().saturating_add(2)) == marker
    };
    let joined = |above: Node<'_>, below: Node<'_>| {
        above.start_position().row.saturating_add(1) == below.start_position().row
            && whitespace_between(rope, above.end_byte(), below.start_byte())
    };
    let mut first = node;
    while let Some(previous) = first.prev_named_sibling() {
        check(cancelled)?;
        if !same_kind(previous) || !joined(previous, first) {
            break;
        }
        first = previous;
    }
    let mut current = first;
    loop {
        check(cancelled)?;
        push_line(rope, current, ranges);
        let Some(next) = current.next_named_sibling() else {
            break;
        };
        if !same_kind(next) || !joined(current, next) {
            break;
        }
        current = next;
    }
    Ok((first.start_byte(), current.end_byte()))
}

/// One line doc's text, after its marker and one space.
fn push_line(rope: &Rope, node: Node<'_>, ranges: &mut Vec<Range>) {
    let mut start = node.start_byte().saturating_add(3);
    let mut end = node.end_byte();
    if start < end && rope.byte(start) == b' ' {
        start = start.saturating_add(1);
    }
    // Some grammar versions include the newline in the doc node, others
    // leave it between comments. Keep exactly one newline: a node that
    // already ends with one must not swallow the next (blank) line's.
    if rope.byte(end.saturating_sub(1)) != b'\n' {
        if end < rope.len_bytes() && rope.byte(end) == b'\r' {
            end = end.saturating_add(1);
        }
        if end < rope.len_bytes() && rope.byte(end) == b'\n' {
            end = end.saturating_add(1);
        }
    }
    push(rope, start, end, ranges);
}

fn precedes_a_declaration(node: Node<'_>) -> bool {
    node.next_named_sibling()
        .is_some_and(|next| next.start_position().row <= node.end_position().row.saturating_add(1))
}

/// A block comment's lines without its markers and leading stars.
fn block(
    rope: &Rope,
    node: Node<'_>,
    cancelled: &dyn Fn() -> bool,
    ranges: &mut Vec<Range>,
) -> Result<(usize, usize), HighlightError> {
    let mut start = node.start_byte().saturating_add(2);
    let mut end = node.end_byte();
    if end >= start.saturating_add(2)
        && rope.byte(end.saturating_sub(2)) == b'*'
        && rope.byte(end.saturating_sub(1)) == b'/'
    {
        end = end.saturating_sub(2);
    }
    if start < end && matches!(rope.byte(start), b'*' | b'!') {
        start = start.saturating_add(1);
    }
    if start < end && rope.byte(start) == b' ' {
        start = start.saturating_add(1);
    }
    let mut offset = start;
    for (index, line) in rope.byte_slice(start..end).lines().enumerate() {
        check(cancelled)?;
        let skip = if index > 0 { star_margin(line) } else { 0 };
        push(
            rope,
            offset.saturating_add(skip),
            offset.saturating_add(line.len_bytes()),
            ranges,
        );
        offset = offset.saturating_add(line.len_bytes());
    }
    Ok((node.start_byte(), node.end_byte()))
}

/// The bytes of a continuation line's `*` margin, with one space.
fn star_margin(line: RopeSlice<'_>) -> usize {
    let padding = padding(line);
    if padding >= line.len_bytes() || line.byte(padding) != b'*' {
        return 0;
    }
    let skip = padding.saturating_add(1);
    if skip < line.len_bytes() && line.byte(skip) == b' ' {
        return skip.saturating_add(1);
    }
    skip
}

fn padding(line: RopeSlice<'_>) -> usize {
    line.bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count()
}

/// The opening and closing quote of a plain triple-quoted string.
fn docstring_quotes<'t>(rope: &Rope, node: Node<'t>) -> Option<(Node<'t>, Node<'t>)> {
    const OPENERS: [&str; 10] = [
        "\"\"\"", "'''", "r\"\"\"", "r'''", "R\"\"\"", "R'''", "u\"\"\"", "u'''", "U\"\"\"", "U'''",
    ];
    let open = node.named_child(0)?;
    let close = node.named_child(node.named_child_count().saturating_sub(1))?;
    let prefix = rope.byte_slice(open.start_byte()..open.end_byte());
    let plain = open.kind() == "string_start"
        && close.kind() == "string_end"
        && OPENERS.iter().any(|allowed| prefix == *allowed)
        && close.end_byte().saturating_sub(close.start_byte()) == 3;
    plain.then_some((open, close))
}

/// A docstring's lines without their common indent.
fn python(
    rope: &Rope,
    node: Node<'_>,
    cancelled: &dyn Fn() -> bool,
    ranges: &mut Vec<Range>,
) -> Result<Option<(usize, usize)>, HighlightError> {
    let Some((open, close)) = docstring_quotes(rope, node) else {
        return Ok(None);
    };
    let start = open.end_byte();
    let end = close.start_byte();
    let mut indent = usize::MAX;
    for line in rope.byte_slice(start..end).lines().skip(1) {
        check(cancelled)?;
        let padding = padding(line);
        if line
            .bytes()
            .skip(padding)
            .any(|byte| !matches!(byte, b'\r' | b'\n'))
        {
            indent = indent.min(padding);
        }
    }
    let mut offset = start;
    for (index, line) in rope.byte_slice(start..end).lines().enumerate() {
        check(cancelled)?;
        let skip = if index == 0 {
            0
        } else {
            padding(line).min(indent)
        };
        push(
            rope,
            offset.saturating_add(skip),
            offset.saturating_add(line.len_bytes()),
            ranges,
        );
        offset = offset.saturating_add(line.len_bytes());
    }
    Ok(Some((node.start_byte(), node.end_byte())))
}

fn whitespace_between(rope: &Rope, start: usize, end: usize) -> bool {
    rope.byte_slice(start..end)
        .bytes()
        .all(|byte| byte.is_ascii_whitespace())
}

fn push(rope: &Rope, start: usize, end: usize, ranges: &mut Vec<Range>) {
    if start >= end {
        return;
    }
    let point = |byte| {
        let row = rope.byte_to_line(byte);
        Point {
            row,
            column: byte.saturating_sub(rope.line_to_byte(row)),
        }
    };
    ranges.push(Range {
        start_byte: start,
        end_byte: end,
        start_point: point(start),
        end_point: point(end),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes<'t>(node: Node<'t>, wanted: &dyn Fn(Node<'t>) -> bool, out: &mut Vec<Node<'t>>) {
        if wanted(node) {
            out.push(node);
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            nodes(child, wanted, out);
        }
    }

    /// The text each selected node contributes, node by node, run in
    /// document order with one shared `seen` list like the query walk.
    fn extract(
        policy: Policy,
        language: tree_sitter::Language,
        source: &str,
        wanted: &dyn Fn(Node<'_>) -> bool,
    ) -> Vec<Vec<String>> {
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).expect("language");
        let tree = parser.parse(source, None).expect("parse");
        let rope = Rope::from_str(source);
        let mut found = Vec::new();
        nodes(tree.root_node(), wanted, &mut found);
        let mut seen = Vec::new();
        found
            .into_iter()
            .map(|node| {
                policy
                    .ranges(&rope, node, 0, &mut seen, &|| false)
                    .expect("ranges")
                    .iter()
                    .map(|range| source[range.start_byte..range.end_byte].to_string())
                    .collect()
            })
            .collect()
    }

    fn rust_doc(source: &str) -> Vec<Vec<String>> {
        extract(
            Policy::RustLine,
            tree_sitter_rust::LANGUAGE.into(),
            source,
            &|node| node.kind() == "line_comment" && node.child_by_field_name("doc").is_some(),
        )
    }

    fn strings(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    #[test]
    fn policies_are_named_by_their_property() {
        assert!(Policy::from_property(Some("rust-line")) == Some(Policy::RustLine));
        assert!(Policy::from_property(Some("block")) == Some(Policy::Block));
        assert!(Policy::from_property(Some("python")) == Some(Policy::Python));
        assert!(Policy::from_property(Some("go-block")) == Some(Policy::GoBlock));
        assert!(Policy::from_property(Some("other")).is_none());
        assert!(Policy::from_property(None).is_none());
    }

    #[test]
    fn a_run_of_line_docs_is_one_group_and_the_marker_and_one_space_are_dropped() {
        let found = rust_doc("/// one\n///two\n///  three\nfn a() {}\n");
        assert_eq!(
            found[0],
            strings(&["one\n", "two\n", " three\n"]),
            "{found:?}"
        );
        // members of the group were consumed by the first
        assert!(found[1].is_empty() && found[2].is_empty());
    }

    #[test]
    fn a_blank_line_or_a_different_marker_ends_the_group() {
        let found = rust_doc("/// one\n\n/// two\n//! three\nfn a() {}\n");
        assert_eq!(found[0], strings(&["one\n"]), "{found:?}");
        assert_eq!(found[1], strings(&["two\n"]), "{found:?}");
        assert_eq!(found[2], strings(&["three\n"]), "{found:?}");
        // an ordinary comment between does not join either
        let found = rust_doc("/// one\n// plain\n/// two\nfn a() {}\n");
        assert_eq!(found[0], strings(&["one\n"]), "{found:?}");
        assert_eq!(found[1], strings(&["two\n"]), "{found:?}");
    }

    #[test]
    fn line_docs_keep_exactly_one_line_ending() {
        let found = rust_doc("/// one\r\n/// two\r\nfn a() {}\r\n");
        assert_eq!(found[0], strings(&["one\r\n", "two\r\n"]), "{found:?}");
        // the last line without a newline ends the file
        let found = rust_doc("/// last");
        assert_eq!(found[0], strings(&["last"]), "{found:?}");
        // an empty doc line contributes only its newline
        let found = rust_doc("///\n/// x\nfn a() {}\n");
        assert_eq!(found[0], strings(&["\n", "x\n"]), "{found:?}");
    }

    #[test]
    fn empty_and_edge_docs_do_not_read_past_their_text() {
        assert!(rust_doc("///")[0].is_empty());
        assert_eq!(rust_doc("/// ")[0], Vec::<String>::new());
        let rust = || tree_sitter_rust::LANGUAGE.into();
        // a star after the opening line's space is content, not a margin
        let found = block(Policy::Block, rust(), "/* * x */\nfn a() {}\n");
        assert_eq!(found[0], strings(&["* x "]), "{found:?}");
        // a margin star that is the whole last line
        let found = block(Policy::Block, rust(), "/*\n **/\nfn a() {}\n");
        assert_eq!(found[0], strings(&["\n"]), "{found:?}");
    }

    fn block(policy: Policy, language: tree_sitter::Language, source: &str) -> Vec<Vec<String>> {
        extract(policy, language, source, &|node| {
            node.kind() == "block_comment" || node.kind() == "comment"
        })
    }

    #[test]
    fn block_docs_drop_the_markers_and_leading_stars() {
        let rust = || tree_sitter_rust::LANGUAGE.into();
        let found = block(
            Policy::Block,
            rust(),
            "/** one\n * two\n *three\n   *\n */\nfn a() {}\n",
        );
        assert_eq!(
            found[0],
            strings(&["one\n", "two\n", "three\n", "\n", " "]),
            "{found:?}"
        );
        let found = block(Policy::Block, rust(), "/*! inner */\nfn a() {}\n");
        assert_eq!(found[0], strings(&["inner "]), "{found:?}");
        let found = block(Policy::Block, rust(), "/* plain\n  text */\nfn a() {}\n");
        assert_eq!(found[0], strings(&["plain\n", "  text "]), "{found:?}");
        let found = block(Policy::Block, rust(), "/**/\nfn a() {}\n");
        assert!(found[0].is_empty(), "{found:?}");
        let found = block(Policy::Block, rust(), "/***/\nfn a() {}\n");
        assert!(found[0].is_empty(), "{found:?}");
    }

    #[test]
    fn a_go_block_documents_only_the_declaration_that_follows_it() {
        let go = || tree_sitter_go::LANGUAGE.into();
        let adjacent = block(
            Policy::GoBlock,
            go(),
            "package p\n/*\ndoc\n*/\nfunc f() {}\n",
        );
        assert_eq!(adjacent[0], strings(&["\n", "doc\n"]), "{adjacent:?}");
        let gap = block(
            Policy::GoBlock,
            go(),
            "package p\n/*\ndoc\n*/\n\nfunc f() {}\n",
        );
        assert!(gap[0].is_empty(), "{gap:?}");
        let last = block(
            Policy::GoBlock,
            go(),
            "package p\nfunc f() {}\n/*\ndoc\n*/\n",
        );
        assert!(last[0].is_empty(), "{last:?}");
        // on the same line as the next declaration counts as adjacent
        let same = block(Policy::GoBlock, go(), "package p\n/* doc */ func f() {}\n");
        assert_eq!(same[0], strings(&["doc "]), "{same:?}");
    }

    fn python(source: &str) -> Vec<Vec<String>> {
        extract(
            Policy::Python,
            tree_sitter_python::LANGUAGE.into(),
            source,
            &|node| node.kind() == "string",
        )
    }

    #[test]
    fn python_docstrings_are_dedented_by_their_common_indent() {
        let found = python("def f():\n    \"\"\"one\n    two\n      three\n\n    \"\"\"\n");
        assert_eq!(
            found[0],
            strings(&["one\n", "two\n", "  three\n", "\n"]),
            "{found:?}"
        );
        let found = python("\"\"\"\n\tx\n  y\n\"\"\"\n");
        assert_eq!(found[0], strings(&["\n", "x\n", " y\n"]), "{found:?}");
    }

    #[test]
    fn python_only_triple_quoted_plain_strings_are_documentation() {
        for source in [
            "x = 'one'\n",
            "x = \"one\"\n",
            "x = f\"\"\"one\"\"\"\n",
            "x = b\"\"\"one\"\"\"\n",
        ] {
            assert!(python(source)[0].is_empty(), "{source:?}");
        }
        for (source, want) in [
            ("x = '''one'''\n", "one"),
            ("x = r\"\"\"one\"\"\"\n", "one"),
            ("x = R'''one'''\n", "one"),
            ("x = u\"\"\"one\"\"\"\n", "one"),
            ("x = U'''one'''\n", "one"),
        ] {
            assert_eq!(python(source)[0], strings(&[want]), "{source:?}");
        }
    }

    #[test]
    fn a_node_inside_an_already_extracted_group_is_skipped() {
        let source = "/// a\n/// b\nfn f() {}\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("language");
        let tree = parser.parse(source, None).expect("parse");
        let rope = Rope::from_str(source);
        let second = tree.root_node().named_child(1).expect("second comment");
        let mut seen = vec![Group {
            pattern: 3,
            start: 0,
            end: second.end_byte(),
        }];
        // another pattern's group does not hide it
        let again = Policy::RustLine
            .ranges(&rope, second, 0, &mut seen, &|| false)
            .expect("ranges");
        assert!(!again.is_empty());
        // its own pattern's group does, including at the group's exact bounds
        let mut seen = vec![Group {
            pattern: 0,
            start: second.start_byte(),
            end: second.end_byte(),
        }];
        assert!(Policy::RustLine
            .ranges(&rope, second, 0, &mut seen, &|| false)
            .expect("ranges")
            .is_empty());
        let mut seen = vec![Group {
            pattern: 0,
            start: second.start_byte() + 1,
            end: second.end_byte(),
        }];
        assert!(!Policy::RustLine
            .ranges(&rope, second, 0, &mut seen, &|| false)
            .expect("ranges")
            .is_empty());
        let mut seen = vec![Group {
            pattern: 0,
            start: 0,
            end: second.end_byte() - 1,
        }];
        assert!(!Policy::RustLine
            .ranges(&rope, second, 0, &mut seen, &|| false)
            .expect("ranges")
            .is_empty());
    }

    #[test]
    fn cancellation_stops_every_policy() {
        let source = "/// a\n/// b\nfn f() {}\n";
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("language");
        let tree = parser.parse(source, None).expect("parse");
        let rope = Rope::from_str(source);
        let node = tree.root_node().named_child(0).expect("comment");
        assert!(Policy::RustLine
            .ranges(&rope, node, 0, &mut Vec::new(), &|| true)
            .is_err());
    }

    #[test]
    fn ranges_carry_their_rows_and_columns() {
        let rope = Rope::from_str("ab\ncde\n");
        let mut out = Vec::new();
        push(&rope, 4, 6, &mut out);
        push(&rope, 3, 3, &mut out);
        push(&rope, 5, 4, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start_point.row, out[0].start_point.column), (1, 1));
        assert_eq!((out[0].end_point.row, out[0].end_point.column), (1, 3));
        assert!(whitespace_between(&rope, 2, 3));
        assert!(!whitespace_between(&rope, 1, 3));
    }
}
