//! Where strop deliberately differs from Neovim. Each entry is one
//! reason and the cases it explains (a name, or a prefix ending in `*`).
//! The list is capped: a new reason means retiring one first.

/// The corpus may never shrink below this (0095 §4). It is the corpus's real size:
/// raising it with a new case is expected, and lowering it needs a reason
/// stated in the diff (a deleted family, a merged duplicate), never a
/// failing run. The comparison prints the count it ran.
pub const MINIMUM_CASES: usize = 9326;

/// Exactly the length of [`KNOWN`]: retiring an entry lowers it in the same change,
/// so the cap never leaves room for a new divergence (#988).
pub const MAXIMUM_KNOWN: usize = 4;

// Checked at compile time, so every lane enforces it, not only the unsampled nightly run.
const _: () = assert!(
    KNOWN.len() == MAXIMUM_KNOWN,
    "MAXIMUM_KNOWN must equal KNOWN.len(): lower it when retiring a divergence"
);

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
