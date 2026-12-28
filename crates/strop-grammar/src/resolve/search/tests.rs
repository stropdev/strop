use super::*;

fn hits(buf: &Buffer, pat: &str) -> Vec<(usize, usize)> {
    let q = CompiledQuery::compile(pat, false).expect("compiles");
    all(buf, &q)
        .expect("runs")
        .into_iter()
        .map(|m| (m.start.get(), m.end.get()))
        .collect()
}

#[test]
fn literal_hits_carry_explicit_ends() {
    let buf = Buffer::from_text("ab cd ab\n");
    assert_eq!(hits(&buf, "ab"), vec![(0, 2), (6, 8)]);
}

#[test]
fn a_leading_star_is_literal_and_a_mid_branch_dollar_is_not_an_anchor() {
    let buf = Buffer::from_text("*a$b\na$b\n");
    assert_eq!(hits(&buf, "*a$b"), [(0, 4)]);
}

#[test]
fn very_magic_anchors_and_dot_consume_pattern_bytes_not_extra_text() {
    let buf = Buffer::from_text("xab\na日\nabc\n");
    assert_eq!(hits(&buf, r"\v^a.$"), [(4, 8)]);
    assert_eq!(hits(&buf, r"\v<a.>"), [(4, 8)]);
}

#[test]
fn regex_hits_carry_explicit_ends() {
    let buf = Buffer::from_text("a ab abc\n");
    assert_eq!(hits(&buf, "a\\+"), vec![(0, 1), (2, 3), (5, 6)]);
}

#[test]
fn captures_ride_each_match_and_an_unused_group_is_none() {
    let buf = Buffer::from_text("ab cd\n");
    for pattern in [r"\(a\)\(x\)\?b\|\(c\)d", r"\v(a)(x)?b|(c)d"] {
        let q = CompiledQuery::compile(pattern, false).expect("compiles");
        let mut seen = Vec::new();
        visit_captures(&buf, &q, 0, |hit, groups| {
            let groups: Vec<_> = groups
                .iter()
                .map(|group| group.map(|group| (group.start.get(), group.end.get())))
                .collect();
            seen.push(((hit.start.get(), hit.end.get()), groups));
            std::ops::ControlFlow::Continue(())
        })
        .expect("runs");
        assert_eq!(
            seen,
            vec![
                ((0, 2), vec![Some((0, 1)), None, None]),
                ((3, 5), vec![None, None, Some((3, 4))]),
            ],
            "{pattern}"
        );
    }
}

#[test]
fn alternatives_stop_at_the_closer_of_their_own_group() {
    let buf = Buffer::from_text("ax bx c a dx\n");
    for pattern in [r"\(a\|b\)x\|c", r"\v(a|b)x|c"] {
        assert_eq!(hits(&buf, pattern), [(0, 2), (3, 5), (6, 7)], "{pattern}");
    }
    let buf = Buffer::from_text("a|b)\naqb\n");
    for pattern in [r"[a]|b)", r"\va\|b\)"] {
        assert_eq!(hits(&buf, pattern), [(0, 4)], "{pattern}");
    }
}

#[test]
fn an_empty_branch_still_consumes_its_separator() {
    let buf = Buffer::from_text("ax x bx\n");
    for pattern in [r"\(a\|\|b\)x", r"\v(a||b)x"] {
        assert_eq!(hits(&buf, pattern), [(0, 2), (3, 4), (5, 7)], "{pattern}");
    }
}

#[test]
fn empty_matches_walk_but_never_past_eof() {
    // vim counts 3 matches for x* on "aaa": one per position, none
    // after the final char
    let buf = Buffer::from_text("bbb\n");
    assert_eq!(hits(&buf, "x*"), vec![(0, 0), (1, 1), (2, 2), (3, 3)]);
}

fn spans(hits: Vec<SearchMatch>) -> Vec<(usize, usize)> {
    hits.into_iter()
        .map(|m| (m.start.get(), m.end.get()))
        .collect()
}

#[test]
fn self_overlapping_needles_walk_like_vim() {
    // nvim: /aa on "aaaa" counts 2 per line, `:s/aa/b/g` gives "bb"
    let buf = Buffer::from_text("aaaa\nAAAA\n");
    assert_eq!(hits(&buf, "aa"), vec![(0, 2), (2, 4), (5, 7), (7, 9)]);
    assert_eq!(hits(&buf, "AA"), vec![(5, 7), (7, 9)]);
}

#[test]
fn folded_and_whole_word_literals() {
    let text = "Needle needle_x xneedle NEEDLE éneedle needleé needle\nneedle";
    let buf = Buffer::from_text(text);
    let count = |pat: &str, whole_word| {
        let q = CompiledQuery::compile(pat, whole_word).expect("compiles");
        all(&buf, &q).expect("runs").len()
    };
    assert_eq!(count("needle", false), 8, "smart case folds");
    assert_eq!(count("Needle", false), 1, "a capital is exact");
    assert_eq!(count("\\cNEEDLE", false), 8);
    assert_eq!(count("\\<needle", false), 6, "not after x or é");
    assert_eq!(count("needle\\>", false), 6, "not before _ or é");
    assert_eq!(count("\\<needle\\>", false), 4);
    assert_eq!(count("needle", true), 4, "whole word, as * searches");
    let flanked = Buffer::from_text("x\r\nx");
    let q = CompiledQuery::compile("x", true).unwrap();
    assert_eq!(spans(all(&flanked, &q).unwrap()), vec![(0, 1), (3, 4)]);
}

#[test]
fn kelvin_sign_folds_to_k() {
    // U+212A lowercases to `k`: a folded search finds it
    let buf = Buffer::from_text("make MAKE ma\u{212A}e ok \u{212A} mak");
    assert_eq!(hits(&buf, "make").len(), 3);
    assert_eq!(hits(&buf, "\\<k\\>").len(), 1);
    assert_eq!(hits(&buf, "\\Cmake").len(), 1);
}

#[test]
fn matches_straddling_rope_chunks_are_found() {
    // ropey chunks are about 1 KiB: put needles across every offset
    // around several chunk edges
    for edge in [1024, 4096, 64 * 1024] {
        for shift in 0..12 {
            for (needle, pat) in [
                ("needle", "needle"),
                ("Needle", "Needle"),
                ("a\u{212A}", "ak"),
            ] {
                let mut text = "x".repeat(edge - shift);
                text.push_str(needle);
                text.push_str(&"y ".repeat(40));
                text.push_str(needle);
                let buf = Buffer::from_text(&text);
                let want = vec![
                    (edge - shift, edge - shift + needle.len()),
                    (text.len() - needle.len(), text.len()),
                ];
                assert_eq!(hits(&buf, pat), want, "{pat} at {edge}-{shift}");
                let q = CompiledQuery::compile(pat, false).unwrap();
                assert_eq!(
                    backward(&buf, text.len(), &q)
                        .unwrap()
                        .map(|m| m.start.get()),
                    Some(text.len() - needle.len())
                );
            }
        }
    }
}

#[test]
fn folded_literals_agree_with_a_naive_scan() {
    // a deterministic generator over small alphabets: dense, overlapping
    // and chunk-straddling hits, against the obvious left-to-right scan
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    const TEXT: &[&str] = &["a", "A", "b", "k", "K", " ", "_", "\n"];
    for _ in 0..200 {
        let len = if next(8) == 0 { 3000 } else { next(80) };
        let text: String = (0..len).map(|_| TEXT[next(TEXT.len())]).collect();
        let needle: String = (0..1 + next(4))
            .map(|_| ["a", "b", "k", "_"][next(4)])
            .collect();
        let lower = text.to_ascii_lowercase();
        let mut want = Vec::new();
        let mut at = 0;
        while let Some(found) = lower[at..].find(&needle) {
            want.push((at + found, at + found + needle.len()));
            at += found + needle.len();
        }
        assert_eq!(
            hits(&Buffer::from_text(&text), &needle),
            want,
            "{needle:?} on {text:?}"
        );
    }
}

#[test]
fn occurrence_needles_are_plain_bytes() {
    let buf = Buffer::from_text("a.b a*b a.b\n");
    assert_eq!(literal_from(&buf, 0, b"a.b"), Some((0, 3)));
    assert_eq!(literal_from(&buf, 1, b"a.b"), Some((8, 11)));
    assert_eq!(literal_from(&buf, 9, b"a.b"), None);
    assert_eq!(literal_from(&buf, 0, b""), None);
    // across rope chunks
    let mut text = "x".repeat(4093);
    text.push_str("a.b");
    let buf = Buffer::from_text(&text);
    assert_eq!(literal_from(&buf, 0, b"a.b"), Some((4093, 4096)));
}

#[test]
fn a_cancelled_search_is_an_error_never_a_partial_answer() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let mut text = "fn work(x: i32) -> i32 { x }\n".repeat(40_000);
    text.push_str("BadValueError\n");
    let buf = Buffer::from_text(&text);
    let want = Some(hit(text.len() - 14, text.len() - 1));
    let query = CompiledQuery::compile("[A-Z]\\w\\+Error", false).unwrap();
    // already cancelled: every entry point refuses
    let stop = Arc::new(AtomicBool::new(true));
    let cancelled = query.cancellable(stop.clone());
    assert_eq!(forward(&buf, 0, &cancelled), Err(QueryError::Cancelled));
    assert_eq!(all(&buf, &cancelled), Err(QueryError::Cancelled));
    // cancelled by the visitor mid-walk: the walk does not finish quietly
    let stop = Arc::new(AtomicBool::new(false));
    let lines = CompiledQuery::compile("^fn", false)
        .unwrap()
        .cancellable(stop.clone());
    let walked = visit_all(&buf, &lines, |_| {
        stop.store(true, Ordering::Release);
        ControlFlow::Continue(())
    });
    assert_eq!(walked, Err(QueryError::Cancelled));
    // cancelled from another thread while the search runs: whichever
    // finishes first, the answer is whole or it is an error
    for _ in 0..8 {
        let stop = Arc::new(AtomicBool::new(false));
        let racing = query.cancellable(stop.clone());
        let setter = std::thread::spawn(move || stop.store(true, Ordering::Release));
        let got = forward(&buf, 0, &racing);
        setter.join().unwrap();
        assert!(
            got == Ok(want) || got == Err(QueryError::Cancelled),
            "{got:?}"
        );
    }
    assert_eq!(forward(&buf, 0, &query), Ok(want));
}

mod vim_corpus {
    use super::*;

    const CORPUS: &str = include_str!("../../../corpora/vim-search.txt");

    fn unescape(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        out
    }

    fn compile(pat: &str) -> CompiledQuery {
        let source = pat
            .strip_prefix("\\v")
            .map_or_else(|| format!("\\C{pat}"), |rest| format!("\\v\\C{rest}"));
        CompiledQuery::compile(&source, false).expect("compiles")
    }

    /// Every match of each pattern, against vim's `matchbufline`. Vim's rules
    /// for an empty match differ from a walk's (it reports one on the empty
    /// line after a final line break, and stops after one in a line), and a
    /// forward search in vim starts from the line start, so only patterns
    /// whose matches are all non-empty are compared here.
    #[test]
    fn every_match_agrees_with_vim() {
        let (mut rows, mut compared, mut wrong) = (0usize, 0usize, Vec::new());
        for line in CORPUS.lines().filter(|l| !l.starts_with('#')) {
            let [pat, text, all_vim, forward_vim, backward_vim] =
                line.split('\t').collect::<Vec<_>>()[..]
            else {
                panic!("row {line:?}");
            };
            let (pat, text) = (unescape(pat), unescape(text));
            rows += 1;
            let has_empty = all_vim
                .split(',')
                .any(|s| s.split_once('-').is_some_and(|(a, b)| a == b));
            if all_vim == "?" || has_empty {
                continue;
            }
            let buf = Buffer::from_text(&text);
            let got: Vec<String> = all(&buf, &compile(&pat))
                .unwrap()
                .iter()
                .map(|m| format!("{}-{}", m.start.get(), m.end.get()))
                .collect();
            // a pattern that can match empty text does so in a walk too
            if got
                .iter()
                .any(|s| s.split_once('-').is_some_and(|(a, b)| a == b))
            {
                continue;
            }
            compared += 1;
            // and from every offset: the first match at or after it, the last
            // before it (vim's `searchpos` with `cnW` and `bnW`)
            let query = compile(&pat);
            for (what, cells) in [("forward", forward_vim), ("backward", backward_vim)] {
                for cell in cells.split(',').filter(|c| !c.is_empty()) {
                    let (at, want) = cell.split_once(':').unwrap();
                    let at: usize = at.parse().unwrap();
                    let hit = if what == "forward" {
                        forward(&buf, at, &query).unwrap()
                    } else {
                        backward(&buf, at, &query).unwrap()
                    };
                    let got = hit.map_or("-".to_string(), |m| m.start.get().to_string());
                    if got != want {
                        wrong.push(format!(
                            "{pat:?} on {text:?}: {what} from {at}: {got} vs vim {want}"
                        ));
                    }
                }
            }
            if got.join(",") != all_vim {
                wrong.push(format!(
                    "{pat:?} on {text:?}: {} vs vim {all_vim}",
                    got.join(",")
                ));
            }
        }
        assert!(
            rows > 250 && compared > 100,
            "corpus must load ({rows}, {compared})"
        );
        assert!(
            wrong.is_empty(),
            "{} differ:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }

    /// `backward` is the last match of the walk that starts before the
    /// cursor, `forward` the first that starts at or after it (an overlapping
    /// match inside an earlier one included).
    #[test]
    fn backward_and_forward_follow_the_walk() {
        for line in CORPUS.lines().filter(|l| !l.starts_with('#')) {
            let [pat, text, ..] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!("row {line:?}");
            };
            let (pat, text) = (unescape(pat), unescape(text));
            let buf = Buffer::from_text(&text);
            let query = compile(&pat);
            let walk = all(&buf, &query).unwrap();
            for from in (0..=text.len()).filter(|&b| text.is_char_boundary(b)) {
                let last_before = walk.iter().rev().find(|m| m.start.get() < from).copied();
                assert_eq!(
                    backward(&buf, from, &query).unwrap(),
                    last_before,
                    "{pat:?} on {text:?} backward from {from}"
                );
                if let Some(first) = forward(&buf, from, &query).unwrap() {
                    assert!(first.start.get() >= from, "{pat:?} forward from {from}");
                }
            }
        }
    }
}

mod walk_edges {
    use super::*;

    #[test]
    fn an_empty_match_advances_a_whole_character_of_any_width() {
        // 1, 2, 3 and 4-byte characters: boundaries 0 1 3 6 10, and the end
        let text = "a\u{e9}\u{65e5}\u{1f600}";
        let buf = Buffer::from_text(text);
        assert_eq!(hits(&buf, "x*"), [(0, 0), (1, 1), (3, 3), (6, 6)]);
        assert_eq!(hits(&buf, "\\zs"), [(0, 0), (1, 1), (3, 3), (6, 6)]);
    }

    #[test]
    fn a_literal_search_finds_a_needle_wherever_it_sits() {
        let text = format!("{}needle{}", "x".repeat(5000), "y".repeat(5000));
        let buf = Buffer::from_text(&text);
        assert_eq!(literal_from(&buf, 0, b"needle"), Some((5000, 5006)));
        assert_eq!(literal_from(&buf, 5000, b"needle"), Some((5000, 5006)));
        assert_eq!(literal_from(&buf, 5001, b"needle"), None);
        assert_eq!(literal_from(&buf, 4999, b"ed"), Some((5002, 5004)));
        // every split of the needle across chunk edges is whole in the window
        for at in (0..text.len() - 6).step_by(331) {
            let mut text = "x".repeat(10_000);
            text.replace_range(at..at + 6, "needle");
            let buf = Buffer::from_text(&text);
            assert_eq!(
                literal_from(&buf, 0, b"needle"),
                Some((at, at + 6)),
                "at {at}"
            );
        }
        // nothing to find, or no room to find it
        assert_eq!(literal_from(&buf, 0, b""), None);
        assert_eq!(literal_from(&buf, text.len(), b"y"), None);
        assert_eq!(
            literal_from(&buf, text.len() - 1, b"y"),
            Some((text.len() - 1, text.len()))
        );
        assert_eq!(literal_from(&buf, text.len() - 1, b"yy"), None);
        assert_eq!(literal_from(&buf, 1 << 40, b"y"), None);
        // a start inside a character moves up to the next boundary
        let buf = Buffer::from_text("\u{e9}e\u{e9}");
        assert_eq!(literal_from(&buf, 1, "\u{e9}".as_bytes()), Some((3, 5)));
    }

    #[test]
    fn groups_stop_where_a_final_dollar_held() {
        let buf = Buffer::from_text("ab\r\ncd\r\n");
        let query = CompiledQuery::compile("\\(b\\)$", false).unwrap();
        let mut seen = Vec::new();
        visit_captures(&buf, &query, 0, |m, groups| {
            seen.push((m.start.get(), m.end.get(), groups.to_vec()));
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].0, seen[0].1), (1, 2));
        assert_eq!(seen[0].2, [Some(hit(1, 2))]);
    }

    #[test]
    fn a_walk_from_the_middle_keeps_the_text_before_it_as_context() {
        let buf = Buffer::from_text("xab ab");
        let query = CompiledQuery::compile("\\<ab", false).unwrap();
        let mut seen = Vec::new();
        visit_captures(&buf, &query, 1, |m, _| {
            seen.push((m.start.get(), m.end.get()));
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(seen, [(4, 6)]);
    }
}

fn compile(pat: &str) -> CompiledQuery {
    CompiledQuery::compile(pat, false).unwrap()
}

#[test]
fn forward_skips_a_match_that_overlaps_an_earlier_one() {
    // vim scans the line from its start a match at a time (`cpo` has `c`)
    let buf = Buffer::from_text("abab");
    assert_eq!(forward(&buf, 1, &compile("\\w\\+")).unwrap(), None);
    let buf = Buffer::from_text("aaa\n");
    assert_eq!(forward(&buf, 1, &compile("aa")).unwrap(), None);
    // the next match after the one holding the cursor is still found
    let buf = Buffer::from_text("aaaa aa\n");
    let hit = forward(&buf, 1, &compile("aa")).unwrap().unwrap();
    assert_eq!((hit.start.get(), hit.end.get()), (2, 4));
    // a match running past the line end does not carry the scan along
    let buf = Buffer::from_text("a\nb\nab\n");
    let hit = forward(&buf, 1, &compile("b\\|a\\nb")).unwrap().unwrap();
    assert_eq!((hit.start.get(), hit.end.get()), (2, 3));
}

#[test]
fn forward_finds_no_match_on_the_line_after_a_final_line_break() {
    let buf = Buffer::from_text("ab\n\nab\n");
    let query = compile("^$");
    assert_eq!(forward(&buf, 4, &query).unwrap(), None);
    let hit = forward(&buf, 0, &query).unwrap().unwrap();
    assert_eq!((hit.start.get(), hit.end.get()), (3, 3));
    // a buffer with no final line break ends its last line at the end
    let buf = Buffer::from_text("ab");
    let query = compile("\\>");
    let hit = forward(&buf, 0, &query).unwrap().unwrap();
    assert_eq!((hit.start.get(), hit.end.get()), (2, 2));
    assert_eq!(
        forward(&buf, 1, &query).unwrap().map(|m| m.start.get()),
        Some(2)
    );
    let empty = Buffer::from_text("");
    assert_eq!(
        forward(&empty, 0, &compile("^"))
            .unwrap()
            .map(|m| m.start.get()),
        Some(0)
    );
}

#[test]
fn forward_at_the_buffer_end() {
    let at = |text: &str, from: usize, pat: &str| {
        forward(&Buffer::from_text(text), from, &compile(pat))
            .unwrap()
            .map(|m| (m.start.get(), m.end.get()))
    };
    // a match ending exactly at the end
    assert_eq!(at("xab", 1, "ab"), Some((1, 3)));
    assert_eq!(at("xab", 2, "ab"), None);
    // a cursor at `len`
    assert_eq!(at("ab", 2, "b"), None);
    assert_eq!(at("ab", 2, "$"), Some((2, 2)));
    // an empty match at the end, and empty matches stepping along
    assert_eq!(at("abc", 1, "x*"), Some((1, 1)));
    // on the last line nothing is left after a match that reaches the end
    assert_eq!(at("ab", 1, "ab\\|$"), None);
    assert_eq!(at("a\nab", 3, "ab\\|$"), None);
}

#[test]
fn empty_matches_step_over_whole_characters_of_every_width() {
    // x* matches empty at each character start, one match per character
    let text = "a\u{e9}\u{20ac}\u{1f600}b";
    let buf = Buffer::from_text(text);
    assert_eq!(
        hits(&buf, "x*"),
        vec![(0, 0), (1, 1), (3, 3), (6, 6), (10, 10)]
    );
}

#[test]
fn a_literal_straddling_a_chunk_boundary_is_found_from_anywhere_before_it() {
    let filler = "a".repeat(5000);
    for at in 0..4990 {
        let mut text = filler.clone();
        text.replace_range(at..at + 3, "xyz");
        let buf = Buffer::from_text(&text);
        assert_eq!(literal_from(&buf, 0, b"xyz"), Some((at, at + 3)), "{at}");
        assert_eq!(literal_from(&buf, at, b"xyz"), Some((at, at + 3)), "{at}");
        assert_eq!(literal_from(&buf, at + 1, b"xyz"), None, "{at}");
        assert_eq!(
            literal_from(&buf, at.saturating_sub(40), b"xyz"),
            Some((at, at + 3))
        );
    }
}

#[test]
fn a_literal_needle_that_fits_exactly_at_the_end_is_found() {
    let buf = Buffer::from_text("abcabc");
    assert_eq!(literal_from(&buf, 3, b"abc"), Some((3, 6)));
    assert_eq!(literal_from(&buf, 4, b"abc"), None);
    assert_eq!(literal_from(&buf, 0, b"c"), Some((2, 3)));
    assert_eq!(literal_from(&buf, 3, b""), None);
    assert_eq!(literal_from(&buf, 99, b"c"), None);
}

#[test]
fn empty_matches_far_into_a_long_text_keep_their_character_starts() {
    // past the first chunk the byte under the match is read relative to its own chunk
    let text = "\u{e9}".repeat(3000);
    let buf = Buffer::from_text(&text);
    let found = hits(&buf, "x*");
    assert_eq!(found.len(), 3000);
    assert!(found
        .iter()
        .enumerate()
        .all(|(n, &(s, e))| s == 2 * n && e == s));
}

#[test]
fn a_two_byte_literal_straddling_a_chunk_boundary_is_found() {
    let filler = "a".repeat(5000);
    for at in 0..4990 {
        let mut text = filler.clone();
        text.replace_range(at..at + 2, "xy");
        let buf = Buffer::from_text(&text);
        assert_eq!(literal_from(&buf, 0, b"xy"), Some((at, at + 2)), "{at}");
    }
}

#[test]
fn bounded_capture_walk_matches_full_walk_across_line_windows() {
    let buf = Buffer::from_text("alpha beta\nalpha\n\nbeta alpha\na\nb\n");
    for query in [
        compile("alpha"),
        compile("^"),
        compile("$"),
        compile("a*"),
        compile("a\\nb"),
        crate::compile_project("alpha", "alpha", false).unwrap(),
    ] {
        let mut full = Vec::new();
        visit_captures(&buf, &query, 0, |hit, _| {
            full.push((hit.start.get(), hit.end.get()));
            ControlFlow::Continue(())
        })
        .unwrap();
        let mut chunked = Vec::new();
        let mut cursor = 0usize;
        for line in 0..=buf.last_content_line() {
            let stop = if line < buf.last_content_line() {
                buf.line_start(line + 1)
            } else {
                buf.len_bytes()
            };
            cursor = visit_captures_until(&buf, &query, cursor, stop, |hit, _| {
                chunked.push((hit.start.get(), hit.end.get()));
                ControlFlow::Continue(())
            })
            .unwrap();
        }
        assert_eq!(chunked, full, "pattern {:?}", query.source());
    }
}

#[test]
fn search_visit_captures_until_honours_bounds_multiline_and_break() {
    let buf = Buffer::from_text("aa\nbb\ncc\n");
    let q = compile("bb");
    assert!(!q.program().multiline);
    assert!(compile("a\\nb").program().multiline);
    assert!(compile("a\\rb").program().multiline);

    // Public wrapper returns exact resume offset (> 1), early-exits when from >= stop_at
    let mut hits = Vec::new();
    let next = crate::search_visit_captures_until(&buf, &q, 0, 3, |hit, _| {
        hits.push((hit.start.get(), hit.end.get()));
        ControlFlow::Continue(())
    })
    .unwrap();
    assert!(hits.is_empty());
    assert_eq!(next, 3);
    assert_eq!(
        crate::search_visit_captures_until(&buf, &q, 3, 3, |_, _| ControlFlow::Continue(()))
            .unwrap(),
        3
    );
    assert_eq!(
        crate::search_visit_captures_until(&buf, &q, 99, 99, |_, _| ControlFlow::Continue(()))
            .unwrap(),
        99
    );

    // Full scan returns len + 1; Break returns end of non-empty match or next char for empty match
    let end = crate::search_visit_captures_until(&buf, &q, 3, buf.len_bytes(), |hit, _| {
        hits.push((hit.start.get(), hit.end.get()));
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(hits, [(3, 5)]);
    assert_eq!(end, buf.len_bytes() + 1);
    assert_eq!(
        crate::search_visit_captures_until(&buf, &q, 3, buf.len_bytes(), |_, _| {
            ControlFlow::Break(())
        })
        .unwrap(),
        5
    );
    assert_eq!(
        crate::search_visit_captures_until(&buf, &compile("^"), 0, buf.len_bytes(), |_, _| {
            ControlFlow::Break(())
        })
        .unwrap(),
        1
    );

    // Multiline pattern whose match starts past stop_at is not visited
    let ml = compile("bb\\ncc");
    let mut ml_hits = Vec::new();
    let ml_next = crate::search_visit_captures_until(&buf, &ml, 0, 3, |hit, _| {
        ml_hits.push((hit.start.get(), hit.end.get()));
        ControlFlow::Continue(())
    })
    .unwrap();
    assert!(ml_hits.is_empty());
    assert_eq!(ml_next, 3);
}
