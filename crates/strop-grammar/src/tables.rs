//! The keys the grammar reads after a prefix, as data (pending-key cards
//! RFC §2): the text objects after `i` / `a`, and the pairs surround
//! takes. The parser, the resolver, the engine and the which-key cards
//! all read these two tables; there is no other copy.

use crate::types::Object;

/// One surround pair: every key that names it, its delimiters and the
/// short label its card row shows.
#[derive(Debug, Clone, Copy)]
pub struct PairRow {
    pub keys: &'static str,
    pub open: char,
    pub close: char,
    pub label: &'static str,
}

/// The pairs, in card order. A bracket answers to both delimiters and to
/// its sandwich alias (`b` `r` `B` `a`); a quote answers to itself.
pub const PAIRS: &[PairRow] = &[
    PairRow {
        keys: "()b",
        open: '(',
        close: ')',
        label: "parentheses",
    },
    PairRow {
        keys: "[]r",
        open: '[',
        close: ']',
        label: "brackets",
    },
    PairRow {
        keys: "{}B",
        open: '{',
        close: '}',
        label: "braces",
    },
    PairRow {
        keys: "<>a",
        open: '<',
        close: '>',
        label: "angle brackets",
    },
    PairRow {
        keys: "\"",
        open: '"',
        close: '"',
        label: "double quotes",
    },
    PairRow {
        keys: "'",
        open: '\'',
        close: '\'',
        label: "single quotes",
    },
    PairRow {
        keys: "`",
        open: '`',
        close: '`',
        label: "backticks",
    },
];

/// The pair a key names, if the table has it.
pub fn pair(key: char) -> Option<(char, char)> {
    PAIRS
        .iter()
        .find(|row| row.keys.contains(key))
        .map(|row| (row.open, row.close))
}

/// One text object: every key that names it after `i` / `a`, the object
/// and the short label its card row shows.
#[derive(Debug, Clone, Copy)]
pub struct ObjectRow {
    pub keys: &'static str,
    pub object: Object,
    pub label: &'static str,
}

/// The text objects, in card order (Vim's keys: `ib` `iB` alias the
/// parentheses and braces; `[` `<` answer to both delimiters; `m` is
/// strop's, the nearest pair of any kind).
pub const OBJECTS: &[ObjectRow] = &[
    ObjectRow {
        keys: "w",
        object: Object::Word,
        label: "word",
    },
    ObjectRow {
        keys: "W",
        object: Object::BigWord,
        label: "WORD",
    },
    ObjectRow {
        keys: "p",
        object: Object::Paragraph,
        label: "paragraph",
    },
    ObjectRow {
        keys: "t",
        object: Object::Tag,
        label: "tag",
    },
    ObjectRow {
        keys: "\"",
        object: Object::Quote('"'),
        label: "double quotes",
    },
    ObjectRow {
        keys: "'",
        object: Object::Quote('\''),
        label: "single quotes",
    },
    ObjectRow {
        keys: "`",
        object: Object::Quote('`'),
        label: "backticks",
    },
    ObjectRow {
        keys: "()b",
        object: Object::Bracket {
            open: '(',
            close: ')',
        },
        label: "parentheses",
    },
    ObjectRow {
        keys: "[]",
        object: Object::Bracket {
            open: '[',
            close: ']',
        },
        label: "brackets",
    },
    ObjectRow {
        keys: "{}B",
        object: Object::Bracket {
            open: '{',
            close: '}',
        },
        label: "braces",
    },
    ObjectRow {
        keys: "<>",
        object: Object::Bracket {
            open: '<',
            close: '>',
        },
        label: "angle brackets",
    },
    ObjectRow {
        keys: "m",
        object: Object::Nearest,
        label: "the nearest pair",
    },
    ObjectRow {
        keys: "f",
        object: Object::Function,
        label: "function",
    },
    ObjectRow {
        keys: "c",
        object: Object::Class,
        label: "class",
    },
    ObjectRow {
        keys: "a",
        object: Object::Argument,
        label: "argument",
    },
    ObjectRow {
        keys: "/",
        object: Object::Comment,
        label: "comment",
    },
];

/// The object a key names after `i` / `a`, if the table has it.
pub fn object(key: char) -> Option<Object> {
    OBJECTS
        .iter()
        .find(|row| row.keys.contains(key))
        .map(|row| row.object)
}
