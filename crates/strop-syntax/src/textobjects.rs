//! Structural text objects, function motions, and syntax-node expansion
//! over a resident [`SyntaxTree`] (#351).
//!
//! Pure CPU reads over `&SyntaxTree` + `&Rope` + `&Queries`: no I/O, no
//! full-buffer `String` materialization.

use ropey::Rope;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Node, QueryCursor, TextProvider};

use crate::{Queries, SyntaxTree};

/// The structural text object categories resolved from per-language
/// `textobjects.scm` queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextObjectKind {
    Function,
    Class,
    Parameter,
    Comment,
}

impl TextObjectKind {
    fn capture_name(self, inner: bool) -> &'static str {
        match (self, inner) {
            (TextObjectKind::Function, true) => "function.inner",
            (TextObjectKind::Function, false) => "function.outer",
            (TextObjectKind::Class, true) => "class.inner",
            (TextObjectKind::Class, false) => "class.outer",
            (TextObjectKind::Parameter, true) => "parameter.inner",
            (TextObjectKind::Parameter, false) => "parameter.outer",
            (TextObjectKind::Comment, _) => "comment.outer",
        }
    }
}

struct RopeText<'a>(&'a Rope);

impl<'a> TextProvider<&'a [u8]> for RopeText<'a> {
    type I = RopeChunkIter<'a>;

    fn text(&mut self, node: Node<'_>) -> Self::I {
        RopeChunkIter {
            rope: self.0,
            pos: node.start_byte().min(self.0.len_bytes()),
            end: node.end_byte().min(self.0.len_bytes()),
        }
    }
}

struct RopeChunkIter<'a> {
    rope: &'a Rope,
    pos: usize,
    end: usize,
}

impl<'a> Iterator for RopeChunkIter<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.end {
            return None;
        }
        let (chunk, start, _, _) = self.rope.chunk_at_byte(self.pos);
        let from = self.pos.saturating_sub(start);
        let available = chunk.len().saturating_sub(from);
        let take = available.min(self.end.saturating_sub(self.pos));
        if take == 0 {
            return None;
        }
        self.pos = self.pos.saturating_add(take);
        Some(&chunk.as_bytes()[from..from + take])
    }
}

/// Resolve the `count`-th enclosing structural text object around `cursor`
/// as an exclusive byte range `(start, end)` (`start <= end <= rope.len_bytes()`).
pub fn object_range(
    tree: &SyntaxTree,
    rope: &Rope,
    queries: &Queries,
    kind: TextObjectKind,
    inner: bool,
    cursor: usize,
    count: usize,
) -> Option<(usize, usize)> {
    let compiled = queries.compiled(tree.language())?;
    let query = compiled.textobjects.as_ref()?;
    let target = kind.capture_name(inner);
    let capture_idx = query.capture_index_for_name(target)?;
    let len = rope.len_bytes();
    let cursor = cursor.min(len);

    let mut raw: Vec<(usize, usize)> = Vec::new();
    let mut query_cursor = QueryCursor::new();
    let mut matches = query_cursor.matches(query, tree.root_node(), RopeText(rope));
    while let Some(m) = matches.next() {
        for cap in m.captures {
            if cap.index != capture_idx {
                continue;
            }
            let node = cap.node;
            let start = node.start_byte().min(len);
            let end = node.end_byte().min(len);
            if start >= end {
                continue;
            }
            let adjusted = match (kind, inner) {
                (TextObjectKind::Function | TextObjectKind::Class, true) => {
                    trim_block_delimiters(rope, start, end)
                }
                (TextObjectKind::Parameter, false) => {
                    absorb_parameter_comma(rope, node, start, end)
                }
                _ => (start, end),
            };
            if adjusted.0 <= adjusted.1 {
                raw.push(adjusted);
            }
        }
    }

    if kind == TextObjectKind::Comment {
        raw = merge_contiguous_comments(rope, raw);
        if inner {
            raw = raw
                .into_iter()
                .filter_map(|(s, e)| trim_comment_markers(rope, s, e))
                .collect();
        }
    }

    if raw.is_empty() {
        return None;
    }

    // First prefer candidates enclosing the cursor.
    let mut enclosing: Vec<(usize, usize)> = raw
        .iter()
        .copied()
        .filter(|&(s, e)| s <= cursor && cursor < e)
        .collect();
    // If cursor sits right at a capture's end (e.g. EOF or single-byte line end),
    // allow inclusive end matching when nothing strictly encloses it.
    if enclosing.is_empty() {
        enclosing = raw
            .iter()
            .copied()
            .filter(|&(s, e)| s <= cursor && cursor <= e)
            .collect();
    }

    let step = count.max(1).saturating_sub(1);
    if !enclosing.is_empty() {
        // Innermost first (shortest span, then latest start).
        enclosing.sort_by_key(|&(s, e)| (e.saturating_sub(s), std::cmp::Reverse(s)));
        enclosing.dedup();
        return enclosing.get(step).copied();
    }

    // Otherwise fall back to the next candidate starting at or after cursor
    // (matches Vim/Helix text-object forward-seek behavior).
    let mut ahead: Vec<(usize, usize)> = raw.into_iter().filter(|&(s, _)| s >= cursor).collect();
    ahead.sort_by_key(|&(s, e)| (s, e.saturating_sub(s)));
    ahead.dedup();
    ahead.get(step).copied()
}

/// Resolve `]m` / `[m` (function start) and `]M` / `[M` (function end).
pub fn function_motion(
    tree: &SyntaxTree,
    rope: &Rope,
    queries: &Queries,
    backward: bool,
    end: bool,
    cursor: usize,
    count: usize,
) -> Option<usize> {
    let compiled = queries.compiled(tree.language())?;
    let query = compiled.textobjects.as_ref()?;
    let capture_idx = query.capture_index_for_name("function.outer")?;
    let len = rope.len_bytes();
    let cursor = cursor.min(len);

    let mut positions: Vec<usize> = Vec::new();
    let mut query_cursor = QueryCursor::new();
    let mut matches = query_cursor.matches(query, tree.root_node(), RopeText(rope));
    while let Some(m) = matches.next() {
        for cap in m.captures {
            if cap.index != capture_idx {
                continue;
            }
            let s = cap.node.start_byte().min(len);
            let e = cap.node.end_byte().min(len);
            if s >= e {
                continue;
            }
            let pos = if end {
                floor_char_boundary(rope, e.saturating_sub(1))
            } else {
                s
            };
            positions.push(pos);
        }
    }
    positions.sort_unstable();
    positions.dedup();

    let count = count.max(1);
    if backward {
        let mut iter = positions.into_iter().rev().filter(|&p| p < cursor);
        let mut target = None;
        for _ in 0..count {
            match iter.next() {
                Some(pos) => target = Some(pos),
                None => break,
            }
        }
        target
    } else {
        let mut iter = positions.into_iter().filter(|&p| p > cursor);
        let mut target = None;
        for _ in 0..count {
            match iter.next() {
                Some(pos) => target = Some(pos),
                None => break,
            }
        }
        target
    }
}

/// Expand the exclusive byte span `(start, end)` (`start <= end`) to the
/// smallest strictly enclosing named AST node.
pub fn expand_node(tree: &SyntaxTree, start: usize, end: usize) -> Option<(usize, usize)> {
    let root = tree.root_node();
    let max_end = root.end_byte();
    let start = start.min(max_end);
    let end = end.min(max_end).max(start);
    let mut node = root.descendant_for_byte_range(start, end)?;
    loop {
        if node.is_named() {
            let (ns, ne) = (node.start_byte(), node.end_byte());
            if ns <= start && ne >= end && (ns < start || ne > end) {
                return Some((ns, ne));
            }
        }
        node = node.parent()?;
    }
}

/// Fallback shrink when no expansion stack is recorded: find the first named
/// child strictly smaller than `(start, end)` covering the range's start.
pub fn shrink_node(tree: &SyntaxTree, start: usize, end: usize) -> Option<(usize, usize)> {
    let root = tree.root_node();
    let max_end = root.end_byte();
    let start = start.min(max_end);
    let end = end.min(max_end).max(start);
    let mut node = root.descendant_for_byte_range(start, end)?;
    while !node.is_named() {
        node = node.parent()?;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let (cs, ce) = (child.start_byte(), child.end_byte());
        if cs >= start && ce <= end && (cs > start || ce < end) && cs < ce {
            return Some((cs, ce));
        }
    }
    None
}

/// Strip surrounding `{` / `}` (and a single leading newline or outer spaces on
/// single-line blocks) for `@function.inner` / `@class.inner` block captures so
/// `dif` / `dic` targets the body inside braces, not the braces themselves.
fn trim_block_delimiters(rope: &Rope, start: usize, end: usize) -> (usize, usize) {
    if end.saturating_sub(start) < 2 {
        return (start, end);
    }
    let open = rope.byte(start);
    let close = rope.byte(end - 1);
    if !matches!((open, close), (b'{', b'}') | (b'(', b')')) {
        return (start, end);
    }
    let mut inner_start = start + 1;
    let mut inner_end = end - 1;

    // Multi-line block: trim the newline right after `{` and trailing indent on `}`'s line.
    if inner_start < inner_end && rope.byte(inner_start) == b'\r' {
        inner_start += 1;
    }
    if inner_start < inner_end && rope.byte(inner_start) == b'\n' {
        inner_start += 1;
        while inner_end > inner_start && matches!(rope.byte(inner_end - 1), b' ' | b'\t') {
            inner_end -= 1;
        }
    } else {
        // Single-line `{ x }` -> trim single padding space inside braces if present.
        while inner_start < inner_end && matches!(rope.byte(inner_start), b' ' | b'\t') {
            inner_start += 1;
        }
        while inner_end > inner_start && matches!(rope.byte(inner_end - 1), b' ' | b'\t') {
            inner_end -= 1;
        }
    }
    if inner_start <= inner_end {
        (inner_start, inner_end)
    } else {
        (start + 1, start + 1)
    }
}

/// For `aa` (`@parameter.outer`), absorb a trailing `,` + horizontal whitespace
/// (or a leading `,` + whitespace when the parameter is the last item in its
/// list) so `daa` leaves syntactically valid code.
fn absorb_parameter_comma(rope: &Rope, node: Node<'_>, start: usize, end: usize) -> (usize, usize) {
    let len = rope.len_bytes();
    let parent_start = node.parent().map_or(0, |p| p.start_byte());
    let parent_end = node.parent().map_or(len, |p| p.end_byte().min(len));

    // Check for a trailing comma after `end` within the parent list.
    let mut p = end;
    while p < parent_end && matches!(rope.byte(p), b' ' | b'\t') {
        p += 1;
    }
    if p < parent_end && rope.byte(p) == b',' {
        p += 1;
        while p < parent_end && matches!(rope.byte(p), b' ' | b'\t') {
            p += 1;
        }
        return (start, p);
    }

    // Otherwise check for a leading comma before `start` within the parent list.
    let mut q = start;
    while q > parent_start && matches!(rope.byte(q - 1), b' ' | b'\t' | b'\n' | b'\r') {
        q -= 1;
    }
    if q > parent_start && rope.byte(q - 1) == b',' {
        q -= 1;
        return (q, end);
    }

    (start, end)
}

/// Merge adjacent single-line comments separated only by one line break and
/// horizontal indentation so `a/` / `i/` selects a contiguous comment block.
fn merge_contiguous_comments(rope: &Rope, mut spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if spans.len() <= 1 {
        return spans;
    }
    spans.sort_unstable();
    spans.dedup();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
            if only_single_line_gap(rope, last.1, s) {
                last.1 = e;
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

fn only_single_line_gap(rope: &Rope, from: usize, to: usize) -> bool {
    let mut newlines = 0usize;
    let mut i = from;
    while i < to {
        match rope.byte(i) {
            b' ' | b'\t' | b'\r' => {}
            b'\n' => {
                newlines += 1;
                if newlines > 1 {
                    return false;
                }
            }
            _ => return false,
        }
        i += 1;
    }
    newlines <= 1
}

/// Strip leading comment delimiter tokens (`///`, `//!`, `//`, `#`, `--`, `/*`..`*/`)
/// for `i/` (`@comment.inner`).
fn trim_comment_markers(rope: &Rope, start: usize, end: usize) -> Option<(usize, usize)> {
    if start >= end {
        return None;
    }
    let slice = rope.byte_slice(start..end);
    let text: String = slice.chunks().collect();
    let mut rel_start = 0usize;
    let mut rel_end = text.len();

    if text.starts_with("/*") && text.ends_with("*/") && text.len() >= 4 {
        rel_start = 2;
        rel_end = text.len() - 2;
        while rel_start < rel_end && matches!(text.as_bytes()[rel_start], b' ' | b'\t') {
            rel_start += 1;
        }
        while rel_end > rel_start && matches!(text.as_bytes()[rel_end - 1], b' ' | b'\t') {
            rel_end -= 1;
        }
    } else {
        for prefix in ["///", "//!", "//", "--", "#"] {
            if text.starts_with(prefix) {
                rel_start = prefix.len();
                if text.as_bytes().get(rel_start) == Some(&b' ') {
                    rel_start += 1;
                }
                break;
            }
        }
    }
    if rel_start >= rel_end {
        return Some((start + rel_start, start + rel_start));
    }
    Some((start + rel_start, start + rel_end))
}

fn floor_char_boundary(rope: &Rope, mut byte: usize) -> usize {
    let len = rope.len_bytes();
    byte = byte.min(len);
    if byte == len {
        return byte;
    }
    while byte > 0 && (rope.byte(byte) & 0xC0) == 0x80 {
        byte -= 1;
    }
    byte
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::languages::LanguageId;
    use crate::Highlighter;
    use strop_core::id::BufferRevision;

    fn parse(lang: LanguageId, src: &str) -> (Rope, SyntaxTree) {
        let rope = Rope::from_str(src);
        let mut h = Highlighter::for_language(lang, Queries::shared_for_tests())
            .expect("language highlighter");
        let rev = BufferRevision::new(1);
        let tree = h
            .parse_sync(&rope, rev)
            .expect("sync parse")
            .expect("syntax tree");
        (rope, tree)
    }

    #[test]
    fn rust_function_class_parameter_comment_and_motions() {
        let src = "\
// first line
// second line
struct Point {
    x: i32,
    y: i32,
}

fn add(a: i32, b: i32) -> i32 {
    a + b
}

fn sub(a: i32, b: i32) -> i32 {
    a - b
}
";
        let (rope, tree) = parse(LanguageId::Rust, src);
        let q = Queries::shared_for_tests();

        // Contiguous comment block a/ and i/
        let (cs, ce) =
            object_range(&tree, &rope, q, TextObjectKind::Comment, false, 3, 1).expect("a/");
        assert_eq!(&src[cs..ce], "// first line\n// second line");
        let (ics, ice) =
            object_range(&tree, &rope, q, TextObjectKind::Comment, true, 3, 1).expect("i/");
        assert_eq!(&src[ics..ice], "first line\n// second line");

        // Class ac and ic
        let struct_pos = src.find("x: i32").unwrap();
        let (acs, ace) =
            object_range(&tree, &rope, q, TextObjectKind::Class, false, struct_pos, 1).expect("ac");
        assert!(src[acs..ace].starts_with("struct Point"));
        assert!(src[acs..ace].ends_with('}'));
        let (ics, ice) =
            object_range(&tree, &rope, q, TextObjectKind::Class, true, struct_pos, 1).expect("ic");
        assert!(!src[ics..ice].starts_with('{'));
        assert!(src[ics..ice].contains("x: i32,"));

        // Function af and if
        let body_pos = src.find("a + b").unwrap();
        let (afs, afe) = object_range(
            &tree,
            &rope,
            q,
            TextObjectKind::Function,
            false,
            body_pos,
            1,
        )
        .expect("af");
        assert_eq!(
            &src[afs..afe],
            "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}"
        );
        let (ifs, ife) =
            object_range(&tree, &rope, q, TextObjectKind::Function, true, body_pos, 1).expect("if");
        assert_eq!(&src[ifs..ife], "    a + b\n");

        // Parameter ia and aa (first param absorbs trailing `, `, last absorbs leading `,`)
        let a_pos = src.find("a: i32").unwrap();
        let (ias, iae) = object_range(&tree, &rope, q, TextObjectKind::Parameter, true, a_pos, 1)
            .expect("ia first");
        assert_eq!(&src[ias..iae], "a: i32");
        let (aas, aae) = object_range(&tree, &rope, q, TextObjectKind::Parameter, false, a_pos, 1)
            .expect("aa first");
        assert_eq!(&src[aas..aae], "a: i32, ");

        let b_pos = src.find("b: i32").unwrap();
        let (aas2, aae2) =
            object_range(&tree, &rope, q, TextObjectKind::Parameter, false, b_pos, 1)
                .expect("aa last");
        assert_eq!(&src[aas2..aae2], ", b: i32");

        // Function motions ]m / [m / ]M / [M
        let add_start = src.find("fn add").unwrap();
        let sub_start = src.find("fn sub").unwrap();
        let add_end = src.find("a + b\n}").unwrap() + "a + b\n".len();
        assert_eq!(
            function_motion(&tree, &rope, q, false, false, 0, 1),
            Some(add_start)
        );
        assert_eq!(
            function_motion(&tree, &rope, q, false, false, add_start, 1),
            Some(sub_start)
        );
        assert_eq!(
            function_motion(&tree, &rope, q, true, false, sub_start, 1),
            Some(add_start)
        );
        assert_eq!(
            function_motion(&tree, &rope, q, false, true, 0, 1),
            Some(add_end)
        );
    }

    #[test]
    fn expand_and_shrink_walk_syntax_tree() {
        let src = "fn demo(x: i32) -> i32 { x + 1 }\n";
        let (rope, tree) = parse(LanguageId::Rust, src);
        let _ = rope;
        let x_pos = src.find("x + 1").unwrap();
        let (s1, e1) = expand_node(&tree, x_pos, x_pos + 1).expect("grow to binary_expression");
        assert_eq!(&src[s1..e1], "x + 1");
        let (s2, e2) = expand_node(&tree, s1, e1).expect("grow to block");
        assert_eq!(&src[s2..e2], "{ x + 1 }");
        let (s3, e3) = expand_node(&tree, s2, e2).expect("grow to function_item");
        assert_eq!(&src[s3..e3], "fn demo(x: i32) -> i32 { x + 1 }");
        // Fallback shrink from block returns inner expression
        let (ss, se) = shrink_node(&tree, s2, e2).expect("shrink block");
        assert_eq!(&src[ss..se], "x + 1");
    }

    #[test]
    fn python_javascript_go_textobjects_resolve() {
        let q = Queries::shared_for_tests();

        let py = "class Box:\n    def get(self, idx):\n        return idx\n";
        let (rope, tree) = parse(LanguageId::Python, py);
        let pos = py.find("return").unwrap();
        let (fs, fe) =
            object_range(&tree, &rope, q, TextObjectKind::Function, false, pos, 1).expect("py af");
        assert!(py[fs..fe].starts_with("def get"));
        let (cs, ce) =
            object_range(&tree, &rope, q, TextObjectKind::Class, false, pos, 1).expect("py ac");
        assert!(py[cs..ce].starts_with("class Box"));

        let js = "function greet(name, loud) { return name; }\n";
        let (rope, tree) = parse(LanguageId::JavaScript, js);
        let pos = js.find("name").unwrap();
        let (as_, ae) =
            object_range(&tree, &rope, q, TextObjectKind::Parameter, false, pos, 1).expect("js aa");
        assert_eq!(&js[as_..ae], "name, ");

        let go = "package main\nfunc sum(a int, b int) int {\n\treturn a + b\n}\n";
        let (rope, tree) = parse(LanguageId::Go, go);
        let pos = go.find("return").unwrap();
        let (fs, fe) =
            object_range(&tree, &rope, q, TextObjectKind::Function, false, pos, 1).expect("go af");
        assert!(go[fs..fe].starts_with("func sum"));
    }
}
