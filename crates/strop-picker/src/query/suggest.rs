//! Lightweight query suggestions (0051 §4): Ctrl-Space in a query
//! field offers the keys its surface declares (0109), language names
//! and aliases, kind values and enumerated options from static metadata
//! and the current parse position — never an LSP or a filesystem scan.

use strop_core::{languages, symbol_kind};

use super::lexer::{self, TokenKind};
use super::schema::{Field, Schema};
use std::ops::Range;

/// One offered completion: the replacement text and the byte range it
/// replaces. Suggestions replace the exact token/value span — never
/// text after the caret or the rest of the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub insert: String,
    pub range: Range<usize>,
    pub detail: String,
}

/// Suggest completions for the raw query at `caret` (byte offset), from
/// what `schema` declares.
pub fn suggest(query: &super::SearchQuery, caret: usize, schema: &Schema) -> Vec<Suggestion> {
    let mut results = Vec::new();
    visit(query, caret, schema, |candidate, range| {
        let (insert, detail) = match candidate {
            Candidate::Field(field) => (format!("{}:", field.key()), field.help().into()),
            Candidate::Kind(spec) => (spec.value.into(), format!("symbol kind · {}", spec.chip)),
            Candidate::Value(value, detail) => (value.into(), detail.into()),
        };
        results.push(Suggestion {
            insert,
            range,
            detail,
        });
        false
    });
    results
}

/// Whether Ctrl-Space would open the suggestion list at this caret. The
/// bottom row needs only the first match, not the formatted suggestions.
pub fn has_suggestions(query: &super::SearchQuery, caret: usize, schema: &Schema) -> bool {
    visit(query, caret, schema, |_, _| true)
}

enum Candidate {
    Field(Field),
    Kind(&'static symbol_kind::KindSpec),
    Value(&'static str, &'static str),
}

/// Walk in menu order until the visitor returns true.
fn visit(
    query: &super::SearchQuery,
    caret: usize,
    schema: &Schema,
    mut offer: impl FnMut(Candidate, Range<usize>) -> bool,
) -> bool {
    let input = &query.source;
    let mut caret = caret.min(input.len());
    while !input.is_char_boundary(caret) {
        caret -= 1;
    }
    let tokens = &query.tokens;
    // find the token containing the caret (or the one starting at it)
    let mut at_token: Option<&lexer::Token> = None;
    for token in tokens {
        if token.range.start <= caret && caret <= token.range.end {
            at_token = Some(token);
            break;
        }
        if token.range.start > caret {
            break;
        }
    }
    let mut qualifiers = |prefix: &str, range: Range<usize>| {
        schema.fields.iter().any(|&field| {
            field.key().starts_with(prefix) && offer(Candidate::Field(field), range.clone())
        })
    };
    let Some(token) = at_token else {
        return qualifiers("", caret..caret);
    };
    match &token.kind {
        TokenKind::UnclosedQuote | TokenKind::Operator(_) | TokenKind::Paren { .. } => false,
        TokenKind::Word { text, quoted } => {
            !quoted
                && !text.contains(':')
                && qualifiers(&input[token.range.start..caret], token.range.clone())
        }
        TokenKind::Qualifier { key, key_range, .. } => {
            // A negated qualifier starts one byte before its key. There is
            // no key prefix yet at the caret before the minus sign.
            if caret < key_range.start {
                return false;
            }
            let value_start = key_range.end.saturating_add(1);
            if caret <= key_range.end {
                return qualifiers(&input[key_range.start..caret], key_range.start..value_start);
            }
            let prefix = input[value_start..caret].trim_start_matches(['"', char::from(39)]);
            let range = value_start..token.range.end;
            if key == "kind" {
                return symbol_kind::KINDS.iter().any(|spec| {
                    // The lookup folds the typed prefix only, never the table.
                    spec.words().any(|word| {
                        word.bytes()
                            .take(prefix.len())
                            .eq(prefix.bytes().map(|b| b.to_ascii_lowercase()))
                    }) && offer(Candidate::Kind(spec), range.clone())
                });
            }
            let mut value = |insert: &'static str, detail| {
                insert.starts_with(prefix) && offer(Candidate::Value(insert, detail), range.clone())
            };
            match key.as_str() {
                "language" => languages::LANGUAGES.iter().any(|language| {
                    value(language.name, "language")
                        || language.aliases.iter().any(|alias| value(alias, "alias"))
                }),
                "hidden" | "ignored" => value("include", "value") || value("exclude", "value"),
                "case" => ["smart", "sensitive", "ignore", "insensitive"]
                    .into_iter()
                    .any(|v| value(v, "value")),
                _ => false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::schema;
    use super::*;

    fn at(input: &str, caret: usize) -> Vec<Suggestion> {
        suggest(&crate::query::parse_search(input), caret, &schema::SEARCH)
    }

    #[test]
    fn availability_matches_the_list_at_every_caret() {
        for schema in [&schema::SEARCH, &schema::FILES, &schema::SYMBOLS] {
            for text in [
                "",
                "lang",
                "unknown",
                "\"lang\"",
                "\"lang",
                "language:rs",
                "case:ins",
                "kind:FuN",
                "ignored:exc",
                "-path:src",
                "界 path:src ",
            ] {
                let query = crate::query::SearchQuery::parse(text, schema, Default::default());
                for caret in 0..=text.len() {
                    assert_eq!(
                        has_suggestions(&query, caret, schema),
                        !suggest(&query, caret, schema).is_empty(),
                        "{text:?} at byte {caret}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_caret_before_a_negated_key_has_no_suggestions() {
        assert!(at("-path:src", 0).is_empty());
        assert!(!at("-path:src", 1).is_empty());
    }

    #[test]
    fn empty_field_offers_every_declared_key() {
        let suggestions = at("", 0);
        assert_eq!(suggestions.len(), Field::ALL.len());
        assert!(suggestions.iter().any(|s| s.insert == "language:"));
        let files = suggest(&crate::query::parse_search(""), 0, &schema::FILES);
        assert!(!files.iter().any(|s| s.insert == "kind:"));
    }

    #[test]
    fn partial_key_filters() {
        let suggestions = at("lang", 4);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].insert, "language:");
    }

    #[test]
    fn language_values_and_aliases() {
        let suggestions = at("language:", 9);
        assert!(suggestions.iter().any(|s| s.insert == "rust"));
        assert!(suggestions.iter().any(|s| s.insert == "rs"));
        assert!(suggestions.iter().any(|s| s.detail == "alias"));
    }

    #[test]
    fn case_values() {
        let suggestions = at("case:sm", 7);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].insert, "smart");
        assert_eq!(suggestions[0].range, 5..7);
        let suggestions = at("case:ins", 8);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].insert, "insensitive");
        let all = at("case:", 5);
        assert!(all.iter().any(|s| s.insert == "ignore"));
        assert!(all.iter().any(|s| s.insert == "insensitive"));
        assert!(all.iter().any(|s| s.insert == "sensitive"));
    }

    #[test]
    fn quoted_spans_offer_nothing() {
        assert!(at("\"lang", 3).is_empty());
    }

    #[test]
    fn kind_values_come_from_the_kind_table() {
        let suggestions = at("kind:fun", 8);
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].insert, "function");
        assert_eq!(suggestions[0].detail, "symbol kind · fn");
        // any word naming a kind offers its value: a chip, a habit
        let traits = at("kind:tra", 8);
        assert_eq!(traits.len(), 1);
        assert_eq!(traits[0].insert, "interface");
        let all = at("kind:", 5);
        assert!(all
            .iter()
            .map(|s| s.insert.as_str())
            .eq(strop_core::symbol_kind::KINDS.iter().map(|spec| spec.value)));
    }
}
