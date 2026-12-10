//! The offset sweep (#681): `d` over the motions and text objects that
//! the grammar resolves, from every character of small texts chosen for
//! their edges (quotes after quotes, tabs, combining marks, blank and
//! whitespace lines, nesting, no final line break). The pull-request lane
//! runs every `STRIDE`-th position; `DIFF_SWEEP_FULL=1` (the nightly run)
//! runs them all. The cases a known divergence explains are always in, so a
//! fix that makes one agree fails the run until its entry is retired.
//! A case's name is its reproduction: `sweep/quotes@1:9/di"` (line, display column).

use super::Run;

/// Every `STRIDE`-th position in the pull-request lane.
const STRIDE: usize = 13;

const TEXTS: &[(&str, &str)] = &[
    (
        "words",
        "foo bar_baz  qux.quux (a)\tz\n  indent  w\n\nlast one\n",
    ),
    ("punct", "a-b.c  --  x,y;z!!  \n\t\n  foo\n"),
    ("lines", "one\n  two\n\n\n    three  \nfour\n"),
    ("find", "a,b,c.d a,b\nfoo(bar) [x] {y}\n  \n"),
    ("brackets", "if (a[0] == {b}) { c(d) }\n  (x\n  y)\n[z]\n"),
    ("tail", "short\nno newline at end"),
    ("quotes", "say \"a b\"  and 'c' `d` \"it's\"  \"open\n"),
    (
        "tags",
        "<a><b>x</b> <i/> <c d=\"1\">yy</c></a> <p></p>\n<x>\n  <y>z</y>\n</x>\n",
    ),
    ("tabs", "ab  \n\t\n  foo\n"),
    ("combining", "e\u{301}x y\nab e\u{301}\n"),
    (
        "unicode",
        "caf\u{e9} na\u{ef}ve \u{65e5}\u{672c}\u{8a9e} ok\n",
    ),
];

const TARGETS: &[&str] = &[
    "h", "l", "j", "k", "w", "b", "e", "W", "B", "E", "ge", "gE", "0", "^", "$", "_", "g_", "-",
    "+", "{", "}", "(", ")", "%", "[(", "[{", "])", "]}", "gg", "G", "gj", "gk", "fa", "Fa", "ta",
    "Ta", "2w", "2e", "2j", "2k", "3l", "2{", "2}", "iw", "aw", "iW", "aW", "ip", "ap", "i(", "a(",
    "i{", "a{", "i[", "a[", "i<lt>", "a<lt>", "i\"", "a\"", "i'", "a'", "i`", "it", "at", "2i(",
    "2a(", "2it", "2i\"", "vj", "vk", "vl", "vh", "vw", "ve", "vb", "Vw", "v$", "v0",
];

/// Whether a character is a combining mark: it shares its cell with the
/// base before it, and `l` steps over both.
fn combining(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

/// Display width of a character in the sweep's texts, tabs at `tabstop=4`.
fn width(c: char, column: usize) -> usize {
    match c {
        '\t' => 4 - column % 4,
        c if combining(c) => 0,
        c if c >= '\u{2e80}' => 2,
        _ => 1,
    }
}

/// `(line, display column of the cell, 1-based)` of every cursor cell of
/// `text`: `{column}|` puts both editors on it whatever `l` does over a
/// combining mark or a tab.
fn positions(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (line, content) in text.lines().enumerate() {
        let mut column = 0;
        let mut any = false;
        for c in content.chars() {
            let w = width(c, column);
            if w > 0 {
                out.push((line + 1, column + 1));
                any = true;
            }
            column += w;
        }
        if !any {
            out.push((line + 1, 1));
        }
    }
    out
}

pub fn cases() -> Vec<Run> {
    let full = std::env::var_os("DIFF_SWEEP_FULL").is_some();
    let mut runs = Vec::new();
    for (name, text) in TEXTS {
        for (index, (line, column)) in positions(text).into_iter().enumerate() {
            if !full && index % STRIDE != 0 && !always(name, line, column) {
                continue;
            }
            let place = format!("{line}G{column}|");
            for target in TARGETS {
                runs.push(Run {
                    name: format!(
                        "sweep/{name}@{line}:{column}/d{}",
                        target.replace("<lt>", "<")
                    ),
                    text: (*text).to_owned(),
                    keys: format!("{place}d{target}"),
                    vim: super::OPTIONS,
                });
            }
        }
    }
    // #683: `j` from a tab keeps the display column in Neovim.
    for (name, keys) in [("dvj", "1G02ldvj")] {
        runs.push(Run {
            name: format!("sweep/tab-column/{name}"),
            text: "ab\tz\n0123456789\nab\tz\n".to_owned(),
            keys: keys.to_owned(),
            vim: super::OPTIONS,
        });
    }
    runs
}

/// The positions a known divergence is about, in every run.
fn always(name: &str, line: usize, column: usize) -> bool {
    matches!(
        (name, line, column),
        ("quotes", 1, 9) | ("tabs", 2, 1) | ("combining", 1, 1) | ("tags", 3, 6)
    )
}
