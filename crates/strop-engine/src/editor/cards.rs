//! The card for a pending key (pending-key cards RFC §2): when the walker
//! waits and the next key is one of a known set, the card lists the set.
//! Rows come from the tables that dispatch: the binding trie for a prefix,
//! the grammar's object and pair tables, the register and mark stores.
//! The renderer only lays the rows out.

use strop_grammar::Op;

use crate::keymap;

use super::Editor;

/// One card: a title and its rows, in the order they read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    pub rows: Vec<CardRow>,
}

/// One row: the key (or keys) and what it does. `live: false` is a
/// planned binding, shown muted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardRow {
    pub key: String,
    pub label: String,
    pub live: bool,
}

impl CardRow {
    fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            live: true,
        }
    }
}

/// The text a register or mark row shows: its first line, trimmed.
fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(48)
        .collect()
}

/// The registers a card lists, in `:reg`'s order: the ones a yank or a
/// macro writes (the read-only `.` `:` `%` `/` are `:reg`'s to show).
const REGISTERS: &str = "\"0123456789abcdefghijklmnopqrstuvwxyz-*+";

impl Editor {
    /// The card for what the walker waits on, if a known set follows.
    pub fn pending_card(&self) -> Option<Card> {
        let walker = self.walker();
        if walker.register_pending() {
            return Some(self.register_card());
        }
        if let Some(op) = walker.state.op {
            return operator_card(op, walker.motion_text());
        }
        let prefix = walker.prefix_display();
        // Visual's `i` / `a` are Vim's object prefixes
        let visual = matches!(
            self.mode(),
            super::Mode::Visual | super::Mode::VisualLine | super::Mode::VisualBlock
        );
        if visual && matches!(prefix.as_str(), "i" | "a") {
            return Some(object_card(prefix == "i"));
        }
        if prefix.is_empty() {
            return None;
        }
        self.trie_card(&prefix, walker.prefix_title())
    }

    /// The children of a trie prefix, with the live rows the prefix reads
    /// (marks after a mark key, macro registers after `q` and `@`).
    fn trie_card(&self, prefix: &str, title: String) -> Option<Card> {
        // a surface's own keys (help's `]]`) are its business, not the card's
        let hints: Vec<_> = keymap::children_of(prefix, self.mode())
            .into_iter()
            .filter(|hint| !hint.contextual)
            .collect();
        // `f` `t` `r` take any character: nothing to list
        if hints.is_empty() || hints.iter().all(|hint| hint.key == "<c>") {
            return None;
        }
        let mut rows = Vec::with_capacity(hints.len());
        for section in keymap::SECTIONS {
            for hint in hints.iter().filter(|hint| hint.section == section.id) {
                rows.push(CardRow {
                    key: if hint.key == "<a>" {
                        "a-z".into()
                    } else {
                        hint.key.clone()
                    },
                    label: hint.label.to_owned(),
                    live: hint.live,
                });
            }
        }
        match self.prefix_reads(prefix) {
            Reads::Marks => {
                for (name, line, text) in self.mark_rows() {
                    rows.push(CardRow::new(name.to_string(), format!(":{line}  {text}")));
                }
            }
            Reads::Macros => rows.extend(self.register_rows(true)),
            Reads::Nothing => {}
        }
        Some(Card { title, rows })
    }

    /// What live rows a prefix lists below its static ones.
    fn prefix_reads(&self, prefix: &str) -> Reads {
        match prefix {
            "m" | "'" | "`" => Reads::Marks,
            "q" | "@" => Reads::Macros,
            _ => Reads::Nothing,
        }
    }

    /// `"`: the registers that hold something, with their first line, and
    /// the names that always take a register.
    fn register_card(&self) -> Card {
        let mut rows = vec![
            CardRow::new("a-z", "a named register (A-Z appends)"),
            CardRow::new("+ *", "the clipboard"),
            CardRow::new("_", "the black hole"),
        ];
        rows.extend(self.register_rows(false));
        Card {
            title: "registers".into(),
            rows,
        }
    }

    /// One row per register that holds something; `macros` keeps the
    /// registers a macro can live in (letters and digits).
    fn register_rows(&self, macros: bool) -> Vec<CardRow> {
        let mut rows = Vec::new();
        for name in REGISTERS.chars() {
            if macros && !name.is_ascii_alphanumeric() {
                continue;
            }
            let register = self.register(Some(name));
            if register.is_empty() {
                continue;
            }
            rows.push(CardRow::new(name.to_string(), first_line(&register.text)));
        }
        rows
    }
}

enum Reads {
    Marks,
    Macros,
    Nothing,
}

/// An operator pends: the doubled key, the object prefixes and the
/// motions; after `i` / `a`, the objects.
fn operator_card(op: Op, motion: &str) -> Option<Card> {
    match motion {
        "" => {
            let doubled = op.key().chars().last().unwrap_or(' ').to_string();
            Some(Card {
                title: op.name().into(),
                rows: vec![
                    CardRow::new(doubled, "whole line"),
                    CardRow::new("i", "inside…"),
                    CardRow::new("a", "around…"),
                    CardRow::new("w b e $", "a motion: w b e $ G f t / …"),
                ],
            })
        }
        "i" | "a" => Some(object_card(motion == "i")),
        _ => None,
    }
}

/// The text objects, from the grammar's table.
fn object_card(inner: bool) -> Card {
    Card {
        title: if inner { "inside" } else { "around" }.into(),
        rows: strop_grammar::OBJECTS
            .iter()
            .map(|row| CardRow::new(spaced(row.keys), row.label))
            .collect(),
    }
}

/// A row's keys, one per word: `( ) b`.
fn spaced(keys: &str) -> String {
    let mut out = String::with_capacity(keys.len() * 2);
    for key in keys.chars() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push(key);
    }
    out
}

#[cfg(test)]
mod tests;
