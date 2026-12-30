//! A project atom sees a complete line, not a span of a larger haystack:
//! even `\A`, `\z`, negated classes and `(?s:.)` obey the picker boundaries.
use super::{
    hit, Captures, CompiledQuery, ControlFlow, Input, QueryError, RopeCursor, SearchMatch,
};
use crate::resolve::check_cancel;
use regex_cursor::regex_automata::{Match, Span};
use strop_core::Buffer;

/// One walk's line matches, made buffer positions for the visitor.
struct Report<'a, V> {
    buf: &'a Buffer,
    query: &'a CompiledQuery,
    from: usize,
    /// The current line's start.
    base: usize,
    spans: Vec<Option<SearchMatch>>,
    /// Where to resume, once the visitor has stopped the walk.
    stopped_at: Option<usize>,
    visitor: V,
}

impl<V: FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>> Report<'_, V> {
    fn line_match(&mut self, m: Match, caps: Option<&Captures>) -> ControlFlow<()> {
        if self.query.cancelled() {
            return ControlFlow::Break(());
        }
        let base = self.base;
        let absolute = |span: Span| {
            hit(
                base.saturating_add(span.start),
                base.saturating_add(span.end),
            )
        };
        // Scan from the line start to retain the picker's non-overlap
        // and empty-match rules, even when `from` is inside a hit.
        let found = absolute(m.span());
        if found.start.get() < self.from {
            return ControlFlow::Continue(());
        }
        if let Some(caps) = caps {
            self.spans.clear();
            self.spans
                .extend(caps.iter().skip(1).map(|group| group.map(absolute)));
        }
        if (self.visitor)(found, &self.spans).is_continue() {
            return ControlFlow::Continue(());
        }
        self.stopped_at = Some(if found.end.get() > found.start.get() {
            found.end.get()
        } else {
            super::next_boundary(self.buf, found.start.get())
        });
        ControlFlow::Break(())
    }
}

pub(super) fn walk(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    groups: bool,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<(), QueryError> {
    walk_until(buf, query, from, buf.len_bytes(), groups, visitor).map(|_| ())
}

pub(super) fn walk_until(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    stop_at: usize,
    groups: bool,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<usize, QueryError> {
    let total_len = buf.len_bytes();
    let stop_at = stop_at.min(total_len);
    let end_bound = if stop_at < total_len {
        stop_at
    } else {
        total_len.saturating_add(1)
    };
    if from >= end_bound {
        check_cancel(query.cancel_flag())?;
        return Ok(from);
    }
    let prog = query.program();
    let first = buf.line_of(from);
    let mut report = Report {
        buf,
        query,
        from,
        base: buf.line_start(first),
        spans: Vec::new(),
        stopped_at: None,
        visitor,
    };
    for line in buf.text().lines_at(first) {
        let len = line.len_bytes();
        if query.cancelled() || len == 0 || report.base >= end_bound {
            // A trailing LF does not create another physical search row.
            break;
        }
        // Like the picker, strip only LF. A CR before it is searchable.
        let last = len.saturating_sub(1);
        let text = if line.byte(last) == b'\n' {
            line.byte_slice(..last)
        } else {
            line
        };
        let input = Input::new(RopeCursor::line(text, query.cancel_flag()));
        let flow = if groups {
            prog.regex.captures_iter(input).try_for_each(|caps| {
                let Some(m) = caps.get_match() else {
                    debug_assert!(false, "capture iterator yields only matches");
                    return ControlFlow::Continue(());
                };
                report.line_match(m, Some(&caps))
            })
        } else {
            prog.regex
                .find_iter(input)
                .try_for_each(|m| report.line_match(m, None))
        };
        if flow.is_break() {
            break;
        }
        report.base = report.base.saturating_add(len);
    }
    check_cancel(query.cancel_flag())?;
    Ok(report
        .stopped_at
        .unwrap_or_else(|| report.base.max(end_bound)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        compile_project, search_all, search_backward, search_forward, search_visit,
        search_visit_captures,
    };
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    fn query(pattern: &str) -> CompiledQuery {
        compile_project(pattern, pattern, false).unwrap()
    }

    fn hits(text: &str, pattern: &str) -> Vec<SearchMatch> {
        search_all(&Buffer::from_text(text), &query(pattern)).unwrap()
    }

    #[test]
    fn identity_includes_origin_source_pattern_and_builder_case_not_cancellation() {
        fn stamp(q: &CompiledQuery) -> u64 {
            let mut hash = DefaultHasher::new();
            q.hash(&mut hash);
            hash.finish()
        }
        let exact = query("a.b");
        let vim = CompiledQuery::compile("a.b", false).unwrap();
        assert!(!vim.is_project());
        assert!(exact.is_project());
        assert!(!exact.whole_word());
        for other in [
            vim,
            compile_project("a.b", r"a\.b", false).unwrap(),
            compile_project("a.b", "a.b", true).unwrap(),
            compile_project("other", "a.b", false).unwrap(),
        ] {
            assert_ne!(exact, other);
            assert_ne!(stamp(&exact), stamp(&other));
        }
        let stopped = query("a.b").cancellable(Arc::new(AtomicBool::new(true)));
        assert_eq!(exact, stopped);
        assert_eq!(stamp(&exact), stamp(&stopped));
    }

    #[test]
    fn literals_and_word_wrappers_are_already_in_the_picker_pattern() {
        let buf = Buffer::from_text("a.b axb A.B xa.b");
        let exact = compile_project("a.b", r"a\.b", false).unwrap();
        assert_eq!(exact.source(), "a.b");
        assert_eq!(search_all(&buf, &exact).unwrap(), [hit(0, 3), hit(13, 16)]);
        let word = compile_project("a.b", r"\b(?:a\.b)\b", true).unwrap();
        assert_eq!(word.source(), "a.b");
        assert_eq!(search_all(&buf, &word).unwrap(), [hit(0, 3), hit(8, 11)]);
        assert_eq!(
            search_all(&buf, &CompiledQuery::compile("a.b", false).unwrap())
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn unicode_groups_and_inline_case_overrides_are_rust_regex() {
        let buf = Buffer::from_text("É_ID é_id é_ID xé_ID\né_X");
        let q = compile_project("term", r"\bé_(?-i:ID|X)\b", true).unwrap();
        assert_eq!(
            search_all(&buf, &q).unwrap(),
            [hit(0, 5), hit(12, 17), hit(25, 29)]
        );
        assert_eq!(search_forward(&buf, 1, &q).unwrap(), Some(hit(12, 17)));
        assert_eq!(search_backward(&buf, 25, &q).unwrap(), Some(hit(12, 17)));
        let err = compile_project("plain", "(", false).unwrap_err();
        assert!(matches!(err, QueryError::InvalidProjectPattern(_)));
        assert!(err.to_string().starts_with("invalid project pattern: "));
    }

    #[test]
    fn lines_exclude_only_lf_and_anchors_cannot_see_the_rest_of_the_rope() {
        let text = "x\r\nx\n\nx";
        assert_eq!(hits(text, r"\Ax\z"), [hit(3, 4), hit(6, 7)]);
        assert_eq!(hits(text, r"^x\r?$"), [hit(0, 2), hit(3, 4), hit(6, 7)]);
        assert_eq!(hits(text, r"^$"), [hit(5, 5)]);
        assert_eq!(
            hits(text, r"$"),
            [hit(2, 2), hit(4, 4), hit(5, 5), hit(7, 7)]
        );
        for pattern in [r"(?s).+", r"[^z]+"] {
            assert_eq!(hits(text, pattern), [hit(0, 2), hit(3, 4), hit(6, 7)]);
        }
        assert!(hits(text, r"\s*\n").is_empty());
        assert!(hits("", r"^").is_empty());
        assert_eq!(hits("\n\n", r"^$"), [hit(0, 0), hit(1, 1)]);
    }

    #[test]
    fn rust_iteration_skips_adjacent_empty_hits_and_never_splits_a_character() {
        assert_eq!(hits("aé\n", "a*"), [hit(0, 1), hit(3, 3)]);
        assert_eq!(hits("éx", ""), [hit(0, 0), hit(2, 2), hit(3, 3)]);
        let buf = Buffer::from_text("aaa\naa");
        assert_eq!(
            search_forward(&buf, 1, &query("aa")).unwrap(),
            Some(hit(4, 6))
        );
        assert_eq!(
            search_forward(&buf, 6, &query("$")).unwrap(),
            Some(hit(6, 6))
        );
    }

    #[test]
    fn project_repeat_wraps_in_both_directions_across_zero_width_eof() {
        use crate::{resolve, Command, Motion, Target};
        let buf = Buffer::from_text("a\nb");
        let repeat = |from, motion| {
            let cmd = Command {
                op: None,
                register: None,
                count: None,
                target: Target::Motion(motion),
                force: None,
                keys: String::new(),
            };
            resolve(&buf, from, &cmd).unwrap().unwrap().motion_target
        };
        assert_eq!(repeat(1, Motion::Search(query("$"))), Some(3));
        assert_eq!(repeat(3, Motion::Search(query("$"))), Some(1));
        assert_eq!(repeat(1, Motion::SearchBackward(query("$"))), Some(3));
        assert_eq!(repeat(3, Motion::SearchBackward(query("$"))), Some(1));
    }

    #[test]
    fn capture_walk_from_mid_line_keeps_context_and_returns_buffer_offsets() {
        let buf = Buffer::from_text("a\nxa a\naé\na");
        let q = query(r"^(a)(é)?$");
        let mut seen = Vec::new();
        search_visit_captures(&buf, &q, 5, |m, groups| {
            seen.push((m, groups.to_vec()));
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(
            seen,
            [
                (hit(7, 10), vec![Some(hit(7, 8)), Some(hit(8, 10))]),
                (hit(11, 12), vec![Some(hit(11, 12)), None]),
            ]
        );
    }

    #[test]
    fn a_multi_chunk_line_is_one_haystack_and_a_stopped_walk_is_not_complete() {
        let text = format!("x\n{}!\na!", "a".repeat(8192));
        let buf = Buffer::from_text(&text);
        let q = query(r"\Aa+!\z");
        assert_eq!(
            search_all(&buf, &q).unwrap(),
            [hit(2, 8195), hit(8196, 8198)]
        );
        let stop = Arc::new(AtomicBool::new(false));
        let q = q.cancellable(stop.clone());
        let result = search_visit(&buf, &q, |_| {
            stop.store(true, Ordering::Release);
            ControlFlow::Continue(())
        });
        assert_eq!(result, Err(QueryError::Cancelled));
        assert_eq!(search_forward(&buf, 0, &q), Err(QueryError::Cancelled));
    }

    #[test]
    fn walk_boundaries_and_group_gate_match_spec() {
        let buf = Buffer::from_text("abc");
        let eof = query("$");
        // from == total_len still visits the zero-width match at EOF.
        assert_eq!(search_forward(&buf, 3, &eof).unwrap(), Some(hit(3, 3)));
        assert_eq!(search_forward(&buf, 4, &eof).unwrap(), None);

        // groups == false must not populate capture spans even when prog.groups > 0.
        let grouped = query("(a)");
        let mut captured_when_disabled = Vec::new();
        walk(&buf, &grouped, 0, false, |m, spans| {
            captured_when_disabled.push((m, spans.to_vec()));
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(captured_when_disabled, [(hit(0, 1), vec![])]);

        // Bounded stop_at strictly limits the visited lines and respects from >= stop_at.
        let lines = Buffer::from_text("a\na\na");
        let a = query("a");
        let mut seen = Vec::new();
        let next = walk_until(&lines, &a, 2, 2, false, |m, _| {
            seen.push(m);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert!(seen.is_empty());
        assert_eq!(next, 2);

        let mut bounded = Vec::new();
        let next = walk_until(&lines, &a, 0, 2, false, |m, _| {
            bounded.push(m);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(bounded, [hit(0, 1)]);
        assert_eq!(next, 2);

        // Full walk returns total_len + 1; Break returns the next offset after the match.
        let end_next = walk_until(&lines, &a, 0, lines.len_bytes(), false, |_, _| {
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(end_next, lines.len_bytes() + 1);
        let two = Buffer::from_text("ab\nab\n");
        let break_next = walk_until(&two, &query("ab"), 0, two.len_bytes(), false, |_, _| {
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(break_next, 2);
        let z_next = walk_until(&lines, &query("^"), 0, lines.len_bytes(), false, |_, _| {
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(z_next, 1);
    }
}
