use super::super::Flags;
use super::*;
use strop_grammar::{compile_project, CompiledQuery};

fn make_spec(
    query: CompiledQuery,
    replacement: &str,
    range: (usize, usize),
    global: bool,
    within: Vec<(usize, usize)>,
) -> SubstituteSpec {
    SubstituteSpec {
        range,
        within,
        pattern: query.source().to_owned(),
        query,
        replacement: replacement.to_owned(),
        flags: Flags {
            global,
            confirm: true,
            quiet: false,
            count_only: false,
            ..Flags::default()
        },
    }
}

#[test]
fn scanner_covers_debug_bounds_within_non_global_crlf_and_lookahead() {
    // Basic Scanner Debug, max_matches == 0, non-global, range_end, and done guard
    let buf = Buffer::from_text("aa aa\naa\n");
    let q = CompiledQuery::compile("aa", false).unwrap();
    let mut sc = Scanner::new(buf, make_spec(q.clone(), "bb", (0, 0), false, vec![])).unwrap();
    assert!(format!("{sc:?}").contains("Scanner"));
    let mut out = VecDeque::new();
    sc.scan_window(sc.range_stop, 0, &mut out).unwrap();
    assert!(out.is_empty() && !sc.done);
    sc.scan_window(sc.range_stop, 10, &mut out).unwrap();
    assert_eq!(out.len(), 1);
    assert!(sc.done);
    sc.scan_window(sc.range_stop, 10, &mut out).unwrap();
    assert_eq!(out.len(), 1);

    // Partial window (stop_at < range_stop) vs max_matches cap vs exact end of range
    let mut sc2 = Scanner::new(
        Buffer::from_text("aa aa\naa\n"),
        make_spec(q.clone(), "bb", (0, 1), true, vec![]),
    )
    .unwrap();
    let mut out2 = VecDeque::new();
    sc2.scan_window(6, 5, &mut out2).unwrap();
    assert_eq!(out2.len(), 2);
    assert!(!sc2.done);
    let mut sc3 = Scanner::new(
        Buffer::from_text("aa aa aa\n"),
        make_spec(q.clone(), "bb", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut out3 = VecDeque::new();
    sc3.scan_window(sc3.range_stop, 2, &mut out3).unwrap();
    assert_eq!(out3.len(), 2);
    assert!(!sc3.done);

    // Exact range_stop < len boundary with max_matches == 1: match ends right at range_stop -> done
    let nl_aa = CompiledQuery::compile("aa\\n", false).unwrap();
    let mut sc_exact = Scanner::new(
        Buffer::from_text("aa\naa\n"),
        make_spec(nl_aa, "bb\n", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut exact_out = VecDeque::new();
    sc_exact
        .scan_window(sc_exact.range_stop, 1, &mut exact_out)
        .unwrap();
    assert_eq!(exact_out.len(), 1);
    assert!(sc_exact.done);

    // EOF anchor on last line without trailing newline (range_stop == len)
    let dollar = compile_project("$", "$", false).unwrap();
    let mut sc_eof = Scanner::new(
        Buffer::from_text("a"),
        make_spec(dollar, "!", (0, 0), true, vec![]),
    )
    .unwrap();
    sc_eof.cursor = 1;
    let mut eof_out = VecDeque::new();
    sc_eof
        .scan_window(sc_eof.range_stop, 1, &mut eof_out)
        .unwrap();
    assert_eq!(eof_out.len(), 1);
    assert!(sc_eof.done);

    // CRLF: Vim `a\n` matches across `\r\n` (hit.end > line_end, succeeds);
    // Vim `x*` on `a\r\n` matches at 0 and 1 (== range_end), breaks at 2 (> range_end);
    // project `a` ending right at line_end succeeds; project `$` at byte 2 (> range_end) succeeds;
    // project `a\r` splitting CRLF errors and marks done.
    let crlf_text = "a\r\nb\r\n";
    let vim_crlf = CompiledQuery::compile("a\\n", false).unwrap();
    let mut sc_vc = Scanner::new(
        Buffer::from_text(crlf_text),
        make_spec(vim_crlf, "X", (0, 1), true, vec![]),
    )
    .unwrap();
    let mut vc_out = VecDeque::new();
    sc_vc.scan_window(sc_vc.range_stop, 5, &mut vc_out).unwrap();
    assert_eq!(vc_out.len(), 1);

    let vim_z = CompiledQuery::compile("x*", false).unwrap();
    let mut sc_vz = Scanner::new(
        Buffer::from_text("a\r\n"),
        make_spec(vim_z, "!", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut vz_out = VecDeque::new();
    sc_vz
        .scan_window(sc_vz.range_stop, 10, &mut vz_out)
        .unwrap();
    assert_eq!(vz_out.len(), 2);
    assert!(sc_vz.done);

    let pq_a = compile_project("a", "a", false).unwrap();
    let mut psc_a = Scanner::new(
        Buffer::from_text(crlf_text),
        make_spec(pq_a, "X", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut pa_out = VecDeque::new();
    psc_a.scan_window(psc_a.range_stop, 5, &mut pa_out).unwrap();
    assert_eq!(pa_out.len(), 1);

    let pq_eol = compile_project("$", "$", false).unwrap();
    let mut psc_eol = Scanner::new(
        Buffer::from_text(crlf_text),
        make_spec(pq_eol, "X", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut peol_out = VecDeque::new();
    assert!(psc_eol
        .scan_window(psc_eol.range_stop, 5, &mut peol_out)
        .is_err());
    assert!(psc_eol.done);

    let pq_cr = compile_project("a\\r", "a\\r", false).unwrap();
    let mut psc_cr = Scanner::new(
        Buffer::from_text(crlf_text),
        make_spec(pq_cr, "X", (0, 1), true, vec![]),
    )
    .unwrap();
    let mut pcr_out = VecDeque::new();
    assert!(psc_cr
        .scan_window(psc_cr.range_stop, 10, &mut pcr_out)
        .is_err());
    assert!(psc_cr.done);

    // Visual `within` boundary: start == span.0 & end < span.1 included; end == span.1 excluded
    let vbuf = Buffer::from_text("aa aa aa\n");
    let mut vsc = Scanner::new(
        vbuf,
        make_spec(q.clone(), "X", (0, 0), true, vec![(3, 5), (6, 9)]),
    )
    .unwrap();
    let mut vout = VecDeque::new();
    vsc.scan_window(vsc.range_stop, 10, &mut vout).unwrap();
    assert_eq!(vout.len(), 1);
    assert_eq!(vout[0].range, Range::charwise(6, 8));

    // Empty match with empty replacement skipped; empty match with non-empty replacement kept
    let caret = CompiledQuery::compile("^", false).unwrap();
    let mut esc1 = Scanner::new(
        Buffer::from_text("x\n"),
        make_spec(caret.clone(), "", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut eout = VecDeque::new();
    esc1.scan_window(esc1.range_stop, 10, &mut eout).unwrap();
    assert!(eout.is_empty());
    let mut esc2 = Scanner::new(
        Buffer::from_text("x\n"),
        make_spec(caret, "P", (0, 0), true, vec![]),
    )
    .unwrap();
    esc2.scan_window(esc2.range_stop, 10, &mut eout).unwrap();
    assert_eq!(eout.len(), 1);

    // Lookahead honors capped flag, exact 256-line range, >256-line cap, and 1000+ count cap
    let text_256 = "zz\n".repeat(LOOKAHEAD_LINES);
    let mut sc256 = Scanner::new(
        Buffer::from_text(&text_256),
        make_spec(q.clone(), "Y", (0, LOOKAHEAD_LINES - 1), true, vec![]),
    )
    .unwrap();
    let mut q256 = VecDeque::new();
    let mut capped = true;
    sc256.lookahead(&mut q256, 0, &mut capped).unwrap();
    assert!(q256.is_empty() && !sc256.done);
    capped = false;
    sc256.lookahead(&mut q256, 0, &mut capped).unwrap();
    assert!(sc256.done);

    let text_300 = "zz\n".repeat(LOOKAHEAD_LINES + 40);
    let mut sc300 = Scanner::new(
        Buffer::from_text(&text_300),
        make_spec(q.clone(), "Y", (0, LOOKAHEAD_LINES + 39), true, vec![]),
    )
    .unwrap();
    let mut q300 = VecDeque::new();
    let mut capped300 = false;
    sc300.lookahead(&mut q300, 0, &mut capped300).unwrap();
    assert!(!capped300 && !sc300.done && sc300.lines_scanned() == LOOKAHEAD_LINES);

    let many_aa = "aa ".repeat(COUNT_LIMIT + 5);
    let mut sc_cap = Scanner::new(
        Buffer::from_text(&many_aa),
        make_spec(q.clone(), "bb", (0, 0), true, vec![]),
    )
    .unwrap();
    let mut q_cap = VecDeque::new();
    let mut capped_many = false;
    sc_cap.lookahead(&mut q_cap, 0, &mut capped_many).unwrap();
    assert!(capped_many && !sc_cap.done);

    // Uncached begin_confirm_spec on large buffer exercises find_next, advance_confirm, and drain_all
    let mut text_far = String::from("aa\n");
    text_far.push_str(&"zz\n".repeat(LOOKAHEAD_LINES + 10));
    text_far.push_str("aa\n");
    text_far.push_str(&"zz\n".repeat(10));
    text_far.push_str("aa\n");
    text_far.push_str(&"zz\n".repeat(LOOKAHEAD_LINES + 10));
    text_far.push_str("aa\n");
    let mut editor = Editor::new(Buffer::from_text(&text_far));
    let last_line = editor.buf().last_content_line();
    begin_confirm_spec(
        &mut editor,
        make_spec(q, "bb", (0, last_line), true, vec![]),
    )
    .unwrap();
    assert!(confirm_active(&editor));
    assert!(confirm_lines_scanned(&editor).unwrap() <= LOOKAHEAD_LINES);
    feed_confirm(&mut editor, Key::Char('y'));
    assert!(confirm_active(&editor));
    // After finding match 2, advance_confirm's lookahead must scan past match 2 (reaching match 3)
    assert!(confirm_lines_scanned(&editor).unwrap() > LOOKAHEAD_LINES + 20);
    feed_confirm(&mut editor, Key::Char('a'));
    assert!(!confirm_active(&editor));
    assert_eq!(editor.message(), "4 substitutions");
}

#[test]
fn snippets_quiet_and_stop_helpers_cover_boundaries() {
    // Exact SNIPPET_SCAN_BYTES (256) vs 257 bytes truncation using zero-width chars so width < 32
    let exact = format!("a{}", "\u{200b}".repeat(85));
    assert_eq!(exact.len(), SNIPPET_SCAN_BYTES);
    let over = format!("ab{}", "\u{200b}".repeat(85));
    assert_eq!(over.len(), SNIPPET_SCAN_BYTES + 1);
    let b_exact = Buffer::from_text(&exact);
    assert!(!matched_snippet(&b_exact, Range::charwise(0, SNIPPET_SCAN_BYTES)).ends_with('…'));
    let b_over = Buffer::from_text(&over);
    assert!(matched_snippet(&b_over, Range::charwise(0, SNIPPET_SCAN_BYTES + 1)).ends_with('…'));
    assert_eq!(format_snippet("abc", true), "abc…");
    assert_eq!(format_snippet("abc", false), "abc");

    // `cn` (confirm + count_only) counts without opening confirmation (substitute/mod.rs)
    let mut ed = Editor::new(Buffer::from_text("hello\n"));
    ed.feed_text(":%s/hello/world/cn\r");
    assert!(!confirm_active(&ed));
    assert_eq!(ed.buf().text().to_string(), "hello\n");

    // Quiet `e` flag silences missing pattern in both uncached begin_confirm_spec and cached preview
    let miss_q = CompiledQuery::compile("nope", false).unwrap();
    assert!(begin_confirm_spec(
        &mut ed,
        make_spec(miss_q.clone(), "x", (0, 0), false, vec![])
    )
    .is_err());
    let mut quiet_spec = make_spec(miss_q, "x", (0, 0), false, vec![]);
    quiet_spec.flags.quiet = true;
    begin_confirm_spec(&mut ed, quiet_spec).unwrap();
    assert!(!confirm_active(&ed));

    ed.feed_text(":%s/nope/x/ce");
    let _ = ed.substitute_preview();
    ed.feed(Key::Enter);
    assert!(!confirm_active(&ed));
    assert!(!ed.message().contains("pattern not found"));

    // stop_changed and stop_failed close confirm and report their exact messages
    ed.feed_text(":%s/hello/world/gc\r");
    assert!(confirm_active(&ed));
    stop_changed(&mut ed);
    assert!(!confirm_active(&ed));
    assert_eq!(ed.message(), "substitute stopped: the buffer changed");

    ed.feed_text(":%s/hello/world/gc\r");
    assert!(confirm_active(&ed));
    stop_failed(&mut ed, "disk full".into());
    assert!(!confirm_active(&ed));
    assert!(ed.message().contains("substitution failed: disk full"));
}
