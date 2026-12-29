//! SYN-2 contract tests (#351): AST text objects (`if`/`af`, `ic`/`ac`,
//! `ia`/`aa`, `i/`/`a/`) and structural motions (`]m`/`[m`/`]M`/`[M`) resolve
//! through the single pure `strop-grammar` resolver so preview and execute
//! observe identical byte ranges across single and multiple cursors.

use strop_core::Buffer;
use strop_grammar::{
    parse, plan_with_oracle, resolve_many_with_oracle, select_object_with_oracle, Parse,
    StructuralObject, StructuralOracle,
};

struct FixedOracle {
    functions: Vec<(usize, usize)>,
    function_inners: Vec<(usize, usize)>,
    classes: Vec<(usize, usize)>,
    class_inners: Vec<(usize, usize)>,
    args: Vec<(usize, usize)>,
    arg_inners: Vec<(usize, usize)>,
    comments: Vec<(usize, usize)>,
    comment_inners: Vec<(usize, usize)>,
}

impl FixedOracle {
    fn pick(spans: &[(usize, usize)], cursor: usize, count: usize) -> Option<(usize, usize)> {
        let mut enclosing: Vec<_> = spans
            .iter()
            .copied()
            .filter(|&(s, e)| s <= cursor && cursor < e)
            .collect();
        enclosing.sort_by_key(|&(s, e)| (e - s, std::cmp::Reverse(s)));
        enclosing.get(count.max(1) - 1).copied()
    }
}

impl StructuralOracle for FixedOracle {
    fn object_range(
        &self,
        object: StructuralObject,
        inner: bool,
        cursor: usize,
        count: usize,
    ) -> Option<(usize, usize)> {
        let spans = match (object, inner) {
            (StructuralObject::Function, false) => &self.functions,
            (StructuralObject::Function, true) => &self.function_inners,
            (StructuralObject::Class, false) => &self.classes,
            (StructuralObject::Class, true) => &self.class_inners,
            (StructuralObject::Argument, false) => &self.args,
            (StructuralObject::Argument, true) => &self.arg_inners,
            (StructuralObject::Comment, false) => &self.comments,
            (StructuralObject::Comment, true) => &self.comment_inners,
        };
        Self::pick(spans, cursor, count)
    }

    fn function_motion(
        &self,
        backward: bool,
        end: bool,
        cursor: usize,
        count: usize,
    ) -> Option<usize> {
        let mut positions: Vec<usize> = self
            .functions
            .iter()
            .map(|&(s, e)| if end { e.saturating_sub(1) } else { s })
            .collect();
        positions.sort_unstable();
        if backward {
            positions
                .into_iter()
                .rev()
                .filter(|&p| p < cursor)
                .nth(count.max(1) - 1)
        } else {
            positions
                .into_iter()
                .filter(|&p| p > cursor)
                .nth(count.max(1) - 1)
        }
    }
}

fn fixture() -> (Buffer, FixedOracle, &'static str) {
    let text = "\
// doc
struct S { x: i32 }
fn f(a: i32, b: i32) { a + b }
fn g(c: i32, d: i32) { c - d }
";
    let span = |needle: &str| {
        let s = text.find(needle).unwrap();
        (s, s + needle.len())
    };
    let oracle = FixedOracle {
        comments: vec![span("// doc")],
        comment_inners: vec![span("doc")],
        classes: vec![span("struct S { x: i32 }")],
        class_inners: vec![span("x: i32")],
        functions: vec![
            span("fn f(a: i32, b: i32) { a + b }"),
            span("fn g(c: i32, d: i32) { c - d }"),
        ],
        function_inners: vec![span("a + b"), span("c - d")],
        args: vec![
            span("a: i32, "),
            span(", b: i32"),
            span("c: i32, "),
            span(", d: i32"),
        ],
        arg_inners: vec![
            span("a: i32"),
            span("b: i32"),
            span("c: i32"),
            span("d: i32"),
        ],
    };
    (Buffer::from_text(text), oracle, text)
}

#[test]
fn preview_equals_execute_for_every_ast_object_and_multicursor() {
    let (buf, oracle, text) = fixture();

    // Every AST object parses and resolves identically across preview
    // (resolve_many_with_oracle) and execute (plan_with_oracle).
    let cases = [
        (
            "daf",
            vec![text.find("a + b").unwrap(), text.find("c - d").unwrap()],
        ),
        (
            "dif",
            vec![text.find("a + b").unwrap(), text.find("c - d").unwrap()],
        ),
        ("dac", vec![text.find("x: i32").unwrap()]),
        ("dic", vec![text.find("x: i32").unwrap()]),
        (
            "daa",
            vec![text.find("a: i32").unwrap(), text.find("c: i32").unwrap()],
        ),
        (
            "dia",
            vec![text.find("b: i32").unwrap(), text.find("d: i32").unwrap()],
        ),
        ("da/", vec![text.find("doc").unwrap()]),
        ("di/", vec![text.find("doc").unwrap()]),
        ("d]m", vec![0]),
        ("d]M", vec![0]),
        ("d[m", vec![text.find("fn g").unwrap()]),
        ("d[M", vec![text.find("fn g").unwrap()]),
    ];

    for (keys, cursors) in cases {
        let Parse::Complete(cmd) = parse(keys) else {
            panic!("{keys} failed to parse");
        };
        assert!(cmd.is_structural(), "{keys} must be marked structural");
        let preview = resolve_many_with_oracle(&buf, &cursors, &cmd, Some(&oracle))
            .expect("preview resolution");
        let plan = plan_with_oracle(&buf, &cursors, &cmd, Some(&oracle))
            .expect("execute plan")
            .expect("non-empty plan");
        let preview_ranges: Vec<_> = preview
            .iter()
            .filter_map(|r| r.as_ref().map(|r| r.range))
            .collect();
        let execute_ranges: Vec<_> = plan.targets.iter().map(|t| t.range).collect();
        assert_eq!(
            preview_ranges, execute_ranges,
            "preview != execute for {keys}"
        );
        assert_eq!(
            execute_ranges.len(),
            cursors.len(),
            "multi-cursor count for {keys}"
        );
    }

    // Visual selection of AST object covers the exact same bytes.
    let Parse::Complete(af) = parse("af") else {
        panic!("af parse");
    };
    let cursor = text.find("a + b").unwrap();
    let visual =
        select_object_with_oracle(&buf, cursor, cursor, &af, Some(&oracle)).expect("visual af");
    let expected_start = text.find("fn f").unwrap();
    let expected_end = expected_start + "fn f(a: i32, b: i32) { a + b }".len() - 1;
    assert_eq!(
        (visual.anchor, visual.head, visual.linewise),
        (expected_start, expected_end, false)
    );

    // Without an oracle, AST objects cleanly return None (no panic).
    let Parse::Complete(daf) = parse("daf") else {
        panic!("daf parse");
    };
    assert!(plan_with_oracle(&buf, &[cursor], &daf, None)
        .unwrap()
        .is_none());
}
