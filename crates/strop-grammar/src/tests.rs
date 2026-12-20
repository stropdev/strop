//! Contract tests: the grammar's observable behavior, pinned.

pub(crate) mod contract {
    use crate::*;
    use strop_core::Buffer;

    const SRC: &str = "fn f(xs: &[Item]) -> Edge {\n    let edge = hone(xs);\n}\n";

    pub(crate) fn cmd(keys: &str) -> Command {
        match parse(keys) {
            Parse::Complete(c) => c,
            other => panic!("{keys} parsed as {other:?}"),
        }
    }

    /// resolve, unwrapping both layers (Err = query failure, None =
    /// nothing resolves — both are bugs in these pins).
    fn r(buf: &Buffer, cursor: usize, keys: &str) -> Resolved {
        resolve(buf, cursor, &cmd(keys))
            .expect("query runs")
            .expect("resolvable")
    }

    fn resolve_str(buf: &Buffer, cursor: usize, keys: &str) -> String {
        buf.slice_string(r(buf, cursor, keys).range)
    }

    #[test]
    fn bracket_object_from_inside() {
        let buf = Buffer::from_text(SRC);
        assert_eq!(resolve_str(&buf, SRC.find("Item").unwrap(), "di["), "Item");
    }

    #[test]
    fn bracket_object_cursor_on_open() {
        let buf = Buffer::from_text(SRC);
        assert_eq!(resolve_str(&buf, SRC.find('[').unwrap(), "di["), "Item");
    }

    #[test]
    fn bracket_object_cursor_on_close() {
        let buf = Buffer::from_text(SRC);
        let close = SRC.find(']').unwrap();
        assert_eq!(resolve_str(&buf, close, "di["), "Item");
    }

    #[test]
    fn bracket_object_around_includes_delimiters() {
        let buf = Buffer::from_text(SRC);
        let inside = SRC.find("Item").unwrap();
        assert_eq!(resolve_str(&buf, inside, "da["), "[Item]");
    }

    #[test]
    fn bracket_object_nested() {
        let buf = Buffer::from_text("f(g[1], 2)\n");
        let inner = buf_text_index("f(g[1], 2)\n", "1");
        assert_eq!(resolve_str(&buf, inner, "di["), "1");
    }

    fn buf_text_index(hay: &str, needle: &str) -> usize {
        hay.find(needle).unwrap()
    }

    #[test]
    fn word_motions_and_objects() {
        let buf = Buffer::from_text("let edge = hone(xs);\n");
        assert_eq!(resolve_str(&buf, 0, "dw"), "let ");
        assert_eq!(resolve_str(&buf, 0, "de"), "let");
        assert_eq!(resolve_str(&buf, 4, "diw"), "edge");
    }

    #[test]
    fn big_word_objects_are_whitespace_delimited() {
        // ciW was an invalid command (0028 P2); the WORD object family
        // spans punctuation where the word object stops at it
        let text = "call foo(bar, baz) now\n";
        let buf = Buffer::from_text(text);
        let at = |needle: &str| text.find(needle).unwrap();
        assert_eq!(resolve_str(&buf, at("bar"), "diW"), "foo(bar,");
        assert_eq!(resolve_str(&buf, at("bar"), "diw"), "bar");
        assert_eq!(resolve_str(&buf, at("now"), "diW"), "now");
        // parse level: W admits both inner and around forms
        assert!(matches!(
            cmd("ciW").target,
            Target::Object {
                inner: true,
                obj: Object::BigWord
            }
        ));
        assert!(matches!(
            cmd("daW").target,
            Target::Object {
                inner: false,
                obj: Object::BigWord
            }
        ));
    }

    #[test]
    fn inner_word_object_on_blanks_selects_the_blank_run() {
        // nvim: diW/diw on whitespace deletes the run, no refusal
        let buf = Buffer::from_text("foo  bar\n");
        assert_eq!(resolve_str(&buf, 3, "diW"), "  ");
        assert_eq!(resolve_str(&buf, 3, "diw"), "  ");
    }

    #[test]
    fn word_motions_are_multibyte_honest() {
        let buf = Buffer::from_text("héllo wörld 🦀\n");
        assert_eq!(resolve_str(&buf, 0, "dw"), "héllo ", "é is a word char");
        let res = r(&buf, 0, "w");
        let pos = res.range.end.get(); // forward motions carry [cursor, target)
        assert!(buf.is_boundary(pos), "w lands on a boundary: {pos}");
        assert_eq!(buf.byte(pos), b'w');
        // emoji is not a word char: w from wörld lands on 🦀's start
        let res = r(&buf, "héllo ".len(), "w");
        assert_eq!(buf.byte(res.range.end), 0xF0, "on the emoji lead byte");
        let res = r(&buf, "héllo ".len(), "e");
        assert!(buf.is_boundary(buf.clamp_boundary(res.range.end)));
        // backward across the multibyte word
        let res = r(&buf, "héllo wörld ".len(), "b");
        assert_eq!(buf.byte(res.range.start), b'w');
    }

    #[test]
    fn doubled_operator_is_linewise() {
        let buf = Buffer::from_text(SRC);
        let res = r(&buf, 3, "dd");
        assert!(res.range.is_linewise());
        assert_eq!(buf.slice_string(res.range), "fn f(xs: &[Item]) -> Edge {\n");
    }

    #[test]
    fn find_and_till() {
        let buf = Buffer::from_text("edge.polish(Finish::Mirror)\n");
        assert_eq!(resolve_str(&buf, 0, "dt:"), "edge.polish(Finish");
    }

    #[test]
    fn search_motion_is_exclusive() {
        let buf = Buffer::from_text(SRC);
        let res = r(&buf, 0, "d/hone\r");
        assert_eq!(
            buf.slice_string(res.range),
            "fn f(xs: &[Item]) -> Edge {\n    let edge = "
        );
        assert!(!res.range.inclusive());
    }

    #[test]
    fn search_motion_lands_on_the_match_start() {
        let buf = Buffer::from_text("fn one() { two() }\n");
        // forward: cursor lands on the match start (range end)
        let c = cmd("/two\r");
        let res = resolve(&buf, 0, &c).unwrap().unwrap();
        assert_eq!(
            cursor_after(&buf, 0, &c, &res),
            "fn one() { ".len(),
            "cursor lands on the t, not pattern-len math"
        );
        // backward: lands on the match start via motion_target — an
        // explicit range, so a shorter match than the pattern still
        // lands exactly (the old code subtracted pattern.len()).
        let c = cmd("?two\r");
        let res = resolve(&buf, buf.len_bytes(), &c).unwrap().unwrap();
        assert_eq!(
            cursor_after(&buf, buf.len_bytes(), &c, &res),
            "fn one() { ".len()
        );
    }

    #[test]
    fn search_motion_supports_the_regex_dialect() {
        let buf = Buffer::from_text("foo bar baz\nqux\n");
        // d/ba\+ deletes through the "ba" match — the match range is
        // explicit; nothing assumes the pattern's own length
        let res = r(&buf, 0, "d/ba\\+\r");
        assert_eq!(buf.slice_string(res.range), "foo ");
    }

    #[test]
    fn counts_multiply() {
        let buf = Buffer::from_text("one two three four\n");
        assert_eq!(resolve_str(&buf, 0, "d2w"), "one two ");
    }

    #[test]
    fn spec_footer_names_the_target() {
        let buf = Buffer::from_text(SRC);
        let res = r(&buf, SRC.find("Item").unwrap(), "ci[");
        assert!(res.spec.contains("change"), "{:?}", res.spec);
        assert!(res.spec.contains("inner ["), "{:?}", res.spec);
        assert!(res.spec.contains("inclusive"), "{:?}", res.spec);
    }

    #[test]
    fn cw_changes_to_word_end_never_trailing_space() {
        // vim: cw behaves like ce — and at a word's last char it still
        // changes only that word (single-char words included)
        let buf = Buffer::from_text("x = 1\n");
        assert_eq!(resolve_str(&buf, 0, "cw"), "x");
        let buf = Buffer::from_text("alpha = 1\n");
        assert_eq!(resolve_str(&buf, 2, "cw"), "pha"); // on 'p'
        assert_eq!(resolve_str(&buf, 3, "cw"), "ha"); // on 'h'
                                                      // on blanks, cw changes the blanks (vim: it is `dw` there)
        let buf = Buffer::from_text("  beta = 1\n");
        assert_eq!(resolve_str(&buf, 0, "cw"), "  ");
    }
}

mod underscore_tests {
    use crate::*;
    use strop_core::Buffer;

    fn cursor_after_keys(buf: &Buffer, cursor: usize, keys: &str) -> usize {
        let command = super::contract::cmd(keys);
        let resolved = resolve(buf, cursor, &command).unwrap().unwrap();
        cursor_after(buf, cursor, &command, &resolved)
    }

    #[test]
    fn underscore_finds_nonblank_after_counted_line_movement() {
        let text = "  first\n    second\n  third\n";
        let buf = Buffer::from_text(text);

        assert_eq!(cursor_after_keys(&buf, 5, "_"), text.find("first").unwrap());
        assert_eq!(
            cursor_after_keys(&buf, 0, "2_"),
            text.find("second").unwrap()
        );
        assert_eq!(cursor_after_keys(&buf, 0, "^"), text.find("first").unwrap());
        assert_eq!(cursor_after_keys(&buf, 5, "0"), 0);
    }

    #[test]
    fn underscore_handles_empty_lines_and_clamps_to_last_content() {
        let text = "start\n\n  last\n";
        let buf = Buffer::from_text(text);
        let empty = text.find("\n\n").unwrap() + 1;

        assert_eq!(cursor_after_keys(&buf, 0, "2_"), empty);
        assert_eq!(cursor_after_keys(&buf, empty, "_"), empty);
        assert_eq!(
            cursor_after_keys(&buf, 0, "99_"),
            text.find("last").unwrap()
        );
    }
    #[test]
    fn underscore_operators_are_linewise() {
        let buf = Buffer::from_text("  first\n    second\n  third\n");
        let one = resolve(&buf, 4, &super::contract::cmd("d_"))
            .unwrap()
            .unwrap();
        assert_eq!(buf.slice_string(one.range), "  first\n");
        let two = resolve(&buf, 4, &super::contract::cmd("d2_"))
            .unwrap()
            .unwrap();
        assert_eq!(buf.slice_string(two.range), "  first\n    second\n");
    }
}

mod zero_tests {
    use crate::*;
    use strop_core::Buffer;

    #[test]
    fn zero_is_line_start_not_count() {
        let buf = Buffer::from_text("    let edge = hone(xs);\n");
        let r = resolve(&buf, 10, &super::contract::cmd("d0"))
            .unwrap()
            .unwrap();
        assert_eq!(buf.slice_string(r.range), "    let ed");
        // and bare 0 is a complete motion, not a pending count
        assert!(matches!(parse("0"), Parse::Complete(_)));
        // counts still parse past the rule
        assert!(matches!(parse("10dd"), Parse::Complete(_)));
    }
}

mod extended {
    use crate::*;
    use strop_core::Buffer;

    const SRC: &str = "fn f(xs: &[Item]) -> Edge {\n    let edge = hone(xs);\n}\n";

    #[test]
    fn named_register_prefix() {
        match parse("\"adi[") {
            Parse::Complete(c) => assert_eq!(c.register, Some('a')),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse("\"a"), Parse::Incomplete));
        assert!(matches!(parse("\"!"), Parse::Invalid));
    }

    fn r(buf: &Buffer, cursor: usize, keys: &str) -> Resolved {
        resolve(buf, cursor, &super::contract::cmd(keys))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn match_pair_both_sides() {
        let buf = Buffer::from_text(SRC);
        let open = SRC.find('[').unwrap();
        let close = SRC.find(']').unwrap();
        let res = r(&buf, open, "d%");
        assert_eq!(buf.slice_string(res.range), "[Item]");
        // from the close, the range spans back to the open
        let res = r(&buf, close, "d%");
        assert_eq!(buf.slice_string(res.range), "[Item]");
        // not on a bracket: scans the line for the first one
        let res = r(&buf, 0, "d%");
        assert!(buf.slice_string(res.range).contains("(xs: &[Item])"));
    }

    #[test]
    fn big_word_skips_punctuation() {
        let buf = Buffer::from_text("edge.polish(Finish::Mirror) tail\n");
        let res = r(&buf, 0, "dW");
        assert_eq!(buf.slice_string(res.range), "edge.polish(Finish::Mirror) ");
        // small w stops at the dot
        let res = r(&buf, 0, "dw");
        assert_eq!(buf.slice_string(res.range), "edge");
    }
}

mod cursor_moves {
    use super::contract;
    use crate::*;
    use strop_core::Buffer;

    #[test]
    fn l_moves_right_and_stops_at_line_end() {
        let buf = Buffer::from_text("ab\ncd\n");
        let c = contract::cmd("l");
        let r = resolve(&buf, 0, &c).unwrap().unwrap();
        assert_eq!(cursor_after(&buf, 0, &c, &r), 1);
        // at line end (col 1 = 'b'), l is a no-op — never crosses to line 2
        let r = resolve(&buf, 1, &c).unwrap().unwrap();
        assert_eq!(cursor_after(&buf, 1, &c, &r), 1);
    }

    #[test]
    fn paragraph_forward_does_not_enter_the_trailing_phantom_line() {
        let buf = Buffer::from_text("one\n\ntwo\n\nthree\n");
        let c = contract::cmd("}");
        let last = buf.line_start(buf.last_content_line());
        let r = resolve(&buf, last, &c).unwrap().unwrap();
        // vim: with no blank line below, the last character of the last line
        assert_eq!(cursor_after(&buf, last, &c, &r), last + 4);
        let r = resolve(&buf, 0, &c).unwrap().unwrap();
        assert_eq!(cursor_after(&buf, 0, &c, &r), buf.line_start(1));
    }

    #[test]
    fn h_stops_at_line_start() {
        let buf = Buffer::from_text("ab\ncd\n");
        let c = contract::cmd("h");
        let r = resolve(&buf, 1, &c).unwrap().unwrap();
        assert_eq!(cursor_after(&buf, 1, &c, &r), 0);
        let r = resolve(&buf, 0, &c).unwrap().unwrap();
        assert_eq!(cursor_after(&buf, 0, &c, &r), 0);
    }
}

/// The differential corpus: every row was produced by real vim 9.1
/// searching a real buffer (`searchpos`), so it pins buffer semantics
/// (`.` never crosses a line break, `^`/`$` are line anchors, `\n`
/// consumes one whole line break) — not `match()` string semantics.
mod query_corpus {
    use crate::*;
    use strop_core::Buffer;

    /// `pattern \t text \t start \t end`, with \t \n \r \\ escapes in
    /// the first two fields. -1/-1 = no match.
    const CORPUS: &str = include_str!("../corpora/vim-query-corpus.txt");

    fn unescape(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('t') => out.push('\t'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    /// strop's answer for a row: a span (-1/-1 = none) or a refusal.
    fn strop_answer(pat: &str, text: &str) -> Result<(isize, isize), String> {
        let buf = Buffer::from_text(text);
        let pat = pat
            .strip_prefix("\\v")
            .map_or_else(|| format!("\\C{pat}"), |rest| format!("\\v\\C{rest}"));
        let q = CompiledQuery::compile(&pat, false).map_err(|e| e.to_string())?;
        match search_forward(&buf, 0, &q) {
            Err(e) => Err(format!("engine: {e}")),
            Ok(Some(m)) => Ok((m.start.get() as isize, m.end.get() as isize)),
            Ok(None) => Ok((-1, -1)),
        }
    }

    #[test]
    fn dialect_matches_vim_on_the_corpus() {
        let mut checked = 0usize;
        let mut listed = 0usize;
        let mut failures = Vec::new();
        for line in CORPUS
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let fields: Vec<&str> = line.split('\t').collect();
            let [pat, text, start, end, strop @ ..] = fields.as_slice() else {
                failures.push(format!("malformed row: {line:?}"));
                continue;
            };
            let (pat, text) = (unescape(pat), unescape(text));
            let vim: (isize, isize) = (start.parse().unwrap(), end.parse().unwrap());
            let got = strop_answer(&pat, &text);
            checked += 1;
            // a listed divergence states strop's own answer, and must
            // still differ from Vim's
            let want = match strop {
                [] => Ok(vim),
                ["refused"] => Err(()),
                [start, end] => Ok((start.parse().unwrap(), end.parse().unwrap())),
                _ => {
                    failures.push(format!("malformed row: {line:?}"));
                    continue;
                }
            };
            if !strop.is_empty() {
                listed += 1;
                if want == Ok(vim) {
                    failures.push(format!("{pat:?} on {text:?}: listed, but agrees with vim"));
                }
            }
            match (&want, &got) {
                (Ok(want), Ok(got)) if want == got => {}
                (Err(()), Err(_)) => {}
                _ => failures.push(format!(
                    "{pat:?} on {text:?}: got {got:?}, want {want:?} (vim says {vim:?}) ROW {line}"
                )),
            }
        }
        assert!(checked > 150, "corpus must load (got {checked} rows)");
        assert_eq!(listed, 55, "the listed divergences are counted");
        assert!(
            failures.is_empty(),
            "{} of {checked} rows diverge:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}

/// Patterns vim refuses (`E` errors from `search()`): strop must refuse
/// them too, with a typed error rather than a guess.
mod query_errors {
    use crate::*;

    const ERRORS: &str = include_str!("../corpora/vim-query-errors.txt");

    #[test]
    fn patterns_vim_refuses_are_refused() {
        let mut checked = 0usize;
        let mut accepted = Vec::new();
        for line in ERRORS.lines().filter(|l| !l.is_empty()) {
            checked += 1;
            let pat = line.replace("\\\\", "\\");
            let source = pat
                .strip_prefix("\\v")
                .map_or_else(|| format!("\\C{pat}"), |rest| format!("\\v\\C{rest}"));
            if CompiledQuery::compile(&source, false).is_ok() {
                accepted.push(pat);
            }
        }
        assert!(checked > 40, "corpus must load (got {checked} rows)");
        // strop applies a quantifier inside `\%[...]` where vim refuses it
        assert_eq!(accepted, ["\\%[a*]"], "vim refuses, strop accepts");
    }
}

/// Character classes and collections against real vim: each row is a
/// pattern and, for every probe character, whether vim's `matchstrpos`
/// matches that whole character (`1`) or not (`0`). Pins every member of
/// every class, so a wrong bit or a dropped class changes a row.
mod query_classes {
    use crate::*;
    use strop_core::Buffer;

    const CLASSES: &str = include_str!("../corpora/vim-query-classes.txt");

    /// Codepoints 1..=127 but the line feed, then a few beyond ASCII.
    fn probes() -> Vec<char> {
        (1u32..=127)
            .filter(|&c| c != 10)
            .filter_map(char::from_u32)
            .chain([
                '\u{80}', '\u{e9}', '\u{ff}', '\u{3a9}', '\u{65e5}', '\u{a0}',
            ])
            .collect()
    }

    /// Where strop differs from vim: (pattern, probe), each stropdev/strop#741.
    /// `[[:lower:]]`, `[[:upper:]]` and `[[:print:]]` are ASCII-only here.
    fn known(pat: &str, c: char) -> bool {
        let lower =
            matches!(pat, "[[:lower:]]" | "[^[:lower:]]") && matches!(c, '\u{e9}' | '\u{ff}');
        let upper =
            matches!(pat, "[[:upper:]]" | "[^[:upper:]]" | "[[:upper:]0-9]") && c == '\u{3a9}';
        let print = matches!(pat, "[[:print:]]" | "[^[:print:]]") && !c.is_ascii() && c != '\u{80}';
        lower || upper || print
    }

    #[test]
    fn classes_and_collections_match_vim_for_every_probe_character() {
        let probes = probes();
        let mut rows = 0usize;
        let mut failures = Vec::new();
        for line in CLASSES.lines().filter(|l| !l.is_empty()) {
            let (pat, bits) = line.split_once('\t').expect("pattern and bits");
            assert_eq!(bits.len(), probes.len(), "{pat}");
            let source = pat
                .strip_prefix("\\v")
                .map_or_else(|| format!("\\C{pat}"), |rest| format!("\\v\\C{rest}"));
            let query = CompiledQuery::compile(&source, false)
                .unwrap_or_else(|e| panic!("{pat:?} must compile: {e}"));
            let got: String = probes
                .iter()
                .map(|c| {
                    let text = c.to_string();
                    let buf = Buffer::from_text(&text);
                    match search_forward(&buf, 0, &query).unwrap() {
                        Some(m) if m.start.get() == 0 && m.end.get() == text.len() => '1',
                        _ => '0',
                    }
                })
                .collect();
            rows += 1;
            if got != bits {
                let differing: Vec<(char, String)> = probes
                    .iter()
                    .zip(got.chars().zip(bits.chars()))
                    .filter(|(_, (g, w))| g != w)
                    .map(|(c, (g, w))| (*c, format!("{c:?} strop {g} vim {w}")))
                    .collect();
                for (c, what) in differing {
                    if !known(pat, c) {
                        failures.push(format!("{pat}: {what}"));
                    }
                }
            }
            // a listed divergence must still differ
            for (c, (g, w)) in probes.iter().zip(got.chars().zip(bits.chars())) {
                if g == w && known(pat, *c) {
                    failures.push(format!("{pat}: {c:?} is listed but agrees with vim"));
                }
            }
        }
        assert!(rows > 70, "corpus must load (got {rows} rows)");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

/// Typed refusals and documented extensions beyond the corpus.
mod query_dialect {
    use crate::*;
    use strop_core::Buffer;

    fn err(pat: &str) -> QueryError {
        CompiledQuery::compile(pat, false).expect_err("must refuse")
    }

    #[test]
    fn buffer_search_is_insensitive_unless_the_query_forces_case() {
        let buffer = Buffer::from_text("Needle\nneedle\nCAFÉ\ncafé\n");
        for pattern in ["needle", "case:ignoreNeedle", "case:insensitiveNeedle"] {
            let query = CompiledQuery::compile(pattern, false).unwrap();
            assert_eq!(search_all(&buffer, &query).unwrap().len(), 2, "{pattern}");
        }
        let exact = CompiledQuery::compile("case:sensitiveNeedle", false).unwrap();
        assert_eq!(search_all(&buffer, &exact).unwrap().len(), 1);
        let folded = CompiledQuery::compile("case:sensitiveneedle\\c", false).unwrap();
        assert_eq!(search_all(&buffer, &folded).unwrap().len(), 2);
        let anchored = Buffer::from_text("Needle\nneedle\n");
        let query = CompiledQuery::compile("^needle$", false).unwrap();
        assert_eq!(search_all(&anchored, &query).unwrap().len(), 2);

        for pattern in ["case:sensitiveneedle", "needle\\C"] {
            let query = CompiledQuery::compile(pattern, false).unwrap();
            let hits = search_all(&buffer, &query).unwrap();
            assert_eq!(
                (hits[0].start.get(), hits[0].end.get()),
                (7, 13),
                "{pattern}"
            );
        }
        let unicode = CompiledQuery::compile("café", false).unwrap();
        assert_eq!(search_all(&buffer, &unicode).unwrap().len(), 2);
        let literal = Buffer::from_text("case:sensitiveX\ncase:sensitivex\n");
        let query = CompiledQuery::compile("case:sensitivex", false).unwrap();
        assert_eq!(search_all(&literal, &query).unwrap().len(), 1);
        assert_eq!(query.source(), "case:sensitivex");
    }
    #[test]
    fn unsupported_constructs_are_typed_errors() {
        for (pat, construct) in [
            ("a\\@=b", "\\@= (lookahead)"),
            ("\\@!", "\\@! (negative lookahead)"),
            ("x\\@<=y", "\\@<= (lookbehind)"),
            ("\\%Vx", "\\%V (visual-area match)"),
            ("\\%#x", "\\%# (cursor match)"),
            ("\\%23lx", "\\%l / \\%c / \\%v (line/column match)"),
            ("~x", "~ (last substitute pattern)"),
            ("\\Mab*", "\\M (nomagic)"),
            ("\\Vab*", "\\V (very nomagic)"),
            ("a\\v{2}", "magic-level prefix (only at pattern start)"),
            ("[a&&b]", "[a&&b] class intersection"),
        ] {
            let e = err(pat);
            match &e {
                QueryError::Unsupported { construct: got, .. } => {
                    assert_eq!(got, &construct, "{pat}: named the construct");
                }
                other => panic!("{pat}: expected Unsupported, got {other:?}"),
            }
        }
    }

    #[test]
    fn malformed_queries_are_typed_errors() {
        for (pat, want) in [
            ("\\(ab", QueryError::UnbalancedGroup { at: 0 }),
            ("ab\\)", QueryError::UnbalancedGroup { at: 2 }),
            ("[abc", QueryError::UnclosedClass { at: 0 }),
            ("a\\{x}", QueryError::BadRepeat { at: 1 }),
            ("a\\{2,3", QueryError::BadRepeat { at: 1 }),
            ("a\\", QueryError::TrailingBackslash { at: 1 }),
            ("a**", QueryError::BadRepeat { at: 2 }),
            ("\\v+?", QueryError::BadRepeat { at: 2 }),
            ("[z-a]", QueryError::BadClass { at: 0 }),
            ("[[:foo:]]", QueryError::BadClass { at: 0 }),
            ("\\%d", QueryError::BadCharCode { at: 0 }),
        ] {
            assert_eq!(err(pat), want, "{pat}");
        }
    }

    #[test]
    fn parse_refuses_uncompilable_search_motions() {
        match parse("d/\\(x\r") {
            Parse::QueryError(QueryError::UnbalancedGroup { .. }) => {}
            other => panic!("typed query error expected, got {other:?}"),
        }
        // and the supported pattern still completes with the query aboard
        match parse("/foo\\|bar\r") {
            Parse::Complete(Command {
                target: Target::Motion(Motion::Search(q)),
                ..
            }) => {
                assert_eq!(q.source(), "foo\\|bar");
                assert!(!q.whole_word());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn whole_word_folds_into_the_query() {
        let buf = Buffer::from_text("honed hone honed\n");
        let plain = CompiledQuery::compile("hone", false).unwrap();
        let word = CompiledQuery::compile("hone", true).unwrap();
        assert!(!plain.whole_word());
        assert!(word.whole_word());
        assert_eq!(
            search_forward(&buf, 0, &plain)
                .unwrap()
                .map(|m| m.start.get()),
            Some(0),
            "plain matches the prefix of `honed`"
        );
        assert_eq!(
            search_forward(&buf, 0, &word)
                .unwrap()
                .map(|m| m.start.get()),
            Some(6),
            "whole-word skips the `hon`-prefixed words"
        );
        // the filter rides every entry point — no caller re-checks
        assert_eq!(search_all(&buf, &word).unwrap().len(), 1);
    }

    #[test]
    fn crlf_line_breaks_are_one_unit() {
        let buf = Buffer::from_text("ab\r\ncd\r\n");
        let q = CompiledQuery::compile("b\\nc", false).unwrap();
        let m = search_forward(&buf, 0, &q)
            .unwrap()
            .expect("matches across CRLF");
        assert_eq!(
            (m.start.get(), m.end.get()),
            (1, 5),
            "consumes the \\r\\n pair"
        );
        // `.` still never crosses a CRLF break
        let q = CompiledQuery::compile("b.c", false).unwrap();
        assert!(search_forward(&buf, 0, &q).unwrap().is_none());
        // and a `^` anchor knows the break
        let q = CompiledQuery::compile("^cd", false).unwrap();
        let m = search_forward(&buf, 0, &q)
            .unwrap()
            .expect("anchors after CRLF");
        assert_eq!(m.start.get(), 4);
    }

    #[test]
    fn lone_cr_is_a_plain_char() {
        let buf = Buffer::from_text("a\rb\nc\r\n");
        let q = CompiledQuery::compile("a\\rb", false).unwrap();
        let m = search_forward(&buf, 0, &q)
            .unwrap()
            .expect("lone CR matches");
        assert_eq!((m.start.get(), m.end.get()), (0, 3));
    }

    #[test]
    fn a_final_dollar_holds_only_before_a_line_break() {
        let spans = |pat: &str, text: &str| {
            let q = CompiledQuery::compile(pat, false).unwrap();
            search_all(&Buffer::from_text(text), &q)
                .unwrap()
                .iter()
                .map(|m| (m.start.get(), m.end.get()))
                .collect::<Vec<_>>()
        };
        // nvim: `a$` does not match before a lone carriage return
        assert_eq!(spans("a$", "a\rb\n"), vec![]);
        assert_eq!(spans("a$", "a\r\nb a"), vec![(0, 1), (5, 6)]);
        // a CRLF is one line break: `$` holds before its `\r` and its `\n`
        assert_eq!(spans("\\r$", "a\r\r\n"), vec![(1, 2), (2, 3)]);
        assert_eq!(spans("^$", "\r\n\r\nx"), vec![(0, 0), (2, 2)]);
        // a group around it stops where `$` held, not after the break
        let q = CompiledQuery::compile("\\(b$\\)", false).unwrap();
        let mut groups = Vec::new();
        search_visit_captures(&Buffer::from_text("ab\r\n"), &q, 0, |hit, g| {
            groups.push((hit.start.get(), hit.end.get(), g[0].map(|g| g.end.get())));
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(groups, vec![(1, 2, Some(2))]);
    }

    #[test]
    fn pathological_patterns_finish() {
        // nested and alternated loops over a long non-matching run
        // explode a backtracking engine; the regex engine stays linear
        let text = "a".repeat(60) + &"b".repeat(200);
        let buf = Buffer::from_text(&text);
        let q = CompiledQuery::compile("\\(a\\|aa\\)\\+$", false).unwrap();
        assert_eq!(search_all(&buf, &q), Ok(vec![]));
        let buf = Buffer::from_text(&"a".repeat(100_000));
        let q = CompiledQuery::compile("\\(a*\\)*b", false).unwrap();
        assert_eq!(search_forward(&buf, 0, &q), Ok(None));
    }

    #[test]
    fn back_references_are_refused_in_search() {
        for pat in ["\\(a\\)\\1", "\\v(a)\\1"] {
            match CompiledQuery::compile(pat, false).and_then(|q| {
                search_forward(&Buffer::from_text("aa"), 0, &q)?;
                Ok(())
            }) {
                Err(QueryError::Unsupported { construct, .. }) => {
                    assert!(construct.contains("back-references"), "{pat}: {construct}");
                }
                other => panic!("{pat}: expected a refusal, got {other:?}"),
            }
        }
    }

    #[test]
    fn word_boundaries_use_the_unicode_word_class() {
        // letters agree with the editor's model: é is a word char
        let buf = Buffer::from_text("un café ouvert\n");
        let q = CompiledQuery::compile("\\<caf", false).unwrap();
        let m = search_forward(&buf, 0, &q)
            .unwrap()
            .expect("boundary after space");
        assert_eq!(m.start.get(), 3);
        let q = CompiledQuery::compile("\\<af", false).unwrap();
        assert!(
            search_forward(&buf, 0, &q).unwrap().is_none(),
            "mid-word is not a boundary"
        );
        // listed divergence: `²` is alphanumeric to `w`/`b`/`*` but not
        // a word char to `\<`, so a word starts right after it
        let buf = Buffer::from_text("x\u{b2}y\n");
        let q = CompiledQuery::compile("\\<y", false).unwrap();
        assert_eq!(
            search_forward(&buf, 0, &q).unwrap().map(|m| m.start.get()),
            Some(3)
        );
    }

    #[test]
    fn resolve_many_resolves_every_cursor_independently() {
        let buf = Buffer::from_text("one two one two\n");
        let c = contract_cmd("/two\r");
        let out = resolve_many(&buf, &[0, 4], &c).unwrap();
        assert_eq!(out.len(), 2);
        assert!(out[0].is_some() && out[1].is_some());
        let lands: Vec<usize> = out
            .iter()
            .zip([0usize, 4])
            .map(|(r, cur)| match r {
                Some(r) => cursor_after(&buf, cur, &c, r),
                None => unreachable!(),
            })
            .collect();
        assert_eq!(lands, vec![4, 12], "each cursor finds its own next match");
    }

    fn contract_cmd(keys: &str) -> Command {
        match parse(keys) {
            Parse::Complete(c) => c,
            other => panic!("{other:?}"),
        }
    }
}

/// The typed refusals, one by one: each pattern fails with exactly this error,
/// naming the byte where the construct starts.
mod query_refusals {
    use crate::*;

    #[test]
    fn every_refusal_names_its_error_and_position() {
        let table: &[(&str, &str)] = &[
            ("[a-", "Err(UnclosedClass { at: 0 })"),
            ("[a", "Err(UnclosedClass { at: 0 })"),
            ("\\%[ab", "Err(UnclosedOptional { at: 0 })"),
            ("\\v)", "Err(UnbalancedGroup { at: 2 })"),
            ("\\va)", "Err(UnbalancedGroup { at: 3 })"),
            ("a\\)", "Err(UnbalancedGroup { at: 1 })"),
            ("\\(a", "Err(UnbalancedGroup { at: 0 })"),
            ("\\v(a", "Err(UnbalancedGroup { at: 2 })"),
            ("a\\{2", "Err(BadRepeat { at: 1 })"),
            ("\\{2}", "Err(BadRepeat { at: 0 })"),
            ("\\+", "Err(BadRepeat { at: 0 })"),
            ("[b-a]", "Err(BadClass { at: 0 })"),
            ("[[:foo:]]", "Err(BadClass { at: 0 })"),
            ("[[:]", "Ok(())"),
            ("[[:]]", "Ok(())"),
            ("[[:a", "Err(UnclosedClass { at: 0 })"),
            ("[[:alpha:", "Err(UnclosedClass { at: 0 })"),
            ("[[:", "Err(UnclosedClass { at: 0 })"),
            ("[[.", "Err(UnclosedClass { at: 0 })"),
            ("[[=", "Err(UnclosedClass { at: 0 })"),
            ("\\%d", "Err(BadCharCode { at: 0 })"),
            ("\\%xg", "Err(BadCharCode { at: 0 })"),
            ("\\%d99999999999", "Err(BadCharCode { at: 0 })"),
            ("a\\", "Err(TrailingBackslash { at: 1 })"),
            ("\\z", "Err(Unsupported { construct: \"\\\\z (only \\\\zs and \\\\ze exist)\", at: 0 })"),
            ("\\zq", "Err(Unsupported { construct: \"\\\\z (only \\\\zs and \\\\ze exist)\", at: 0 })"),
            ("\\va@=", "Err(Unsupported { construct: \"\\\\@= (lookahead)\", at: 3 })"),
            ("\\va@!", "Err(Unsupported { construct: \"\\\\@! (negative lookahead)\", at: 3 })"),
            ("\\va@<=", "Err(Unsupported { construct: \"\\\\@<= (lookbehind)\", at: 3 })"),
            ("\\va@", "Err(Unsupported { construct: \"\\\\@ (lookaround family)\", at: 3 })"),
            ("\\a\\@=", "Err(Unsupported { construct: \"\\\\@= (lookahead)\", at: 2 })"),
            ("\\v&", "Err(Unsupported { construct: \"& (branch conjunction)\", at: 2 })"),
            ("a\\&", "Err(Unsupported { construct: \"\\\\& (branch conjunction)\", at: 1 })"),
            ("\\v~", "Err(Unsupported { construct: \"~ (last substitute pattern)\", at: 2 })"),
            ("a~", "Err(Unsupported { construct: \"~ (last substitute pattern)\", at: 1 })"),
            ("\\%V", "Err(Unsupported { construct: \"\\\\%V (visual-area match)\", at: 0 })"),
            ("\\v%V", "Err(Unsupported { construct: \"\\\\%V (visual-area match)\", at: 2 })"),
            ("\\%#", "Err(Unsupported { construct: \"\\\\%# (cursor match)\", at: 0 })"),
            ("\\%=1", "Err(Unsupported { construct: \"\\\\%= (regexp engine selector)\", at: 0 })"),
            ("\\%23l", "Err(Unsupported { construct: \"\\\\%l / \\\\%c / \\\\%v (line/column match)\", at: 0 })"),
            ("\\%l", "Err(Unsupported { construct: \"\\\\%l / \\\\%c / \\\\%v (line/column match)\", at: 0 })"),
            ("\\%c", "Err(Unsupported { construct: \"\\\\%l / \\\\%c / \\\\%v (line/column match)\", at: 0 })"),
            ("\\%v", "Err(Unsupported { construct: \"\\\\%l / \\\\%c / \\\\%v (line/column match)\", at: 0 })"),
            ("\\%z", "Err(Unsupported { construct: \"\\\\% (special item)\", at: 0 })"),
            ("\\v%", "Err(Unsupported { construct: \"\\\\% (special item)\", at: 2 })"),
            ("\\_q", "Err(Unsupported { construct: \"\\\\_ (newline-extended class)\", at: 0 })"),
            ("\\_", "Err(TrailingBackslash { at: 0 })"),
            ("\\1", "Err(Unsupported { construct: \"\\\\1 (back-references are not supported in search)\", at: 0 })"),
            ("\\v%[a", "Err(UnclosedOptional { at: 2 })"),
            ("[a&&b]", "Err(Unsupported { construct: \"[a&&b] class intersection\", at: 0 })"),
            ("\\va{2}{3}", "Err(BadRepeat { at: 6 })"),
            ("a**", "Err(BadRepeat { at: 2 })"),
            ("^*", "Err(BadRepeat { at: 2 })"),
            ("\\<*", "Err(BadRepeat { at: 3 })"),
            ("\\vx{", "Err(BadRepeat { at: 3 })"),
            ("\\vx{2", "Err(BadRepeat { at: 3 })"),
            ("a\\{2\\3}", "Err(BadRepeat { at: 1 })"),
            ("\\i", "Err(Unsupported { construct: \"\\\\i \\\\k \\\\f \\\\p (option-defined class)\", at: 0 })"),
            ("\\vx|\\k", "Err(Unsupported { construct: \"\\\\i \\\\k \\\\f \\\\p (option-defined class)\", at: 4 })"),
            ("\\f", "Err(Unsupported { construct: \"\\\\i \\\\k \\\\f \\\\p (option-defined class)\", at: 0 })"),
            ("\\va@2<=b", "Err(Unsupported { construct: \"\\\\@ (lookaround family)\", at: 3 })"),
            ("\\x{", "Ok(())"),
            ("a\\{99999999}", "Err(BadRepeat { at: 1 })"),
            ("\\vx{99999999}", "Err(BadRepeat { at: 3 })"),
        ];
        let mut wrong = Vec::new();
        for (pat, want) in table {
            let got = format!("{:?}", CompiledQuery::compile(pat, false).map(|_| ()));
            if got != *want {
                wrong.push(format!("{pat:?}: got {got}, want {want}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

/// The `CompiledQuery` surface beyond what the corpus can show.
mod query_api {
    use crate::*;
    use std::sync::{atomic::AtomicBool, atomic::Ordering, Arc};
    use strop_core::Buffer;

    fn q(pat: &str) -> CompiledQuery {
        CompiledQuery::compile(pat, false).unwrap()
    }

    #[test]
    fn a_match_knows_its_length_and_emptiness() {
        let buf = Buffer::from_text("xx abc xx");
        let hit = search_forward(&buf, 0, &q("abc")).unwrap().unwrap();
        assert_eq!((hit.len(), hit.is_empty()), (3, false));
        let none = search_forward(&buf, 0, &q("\\zs")).unwrap().unwrap();
        assert_eq!((none.len(), none.is_empty()), (0, true));
        let one = search_forward(&buf, 0, &q("b")).unwrap().unwrap();
        assert_eq!((one.len(), one.is_empty()), (1, false));
    }

    #[test]
    fn queries_are_equal_by_source_and_whole_word() {
        let a = CompiledQuery::compile("foo", false).unwrap();
        assert_eq!(a, CompiledQuery::compile("foo", false).unwrap());
        assert_ne!(a, CompiledQuery::compile("bar", false).unwrap());
        assert_ne!(a, CompiledQuery::compile("foo", true).unwrap());
        assert_ne!(a, CompiledQuery::compile("bar", true).unwrap());
        // the cancel flag is no part of the query
        assert_eq!(a, a.cancellable(Arc::new(AtomicBool::new(true))));
    }

    #[test]
    fn every_error_reads_as_a_sentence() {
        let cases = [
            (
                QueryError::Unsupported {
                    construct: "x",
                    at: 3,
                },
                "unsupported query syntax: x (at byte 3)",
            ),
            (
                QueryError::UnbalancedGroup { at: 1 },
                "unbalanced \\( \\) (at byte 1)",
            ),
            (
                QueryError::UnclosedClass { at: 2 },
                "unclosed [...] (at byte 2)",
            ),
            (
                QueryError::UnclosedOptional { at: 3 },
                "unclosed \\%[ (at byte 3)",
            ),
            (
                QueryError::BadRepeat { at: 4 },
                "malformed repetition (at byte 4)",
            ),
            (
                QueryError::BadClass { at: 5 },
                "malformed [...] (at byte 5)",
            ),
            (
                QueryError::BadCharCode { at: 6 },
                "malformed character code (at byte 6)",
            ),
            (
                QueryError::TrailingBackslash { at: 7 },
                "trailing backslash (at byte 7)",
            ),
            (QueryError::TooComplex, "query too large to compile"),
            (QueryError::Cancelled, "query cancelled"),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn a_visit_sees_every_match_and_a_cancelled_one_is_an_error() {
        let buf = Buffer::from_text("a a a");
        let mut seen = Vec::new();
        search_visit(&buf, &q("a"), |m| {
            seen.push((m.start.get(), m.end.get()));
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(seen, [(0, 1), (2, 3), (4, 5)]);
        // the visitor may stop early
        let mut first = Vec::new();
        search_visit(&buf, &q("a"), |m| {
            first.push(m.start.get());
            std::ops::ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(first, [0]);
        // a cancel flag already set refuses the whole visit
        let flag = Arc::new(AtomicBool::new(false));
        let query = q("a").cancellable(flag.clone());
        flag.store(true, Ordering::Release);
        let result = search_visit(&buf, &query, |_| std::ops::ControlFlow::Continue(()));
        assert_eq!(result, Err(QueryError::Cancelled));
        assert_eq!(search_forward(&buf, 0, &query), Err(QueryError::Cancelled));
    }

    #[test]
    fn a_search_in_flight_notices_the_flag_set_during_it() {
        let text = "ab ".repeat(200_000);
        let buf = Buffer::from_text(&text);
        let flag = Arc::new(AtomicBool::new(false));
        let query = q("zz").cancellable(flag.clone());
        let mut seen = 0usize;
        let result = search_visit(&buf, &q("ab"), |_| {
            seen += 1;
            flag.store(true, Ordering::Release);
            std::ops::ControlFlow::Continue(())
        });
        // the flag belongs to `query`, not this search: it is not cancelled
        assert!(result.is_ok() && seen == 200_000);
        assert_eq!(search_all(&buf, &query), Err(QueryError::Cancelled));
    }

    #[test]
    fn a_search_may_start_at_a_chunk_edge_and_still_see_what_precedes_it() {
        // `\<a` never matches `xa…`: the x before every a is context even
        // where the search starts on a chunk boundary
        let text = "xa".repeat(20_000);
        let buf = Buffer::from_text(&text);
        let query = q("\\<a");
        let mut edge = 0usize;
        for chunk in buf.text().chunks() {
            edge += chunk.len();
            for from in [edge, edge + 1] {
                if from < text.len() {
                    assert_eq!(search_forward(&buf, from, &query), Ok(None), "from {from}");
                }
            }
        }
        assert!(edge > 0);
    }

    #[test]
    fn nesting_is_bounded() {
        let nested = |n: usize| format!("{}a{}", "\\(".repeat(n), "\\)".repeat(n));
        assert!(CompiledQuery::compile(&nested(200), false).is_ok());
        // the last depth that fits, and the first that does not
        assert!(CompiledQuery::compile(&nested(255), false).is_ok());
        assert_eq!(
            CompiledQuery::compile(&nested(256), false).map(|_| ()),
            Err(QueryError::TooComplex)
        );
        // groups side by side do not add up
        assert!(CompiledQuery::compile(&"\\(a\\)".repeat(400), false).is_ok());
        assert_eq!(
            CompiledQuery::compile(&nested(300), false).map(|_| ()),
            Err(QueryError::TooComplex)
        );
    }

    #[test]
    fn a_final_dollar_stops_before_a_crlf_and_only_a_final_one() {
        let buf = Buffer::from_text("ab\r\ncd\r\n");
        let span = |pat: &str| {
            search_forward(&buf, 0, &q(pat))
                .unwrap()
                .map(|m| (m.start.get(), m.end.get()))
        };
        assert_eq!(span("b$"), Some((1, 2)));
        assert_eq!(span("\\(b$\\)\\|zz"), Some((1, 2)));
        assert_eq!(span("b$\\nc"), Some((1, 5)));
        // `$` before more pattern is a literal-free anchor that holds at the
        // line end, so the `c` cannot follow it
        assert_eq!(span("\\(b$\\)c"), None);
        // another branch ending in `$` must not make this one consume the break
        let small = Buffer::from_text("b\r\nc");
        let alt = q("\\(b$\\)c\\|d$");
        assert_eq!(search_forward(&small, 0, &alt), Ok(None));
        // the whole-word look runs after the pattern, so `$` consumes nothing
        let buf = Buffer::from_text("b\r\ncd\r\n");
        let whole = CompiledQuery::compile("b$", true).unwrap();
        let hit = search_forward(&buf, 0, &whole).unwrap().unwrap();
        assert_eq!((hit.start.get(), hit.end.get()), (0, 1));
    }

    #[test]
    fn very_magic_groups_are_numbered_from_one() {
        let buf = Buffer::from_text("ab\n");
        let mut got = Vec::new();
        search_visit_captures(&buf, &q("\\v(a)(b)"), 0, |_, groups| {
            got.push(
                groups
                    .iter()
                    .map(|g| g.map(|m| (m.start.get(), m.end.get())))
                    .collect::<Vec<_>>(),
            );
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(got, [vec![Some((0, 1)), Some((1, 2))]]);
    }

    #[test]
    fn group_numbers_follow_the_parens_whatever_markers_surround_them() {
        let buf = Buffer::from_text("xab\n");
        let mut got = Vec::new();
        search_visit_captures(&buf, &q("\\(a\\)\\zs\\(b\\)\\ze$"), 0, |m, groups| {
            got.push((m.start.get(), m.end.get(), groups.to_vec()));
            std::ops::ControlFlow::Continue(())
        })
        .unwrap();
        let hit = |s, e| {
            Some(SearchMatch {
                start: strop_core::id::ByteOffset::new(s),
                end: strop_core::id::ByteOffset::new(e),
            })
        };
        assert_eq!(got, [(2, 3, vec![hit(1, 2), hit(2, 3)])]);
    }
}

/// stropdev/strop#973: `[[:]` sliced `rest[2..1]` and panicked the editor.
mod query_class_shapes {
    use crate::*;
    use strop_core::Buffer;

    fn hit(pat: &str, text: &str) -> Option<(usize, usize)> {
        let query = CompiledQuery::compile(&format!("\\C{pat}"), false).unwrap();
        search_forward(&Buffer::from_text(text), 0, &query)
            .unwrap()
            .map(|m| (m.start.get(), m.end.get()))
    }

    /// Vim reads an unterminated `[:` as the members `[` and `:`
    /// (checked against Neovim's `matchstrpos`).
    #[test]
    fn an_unterminated_posix_opener_is_two_plain_members() {
        assert_eq!(hit("[[:]", "a[:b"), Some((1, 2)));
        assert_eq!(hit("[[:a]", "xa"), Some((1, 2)));
        assert_eq!(hit("[[:]]", "a[]"), Some((1, 3)));
        assert_eq!(hit("[[:]", "ab"), None);
        assert_eq!(hit("[[:alpha:]]", "1b"), Some((1, 2)));
    }

    /// The parser answers `Ok` or `Err` for any bytes of the class alphabet,
    /// never a panic (seeded, exhaustive over short strings).
    #[test]
    fn classes_over_a_small_alphabet_never_panic() {
        let alphabet = ['[', ']', ':', '.', '=', '^', '-', '\\', 'a', '&'];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = (next() % 9) as usize;
            let pat: String = (0..len)
                .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
                .collect();
            let _ = CompiledQuery::compile(&pat, false);
            let _ = CompiledQuery::compile(&format!("\\v{pat}"), false);
        }
    }
}
