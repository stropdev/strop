//! Two widths against Neovim (the indent detection RFC): a GNU-style file
//! indents by two spaces and stores eight columns as a tab. strop detects
//! that from the text (indent width 2, tab width 8); Neovim runs under
//! `shiftwidth=2 tabstop=8 expandtab`. Shifts measure existing whitespace
//! with the tab width and move by the indent width; columns, `|`, `$`,
//! `j`/`k` column keeping and Visual-block edges count a tab as eight.

use super::Run;

const OPTIONS: &str = "shiftwidth=2 tabstop=8 expandtab";

/// The cause table's GNU-style fixture.
const TEXT: &str = include_str!("../../../strop-engine/fixtures/indent/08-gnu-style.c");

#[rustfmt::skip]
const CASES: &[(&str, &str)] = &[
    (">> on an unindented line", ">>"),
    (">> on a tab line", "8G>>"),
    (">> on a tab and spaces line", "9G>>"),
    ("<< on a tab and spaces line", "9G<<"),
    ("<< on a tab line", "8G<<"),
    ("3>> across tab lines", "7G3>>"),
    ("2<< twice", "11G2<<."),
    ("> over a Visual line range", "6GVjjj>"),
    ("< with a count over a Visual line range", "9GVjj2<"),
    (":> on tab lines", ":8,12><cr>"),
    (":< twice on tab lines", ":8,12<lt><lt><cr>"),
    ("| inside a tab", "9G5|"),
    ("| after a tab", "9G12|"),
    ("$ on a tab line", "10G$"),
    ("j keeps the column into a tab line", "7G11|j"),
    ("j keeps the column across tab lines", "6G13|jjjj"),
    ("k keeps the column out of tab lines", "11G15|kkkk"),
    ("$ then j keeps the end", "6G$jjj"),
    ("Visual-block yank across a tab edge", "7G9|<c-v>jjly"),
    ("Visual-block delete inside the text", "9G11|<c-v>jlld"),
    ("Visual-block to the end over tab lines", "8G<c-v>jj$y"),
];

pub fn cases() -> Vec<Run> {
    CASES
        .iter()
        .map(|(name, keys)| Run {
            name: format!("widths/{name}"),
            text: TEXT.to_owned(),
            keys: (*keys).to_owned(),
            vim: OPTIONS,
        })
        .collect()
}
