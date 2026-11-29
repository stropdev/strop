//! Indentation defaults per language (indent detection RFC): what a file
//! of a language is indented with when its lines show nothing. Data beside
//! the registry, matched by filename first (a Makefile needs no grammar),
//! then by language. The values follow Helix's `languages.toml`, with Java
//! and C# at 4; Neovim's runtime makes the same kind of choice per filetype.

use crate::languages::{self, LanguageId};
use std::path::Path;

/// How a row's files indent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStyle {
    Spaces,
    Tabs,
}

/// A built-in indentation default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentDefault {
    /// Nothing built in: the configuration decides.
    Configured,
    /// The language's own convention. `width` is the indent width of a
    /// spaces row (a tabs row's width is the tab width, which a row never
    /// names); `consult_content` is false where the file's lines must not
    /// decide (a Makefile recipe needs a tab whatever the other lines do;
    /// a Markdown list continuation is as wide as its marker, which is
    /// not an indent unit).
    Row {
        style: RowStyle,
        width: Option<u32>,
        consult_content: bool,
    },
}

/// The row a file falls under, and the name `[language.<name>]` in
/// `config.toml` uses for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndentRow {
    pub name: &'static str,
    pub default: IndentDefault,
}

const MAKE_FILENAMES: [&str; 3] = ["Makefile", "makefile", "GNUmakefile"];

/// The row for a file at `path` (when it has one) of `language` (when it is
/// registered); `None` for a file nothing is known about.
pub fn indent_row(path: Option<&Path>, language: Option<LanguageId>) -> Option<IndentRow> {
    let make = path.is_some_and(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| MAKE_FILENAMES.contains(&name))
            || path.extension().is_some_and(|extension| extension == "mk")
    });
    if make {
        return Some(IndentRow {
            name: "make",
            default: IndentDefault::Row {
                style: RowStyle::Tabs,
                width: None,
                consult_content: false,
            },
        });
    }
    language.map(|language| IndentRow {
        name: languages::name(language),
        default: language_default(language),
    })
}

/// A registered language's default. The match is exhaustive, so a new
/// language cannot ship without the decision.
pub fn language_default(language: LanguageId) -> IndentDefault {
    use LanguageId as L;
    let spaces = |width| IndentDefault::Row {
        style: RowStyle::Spaces,
        width: Some(width),
        consult_content: true,
    };
    match language {
        L::Go => IndentDefault::Row {
            style: RowStyle::Tabs,
            width: None,
            consult_content: true,
        },
        L::Yaml
        | L::Json
        | L::Toml
        | L::Lua
        | L::Lean
        | L::JavaScript
        | L::TypeScript
        | L::Tsx
        | L::Html
        | L::Css
        | L::Ruby
        | L::Bash
        | L::CMake
        | L::C
        | L::Cpp => spaces(2),
        L::Markdown => IndentDefault::Row {
            style: RowStyle::Spaces,
            width: Some(2),
            consult_content: false,
        },
        L::Rust | L::Python | L::Java | L::CSharp | L::Php | L::Fish | L::Sql => spaces(4),
        // injection-only grammars and the presentation-only languages
        L::MarkdownInline | L::MarkdownRustdoc | L::Sovel | L::Weft | L::Splicery => {
            IndentDefault::Configured
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_language_has_a_row_or_is_configured() {
        for language in languages::all() {
            let row = indent_row(None, Some(language)).expect("a registered language has a row");
            assert_eq!(row.name, languages::name(language));
            if let IndentDefault::Row { width, style, .. } = row.default {
                match style {
                    RowStyle::Spaces => assert!(width.is_some(), "{language:?}"),
                    RowStyle::Tabs => assert_eq!(width, None, "{language:?}"),
                }
            }
        }
    }

    #[test]
    fn makefiles_are_tabs_by_filename_without_consulting_content() {
        for name in [
            "Makefile",
            "makefile",
            "GNUmakefile",
            "rules.mk",
            "sub/dir/Makefile",
        ] {
            let row = indent_row(Some(Path::new(name)), None).expect(name);
            assert_eq!(row.name, "make");
            assert_eq!(
                row.default,
                IndentDefault::Row {
                    style: RowStyle::Tabs,
                    width: None,
                    consult_content: false
                }
            );
        }
        assert_eq!(indent_row(Some(Path::new("notes.txt")), None), None);
    }

    #[test]
    fn markdown_is_two_without_consulting_content() {
        assert_eq!(
            language_default(LanguageId::Markdown),
            IndentDefault::Row {
                style: RowStyle::Spaces,
                width: Some(2),
                consult_content: false
            }
        );
    }
}
