//! What Neovim binds and strop does not (0095 §2.7). Two lists, both
//! printed by `strop compat` under the binding table:
//!
//! - `MISSING`: the key does nothing here. A test feeds every row and
//!   fails if one starts to work — it then belongs in the table.
//! - `REASSIGNED`: strop uses the key for something else.
//!
//! A Neovim user reads these to learn what their hands will miss; they
//! are the honest half of the compatibility page.

/// Where a missing key would be typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Where {
    Normal,
    Visual,
    Insert,
    /// The `:` line; the row's keys are command lines.
    Ex,
}

impl Where {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Where::Normal => "Normal",
            Where::Visual => "Visual",
            Where::Insert => "Insert",
            Where::Ex => "Ex",
        }
    }
}

/// One group of keys Neovim binds and strop does not.
pub(crate) struct Missing {
    pub place: Where,
    /// Space-separated key sequences in the binding table's notation
    /// (`ctrl-w x`), or `:command` lines for `Where::Ex`.
    pub keys: &'static [&'static str],
    pub what: &'static str,
}

const fn missing(place: Where, keys: &'static [&'static str], what: &'static str) -> Missing {
    Missing { place, keys, what }
}

pub(crate) const MISSING: &[Missing] = &[
    missing(
        Where::Normal,
        &["zfj", "zo", "zc", "za", "zR", "zM", "zj", "zk", "zd"],
        "folds",
    ),
    missing(Where::Normal, &["U"], "undo every change on the line"),
    missing(Where::Normal, &["==", "=j", "=ip"], "the reindent operator"),
    missing(
        Where::Normal,
        &["gqq", "gqip", "gwip"],
        "reflow text to the text width",
    ),
    missing(Where::Normal, &["dis", "das"], "the sentence text objects"),
    missing(
        Where::Normal,
        &["ga", "g8"],
        "show the character under the cursor as a code",
    ),
    missing(
        Where::Normal,
        &["gx", "gf", "gF"],
        "open the URL or file name under the cursor",
    ),
    missing(Where::Normal, &["gR"], "virtual replace mode"),
    missing(
        Where::Normal,
        &["K"],
        "look the word under the cursor up (hover is `space k`)",
    ),
    missing(
        Where::Normal,
        &["][", "[]", "]m", "[m"],
        "section-end and method motions",
    ),
    missing(Where::Normal, &["z=", "zg", "]s", "[s"], "spelling"),
    missing(
        Where::Normal,
        &["gM", "go"],
        "middle of the line, byte offset",
    ),
    missing(
        Where::Normal,
        &["zh", "zl", "zH", "zL", "ze", "zs"],
        "horizontal scrolling",
    ),
    missing(Where::Normal, &["do", "dp"], "diff mode"),
    missing(
        Where::Normal,
        &[
            "ctrl-w x", "ctrl-w r", "ctrl-w H", "ctrl-w J", "ctrl-w K", "ctrl-w L", "ctrl-w +",
            "ctrl-w -", "ctrl-w _", "ctrl-w |",
        ],
        "move, rotate and resize windows (panes are always equal)",
    ),
    missing(
        Where::Visual,
        &["=", "gq", "gw", "zf"],
        "reindent, reflow and fold the selection",
    ),
    missing(
        Where::Insert,
        &["ctrl-v", "ctrl-k", "ctrl-a"],
        "insert a literal key, a digraph, the last inserted text",
    ),
    missing(
        Where::Ex,
        &[":fold", ":mksession", ":digraphs"],
        "folds, session files, digraphs",
    ),
    missing(
        Where::Ex,
        &[":set wrap", ":set nowrap", ":set number", ":set tabstop=4"],
        "soft wrap and every `:set` option except `ro` and `mouse`; long lines scroll sideways",
    ),
    missing(
        Where::Ex,
        &[":map", ":nmap", ":noremap", ":nnoremap", ":unmap"],
        "key remapping; the keys are fixed",
    ),
    missing(
        Where::Ex,
        &[":tabs", ":tabdo", ":tabfind", ":tcd"],
        "list tab pages, run a command in each, find into one, a directory per tab page",
    ),
];

/// A key Neovim binds that means something else in strop.
pub(crate) struct Reassigned {
    pub place: Where,
    pub keys: &'static str,
    pub neovim: &'static str,
    pub strop: &'static str,
}

const fn reassigned(
    place: Where,
    keys: &'static str,
    neovim: &'static str,
    strop: &'static str,
) -> Reassigned {
    Reassigned {
        place,
        keys,
        neovim,
        strop,
    }
}

pub(crate) const REASSIGNED: &[Reassigned] = &[
    reassigned(Where::Normal, "space", "move right", "the leader"),
    reassigned(
        Where::Normal,
        "gd gD",
        "go to the local or global declaration by search",
        "language-server definition and declaration",
    ),
    reassigned(
        Where::Normal,
        "gI",
        "insert in column 1",
        "language-server implementation",
    ),
    reassigned(
        Where::Normal,
        "gr",
        "replace with a virtual character (`gr{char}`)",
        "only the prefix of the language-server keys `grr` `grn` `gra` `gri`",
    ),
    reassigned(
        Where::Normal,
        "gs",
        "sleep",
        "switch between source and header",
    ),
    reassigned(
        Where::Normal,
        "m",
        "set a mark",
        "the match prefix (`ms` `mr` `md` add, replace and delete a surrounding pair, the matching bracket is `%`, and objects are `vi` `va`); marks are set with `gm`",
    ),
    reassigned(
        Where::Normal,
        "gm",
        "go to the middle of the screen line",
        "set a mark (`gm{a-z}`); `'` and `` ` `` jump to it",
    ),
    reassigned(
        Where::Visual,
        "m",
        "set a mark",
        "the match prefix (`ms` wraps the selection); marks are set with `gm`",
    ),
    reassigned(
        Where::Visual,
        "ctrl-c",
        "leave Visual",
        "toggle comments on the selected lines (`Esc` leaves)",
    ),
    reassigned(
        Where::Insert,
        "ctrl-e ctrl-y",
        "insert the character below or above",
        "dismiss or accept the completion menu",
    ),
];

/// A key that keeps its Neovim meaning and does one more thing, or a
/// default that differs. Listed so "a difference is a bug" stays true.
pub(crate) struct Difference {
    pub keys: &'static str,
    pub neovim: &'static str,
    pub strop: &'static str,
}

pub(crate) const DIFFERENCES: &[Difference] = &[
    Difference {
        keys: ":e file",
        neovim: "with nohidden, refuses to abandon a modified buffer",
        strop: "keeps the modified buffer open, as Space f does; :e without a path still means reload",
    },
    Difference {
        keys: "y",
        neovim: "yanks into the unnamed register only",
        strop: "also copies to the system clipboard (not `d`, `c`, `x` or a named register; a yank over 1 MB stays in strop)",
    },
    Difference {
        keys: "gb gB",
        neovim: "unbound",
        strop: "select the next occurrence of the word or selection, or all of them",
    },
];

/// A search pattern Neovim reads one way and strop another. Search runs
/// on Rust's regex engine for speed (#320); this list is the whole of the
/// exception to fidelity (AGENTS.md doctrine 1), and the grammar crate's
/// corpus and differential pin each row.
pub(crate) struct PatternDivergence {
    /// What is typed, in pattern syntax.
    pub pattern: &'static str,
    pub neovim: &'static str,
    pub strop: &'static str,
}

const fn pattern(
    pattern: &'static str,
    neovim: &'static str,
    strop: &'static str,
) -> PatternDivergence {
    PatternDivergence {
        pattern,
        neovim,
        strop,
    }
}

pub(crate) const PATTERNS: &[PatternDivergence] = &[
    pattern(
        "\\1 … \\9",
        "matches the text the group matched (a back-reference)",
        "refused: back-references are not supported in search; `\\1` in a `:s` replacement still works",
    ),
    pattern(
        "a\\{-} x*\\|y \\(\\)\\|a",
        "keeps looking for a non-empty match at the same place",
        "the first choice wins, even when it matches nothing (`a\\{-}` on `aaa` matches empty)",
    ),
    pattern(
        "\\(\\|k\\)* \\(\\)*",
        "a pass of a repeat that matches nothing tries the next choice",
        "the repeat ends there and keeps its group (`\\(\\|k\\)*` stops before `k`)",
    ),
    pattern(
        "\\< \\> * #",
        "word characters come from 'iskeyword'",
        "Unicode word characters: letters, digits, marks and connector punctuation; `²` `½` `Ⅷ` are not word characters",
    ),
    pattern(
        "\\c, smart case",
        "folds each character to lower case",
        "Unicode simple case folding: `k` also matches the Kelvin sign `K`, `s` matches `ſ`, `σ` matches `ς`",
    ),
    pattern(
        "\\_$\\_s \\v$.",
        "a `$` with more pattern after it is not a line end before a carriage return that has no line feed after it",
        "it is a line end there too (a `$` that ends the pattern is exact)",
    ),
];
