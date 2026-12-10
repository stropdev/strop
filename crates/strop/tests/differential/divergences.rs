//! Where strop deliberately differs from Neovim. Each entry is one
//! reason and the cases it explains (a name, or a prefix ending in `*`).
//! The list is capped: a new reason means retiring one first.

/// The corpus may never shrink below this (0095 §4). It is the corpus's real size:
/// raising it with a new case is expected, and lowering it needs a reason
/// stated in the diff (a deleted family, a merged duplicate), never a
/// failing run. The comparison prints the count it ran.
pub const MINIMUM_CASES: usize = 9169;

pub const MAXIMUM_KNOWN: usize = 10;

/// (cases, reason)
pub const KNOWN: &[(&[&str], &str)] = &[
    (
        &[
            "critique/zf",
            "critique/U",
            "critique/=ip",
            "critique/vis =",
            "critique/gqq",
            "critique/gwip",
            "critique/searchoffset",
        ],
        "On the Missing list (`strop compat`, keymap/missing.rs): folds, `U`, the `=` \
         and `gq`/`gw` operators, and search offsets (`/pat/e`). The key does \
         nothing in strop; it is listed, not silently absent.",
    ),
    (
        &["critique/gd-local", "critique/gI"],
        "On the Reassigned list: `gd` and `gI` are the language server's definition \
         and implementation. Without a server they do nothing where Neovim searches \
         the buffer or inserts in column 1.",
    ),
    (
        &[
            "critique/gn",
            "critique/&",
            "critique/g&",
            "critique/:s&",
            "gen/code@2:5/dot/gU/in⏎",
            "gen/code@2:5/dot/gU?in⏎",
            "gen/code@4:14/dot/g~/in⏎",
            "gen/code@4:14/dot/g~?in⏎",
        ],
        "Search is smart case (plan 0093 §3.7), in `/`, `?` and `:s` alike: an \
         all-lowercase pattern matches either case, so `/edge` also finds `Edge` and \
         `/in` still finds the `IN` an operator has just upper-cased. `nvim -u NONE` \
         is case-sensitive. These cases search lower-case for text that also occurs \
         in another case; a pattern that spells a capital agrees with Neovim.",
    ),
    (
        &["keys/a mark inside the first word survives deleting the word"],
        "A mark inside text that a charwise delete removes goes to the start of the \
         deleted range (positions.md POS-5: a `Mark` follows its byte and collapses \
         to the start of a replaced range). Neovim leaves the mark's column alone, so \
         `0dw` with the mark in the first word jumps to the same column of what is \
         left. The mark is not removed in either; only a wholly deleted line removes it.",
    ),
    (
        &[
            "sweep/quotes@1:18/da'",
            "sweep/quotes@1:18/di'",
            "sweep/quotes@1:22/di`",
            "sweep/quotes@1:29/d2i\"",
            "sweep/quotes@1:29/da\"",
            "sweep/quotes@1:29/di\"",
            "sweep/quotes@1:9/d2i\"",
            "sweep/quotes@1:9/da\"",
            "sweep/quotes@1:9/di\"",
            "sweep/tags@1:25/d2i\"",
            "sweep/tags@1:25/da\"",
            "sweep/tags@1:25/di\"",
        ],
        "Quote objects on a closing quote (stropdev/strop#676): Vim pairs the quotes from the line start, so a closing quote closes its own pair; strop treats it as an opener when another quote follows.",
    ),
    (
        &[
            "sweep/combining@1:1/d3l",
            "sweep/combining@1:1/dl",
            "sweep/combining@1:1/dvl",
            "sweep/combining@1:2/d$",
            "sweep/combining@1:2/d)",
            "sweep/combining@1:2/d2w",
            "sweep/combining@1:2/d3l",
            "sweep/combining@1:2/dE",
            "sweep/combining@1:2/de",
            "sweep/combining@1:2/dg_",
            "sweep/combining@1:2/dvj",
            "sweep/combining@1:2/dvw",
            "sweep/combining@1:2/d}",
            "sweep/combining@1:3/dvj",
            "sweep/combining@1:4/dgE",
            "sweep/combining@1:4/dge",
            "sweep/combining@1:4/dvj",
            "sweep/combining@2:1/dv$",
            "sweep/combining@2:2/d3l",
            "sweep/combining@2:2/dv$",
            "sweep/combining@2:2/dvk",
            "sweep/combining@2:3/dv$",
            "sweep/combining@2:3/dvk",
            "sweep/combining@2:4/dl",
            "sweep/combining@2:4/dv$",
            "sweep/combining@2:4/dvk",
            "sweep/combining@2:4/dvl",
        ],
        "A base character with a combining mark is one cell in Neovim and two in strop (stropdev/strop#684): `l`, counts of `l`, and `$`-ended ranges split the cluster, and `l` from the base stops on the mark.",
    ),
    (
        &[
            "sweep/tags@2:1/dit",
            "sweep/tags@2:2/dit",
            "sweep/tags@2:3/dit",
            "sweep/tags@3:1/d2it",
            "sweep/tags@3:1/dat",
            "sweep/tags@3:1/dit",
            "sweep/tags@3:10/d2it",
            "sweep/tags@3:2/d2it",
            "sweep/tags@3:2/dat",
            "sweep/tags@3:2/dit",
            "sweep/tags@3:3/d2it",
            "sweep/tags@3:4/d2it",
            "sweep/tags@3:5/d2it",
            "sweep/tags@3:6/d2it",
            "sweep/tags@3:7/d2it",
            "sweep/tags@3:8/d2it",
            "sweep/tags@3:9/d2it",
            "sweep/tags@4:1/dit",
            "sweep/tags@4:2/dit",
            "sweep/tags@4:3/dit",
            "sweep/tags@4:4/dit",
        ],
        "Tag objects (stropdev/strop#701): `d2it` leaves a line break Vim takes, and `it`/`at` from the indent before a tag select the enclosing element where Vim skips the indent and selects the tag.",
    ),
    (
        &[
            "sweep/tail@2:1/d$",
            "sweep/tail@2:1/d)",
            "sweep/tail@2:1/dg_",
            "sweep/tail@2:1/d}",
            "sweep/tail@2:17/dv0",
        ],
        "An emptied unterminated last line (stropdev/strop#706): Neovim keeps it as an empty line, strop's text has no final break to hold one.",
    ),
    (
        &["sweep/tab-column/dvj"],
        "`j` and `k` keep the byte column over a tab (stropdev/strop#683); Neovim keeps the display column.",
    ),
];

/// The index of the entry that explains this case, if one does.
pub fn reason(name: &str) -> Option<usize> {
    KNOWN.iter().position(|(cases, _)| {
        cases.iter().any(|case| match case.strip_suffix('*') {
            Some(prefix) => name.starts_with(prefix),
            None => name == *case,
        })
    })
}
