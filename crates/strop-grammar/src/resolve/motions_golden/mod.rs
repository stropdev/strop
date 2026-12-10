//! Motions and operator ranges, swept from every offset of curated texts.
//! The goldens were read against Vim's motion rules before freezing
//! (`UPDATE_GOLDEN=1` rewrites `motions.txt`).

use crate::{parse, resolve, Parse};
use strop_core::Buffer;

/// The result of `keys` from `at`: `-` (nothing), the cursor target for a
/// bare motion, or the operated range as `start..end` with `L` linewise, `I`
/// inclusive, `!` for the exclusive-linewise adjustment and `o<n>` when the
/// origin is not the start.
fn answer(buf: &Buffer, at: usize, keys: &str) -> String {
    let Parse::Complete(command) = parse(keys) else {
        panic!("{keys}")
    };
    let Some(r) = resolve(buf, at, &command).unwrap() else {
        return "-".into();
    };
    let (start, end) = (r.range.start.get(), r.range.end.get());
    let mut s = String::new();
    if command.op.is_none() {
        s.push_str(&r.motion_target.map_or("?".into(), |t| t.to_string()));
    } else {
        s.push_str(&format!("{start}..{end}"));
        if r.range.is_linewise() {
            s.push('L');
        } else if r.range.inclusive() {
            s.push('I');
        }
        if r.end_adjusted {
            s.push('!');
        }
        if r.origin != start {
            s.push_str(&format!("o{}", r.origin));
        }
    }
    s
}

fn sweep(text: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    (0..text.len())
        .filter(|&at| text.is_char_boundary(at))
        .map(|at| answer(&buf, at, keys))
        .collect::<Vec<_>>()
        .join(" ")
}

const TEXTS: &[(&str, &str)] = &[
    (
        "words",
        "foo bar_baz  qux.quux (a)\tz\n  indent  w\n\nlast one\n",
    ),
    ("punct", "a-b.c  --  x,y;z!!  \n\t\n  foo\n"),
    (
        "unicode",
        "caf\u{e9} na\u{ef}ve \u{65e5}\u{672c}\u{8a9e} ok\ne\u{301}x y\n",
    ),
    ("lines", "one\n  two\n\n\n    three  \nfour\n"),
    ("find", "a,b,c.d a,b\nfoo(bar) [x] {y}\n  \n"),
    ("brackets", "if (a[0] == {b}) { c(d) }\n  (x\n  y)\n[z]\n"),
    ("tail", "short\nno newline at end"),
    ("empty", ""),
    ("blank", "\n\n"),
];

const MOTIONS: &[&str] = &[
    "h", "l", "j", "k", "w", "b", "e", "W", "B", "E", "ge", "gE", "0", "^", "$", "g_", "_", "|",
    "-", "+", "{", "}", "(", ")", "%", "[(", "[{", "])", "]}", "gg", "G", "H", "M", "L", "fa",
    "Fa", "ta", "Ta", "f,", "F,", "t,", "T,", "fé", "gj", "gk", "g0", "g$", "g^", "101%", "100%",
    "1%",
];

const COUNTED: &[&str] = &[
    "2h", "3l", "2j", "2k", "2w", "3w", "2b", "3b", "2e", "3e", "2W", "2B", "2E", "2ge", "2gE",
    "3|", "9|", "2-", "2+", "2{", "2}", "2(", "2)", "2%", "50%", "2[(", "2])", "1G", "2G", "3G",
    "9G", "3gg", "2H", "2L", "2fa", "2Fa", "2ta", "2Ta", "2f,", "3f,", "2t,", "2_", "2$", "3$",
    "3gj", "3gk", "9gj", "9gk",
];

const OPERATED: &[&str] = &[
    "dw", "cw", "dW", "cW", "d2w", "c2w", "db", "cb", "de", "ce", "dE", "dB", "dge", "dgE", "dh",
    "dl", "dj", "dk", "d$", "d0", "d^", "dg_", "d_", "d2_", "d|", "d-", "d+", "d{", "d}", "d(",
    "d)", "d2}", "d%", "d[(", "d])", "d[{", "d]}", "dgg", "dG", "d2G", "dH", "dL", "dM", "dfa",
    "dFa", "dta", "dTa", "d2fa", "d;", "d,", "dvw", "dvj", "dvb", "dve", "dVw", "dVe", "dvl",
    "dvh", "dvk", "dv$", "dv0", "dvfa", "dvta", "dv}", "dv%", "dvG", "dgj", "dgk", "d2gj", "d2gk",
    "d9gj", "d50%", "d101%", "d1%", "y2gj", "cgj", "yw", "yb", "ye", "yj", "yk", "y$", "y0", "y^",
    "yG", "ygg", "y}", "y{", "y)", "y(", "yfa", "yta", "cc", "dd", "d2d", "d3d", "yy", "y2y", ">>",
    "2>>", ">j", "<k", "gUw", "g~e", "gUU", "g?w",
];

fn table(name: &str, keys: &[&str]) -> String {
    let mut out = String::new();
    for (tname, text) in TEXTS {
        for k in keys {
            out.push_str(&format!("{name}|{tname}|{k}|{}\n", sweep(text, k)));
        }
    }
    out
}

/// Known divergences from Vim that the tables freeze: written as `#` lines at
/// the top of each file, and ignored by the comparison.
const NOTES: &str = "# Known divergences from Vim frozen below (fix them, then regenerate):\n\
# - stropdev/strop#683: j/k keep the byte column over tabs (Vim keeps the display column)\n\
# - stropdev/strop#684: dl/dvl split a base character from its combining mark\n";

fn check(file: &str, golden: &str, got: &str) {
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(
            format!(
                "{}/src/resolve/motions_golden/{file}",
                env!("CARGO_MANIFEST_DIR")
            ),
            format!("{NOTES}{got}"),
        )
        .unwrap();
    }
    let golden: String = golden
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect();
    for (g, w) in got.lines().zip(golden.lines()) {
        assert_eq!(g, w);
    }
    assert_eq!(got, golden);
}

#[test]
fn motions_land_where_the_golden_table_says() {
    check(
        "motions.txt",
        include_str!("motions.txt"),
        &table("motion", MOTIONS),
    );
}

#[test]
fn counted_motions_land_where_the_golden_table_says() {
    check(
        "counted.txt",
        include_str!("counted.txt"),
        &table("counted", COUNTED),
    );
}

#[test]
fn operator_ranges_match_the_golden_table() {
    check(
        "operated.txt",
        include_str!("operated.txt"),
        &table("operated", OPERATED),
    );
}

/// Vim 9.1: `j` from a tab goes to the display column, so it lands on the last
/// `o` of `  foo`. Fails today (stropdev/strop#683).
#[test]
#[ignore = "stropdev/strop#683: j/k keep the byte column over tabs"]
fn j_from_a_tab_keeps_the_display_column() {
    let text = "ab  \n\t\n  foo\n";
    let buf = Buffer::from_text(text);
    assert_eq!(answer(&buf, 5, "j"), "11");
}

/// Vim 9.1: `dl` on `e` + U+0301 deletes both. Fails today (stropdev/strop#684).
#[test]
#[ignore = "stropdev/strop#684: dl splits a base character from its combining mark"]
fn dl_takes_the_combining_mark_with_its_base() {
    let text = "e\u{301}x y\n";
    let buf = Buffer::from_text(text);
    assert_eq!(answer(&buf, 0, "dl"), "0..3");
}

mod more;
