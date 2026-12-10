//! Matches (`gn`), surround adds, word runs, spec texts, cursor sets and
//! cancellation: the rest of `resolve/mod.rs`'s surface, over the same texts.

use super::{answer, check, TEXTS};
use crate::resolve::words::word_run;
use crate::{
    cursor_after_refusal, parse, plan, resolve, resolve_many, resolve_many_cancellable,
    CompiledQuery, Parse, Target,
};
use std::sync::atomic::{AtomicBool, Ordering};
use strop_core::Buffer;

fn command(keys: &str) -> crate::Command {
    match parse(keys) {
        Parse::Complete(c) => c,
        other => panic!("{keys}: {other:?}"),
    }
}

fn points(text: &str) -> impl Iterator<Item = usize> + '_ {
    (0..text.len()).filter(|&at| text.is_char_boundary(at))
}

fn range_of(r: &crate::Resolved) -> String {
    let (s, e) = (r.range.start.get(), r.range.end.get());
    format!("{s}..{e}{}", if r.range.is_linewise() { "L" } else { "" })
}

/// `gn` / `gN` with a query, from every offset.
fn matched(text: &str, pattern: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let mut c = command(keys);
    let Target::Match { query, .. } = &mut c.target else {
        panic!("{keys} is not a match")
    };
    *query = Some(CompiledQuery::compile(pattern, false).unwrap());
    points(text)
        .map(|at| {
            resolve(&buf, at, &c)
                .unwrap()
                .map_or("-".into(), |r| range_of(&r))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn matches_select_the_golden_ranges() {
    let cases = [
        ("foo bar foo baz foo\n", "foo"),
        ("aaaa aa\n", "aa"),
        ("x\nfoo\nbar foo\n", "foo\\nbar"),
        ("ab\n\nab\n", "^$"),
        ("one two\nthree\n", "\\w\\+"),
    ];
    let mut out = String::new();
    for (text, pattern) in cases {
        for keys in ["dgn", "dgN", "d2gn", "d2gN", "d3gn", "gn", "gN", "2gn"] {
            out.push_str(&format!(
                "{pattern}|{keys}|{}\n",
                matched(text, pattern, keys)
            ));
        }
    }
    check("match.txt", include_str!("match.txt"), &out);
}

/// The range and the two delimiter places of a surround.
fn surrounded(text: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let c = command(keys);
    points(text)
        .map(|at| match resolve(&buf, at, &c).unwrap() {
            None => "-".to_string(),
            Some(r) => {
                let pair = r.pair.map_or("none".into(), |(a, b)| {
                    format!(
                        "{}..{}+{}..{}",
                        a.start.get(),
                        a.end.get(),
                        b.start.get(),
                        b.end.get()
                    )
                });
                format!("{}[{pair}]o{}", range_of(&r), r.origin)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn surrounds_resolve_to_the_golden_pairs() {
    let texts = [
        "foo bar (baz) \"q\"\n  indent line\n\nlast",
        "a (b [c] d) e\n",
    ];
    let keys = [
        "mss(", "mss\"", "msw)", "msiw(", "msaw\"", "ms2w)", "msip}", "msap)", "ms$]", "ms0)",
        "msfa\"", "msG)", "msgg(", "msj)", "msk)", "ms%)", "mdb", "md(", "mdm", "md\"", "mr(b",
        "mr([", "mrm\"", "2mdb", "2mdm",
    ];
    let mut out = String::new();
    for text in texts {
        for k in keys {
            out.push_str(&format!("{}|{k}|{}\n", text.len(), surrounded(text, k)));
        }
    }
    check("surround.txt", include_str!("surround.txt"), &out);
}

#[test]
fn word_runs_are_the_golden_runs() {
    let mut out = String::new();
    for (name, text) in TEXTS {
        let runs: Vec<String> = (0..=text.len() + 1)
            .map(|at| {
                word_run(&Buffer::from_text(text), at)
                    .map_or("-".into(), |(s, e)| format!("{s}..{e}"))
            })
            .collect();
        out.push_str(&format!("{name}|{}\n", runs.join(" ")));
    }
    check("wordrun.txt", include_str!("wordrun.txt"), &out);
}

#[test]
fn spec_texts_are_the_golden_texts() {
    let buf = Buffer::from_text(TEXTS[0].1);
    let mut out = String::new();
    for k in super::MOTIONS
        .iter()
        .chain(super::COUNTED)
        .chain(super::OPERATED)
    {
        for at in [1, 12] {
            let spec = resolve(&buf, at, &command(k))
                .unwrap()
                .map_or("-".into(), |r| r.spec);
            out.push_str(&format!("{k}@{at}|{spec}\n"));
        }
    }
    check("specs.txt", include_str!("specs.txt"), &out);
}

#[test]
fn cursor_sets_plan_disjoint_targets() {
    let buf = Buffer::from_text("foo bar baz\nqux\n");
    let dw = command("dw");
    let many = resolve_many(&buf, &[5, 0, 2, 12], &dw).unwrap();
    let ranges: Vec<_> = many.iter().map(|r| range_of(r.as_ref().unwrap())).collect();
    assert_eq!(ranges, ["5..8", "0..4", "2..4", "12..15"]);
    let planned = plan(&buf, &[5, 0, 2, 12], &dw).unwrap().unwrap();
    let got: Vec<_> = planned
        .targets
        .iter()
        .map(|t| {
            (
                t.cursor,
                t.range.start.get(),
                t.range.end.get(),
                t.origin,
                t.motion_target,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (0, 0, 4, 0, Some(4)),
            (5, 5, 8, 5, Some(8)),
            (12, 12, 15, 12, Some(14))
        ]
        .map(|(c, s, e, o, m)| (c, s, e, o, m))
    );
    // nothing resolves: no plan
    let down = command("dj");
    assert!(plan(&buf, &[12], &down).unwrap().is_none());
    assert!(plan(&buf, &[], &dw).unwrap().is_none());
    // a duplicate range keeps one target
    let same = plan(&buf, &[0, 0], &dw).unwrap().unwrap();
    assert_eq!(same.targets.len(), 1);
}

#[test]
fn cancellation_stops_every_cursor() {
    let buf = Buffer::from_text("foo bar\n");
    let dw = command("dw");
    let flag = AtomicBool::new(false);
    let ok = resolve_many_cancellable(&buf, &[0, 4], &dw, &flag).unwrap();
    assert_eq!(
        ok.iter()
            .map(|r| range_of(r.as_ref().unwrap()))
            .collect::<Vec<_>>(),
        ["0..4", "4..7"]
    );
    flag.store(true, Ordering::Release);
    assert!(resolve_many_cancellable(&buf, &[0, 4], &dw, &flag).is_err());
    assert!(resolve_many_cancellable(&buf, &[], &dw, &flag)
        .unwrap()
        .is_empty());
}

#[test]
fn a_refused_word_object_leaves_the_cursor_on_the_last_character() {
    let after =
        |text: &str, keys: &str| cursor_after_refusal(&Buffer::from_text(text), &command(keys));
    assert_eq!(after("foo\nbar\n", "diw"), Some(6));
    assert_eq!(after("foo\nbar\n", "daW"), Some(6));
    assert_eq!(after("foo", "diw"), Some(2));
    assert_eq!(after("", "diw"), Some(0));
    assert_eq!(after("foo\nbar\n", "dip"), None);
    assert_eq!(after("foo\nbar\n", "dw"), None);
    assert_eq!(after("foo\nbar\n", "d\u{16}iw"), None);
}

#[test]
fn answers_are_stable_for_a_motion_with_no_operator() {
    let buf = Buffer::from_text("a b\n");
    assert_eq!(answer(&buf, 0, "w"), "2");
}
