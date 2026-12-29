//! One statically linked registry for native filenames, shebangs and injections.
//! Queries are vendored from Helix under MPL-2.0; no runtime grammar downloads.
use std::path::Path;
use tree_sitter::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LanguageId {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Tsx,
    Go,
    C,
    Cpp,
    Json,
    Bash,
    Fish,
    Lua,
    CMake,
    Markdown,
    MarkdownInline,
    MarkdownRustdoc,
    Java,
    Toml,
    Yaml,
    Html,
    Css,
    Lean,
}

/// How a trailing `:` on a code line opens the next line's indent
/// (0072): one punctuation rule, decided by registry data — never
/// per-language code in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ColonPolicy {
    /// A trailing `:` never deepens: Rust, JSON, CSS and prose.
    #[default]
    None,
    /// A trailing `:` deepens only at bracket depth zero — Python's
    /// block colon (`if ready:`), where a colon inside brackets is a
    /// slice or annotation, not a block.
    Statement,
    /// A trailing `:` deepens anywhere in code — the C-family/Go
    /// label colon: access specifiers (`private:`), `case`/`default:`
    /// arms and named labels all open a one-unit deeper body.
    Label,
}

impl LanguageId {
    /// The registry entry this identity names.
    /// `None` only for an identity the registry does not list, which the
    /// registry test rules out.
    pub(crate) fn spec(self) -> Option<LanguageSpec> {
        entry(self).map(Entry::spec)
    }

    pub fn colon_policy(self) -> ColonPolicy {
        match self {
            LanguageId::Python => ColonPolicy::Statement,
            LanguageId::C
            | LanguageId::Cpp
            | LanguageId::Java
            | LanguageId::Go
            | LanguageId::JavaScript
            | LanguageId::TypeScript
            | LanguageId::Tsx => ColonPolicy::Label,
            LanguageId::Rust
            | LanguageId::Json
            | LanguageId::Bash
            | LanguageId::Fish
            | LanguageId::Lua
            | LanguageId::CMake
            | LanguageId::Markdown
            | LanguageId::MarkdownInline
            | LanguageId::MarkdownRustdoc
            | LanguageId::Toml
            | LanguageId::Yaml
            | LanguageId::Html
            | LanguageId::Css
            | LanguageId::Lean => ColonPolicy::None,
        }
    }

    /// Human-readable language label for headers and previews (`Rust`, `TOML`, …).
    pub fn display_name(self) -> &'static str {
        match self {
            LanguageId::Rust => "Rust",
            LanguageId::Python => "Python",
            LanguageId::JavaScript => "JavaScript",
            LanguageId::TypeScript => "TypeScript",
            LanguageId::Tsx => "TSX",
            LanguageId::Go => "Go",
            LanguageId::C => "C",
            LanguageId::Cpp => "C++",
            LanguageId::Json => "JSON",
            LanguageId::Bash => "Shell",
            LanguageId::Fish => "Fish",
            LanguageId::Lua => "Lua",
            LanguageId::CMake => "CMake",
            LanguageId::Markdown | LanguageId::MarkdownInline | LanguageId::MarkdownRustdoc => {
                "Markdown"
            }
            LanguageId::Java => "Java",
            LanguageId::Toml => "TOML",
            LanguageId::Yaml => "YAML",
            LanguageId::Html => "HTML",
            LanguageId::Css => "CSS",
            LanguageId::Lean => "Lean",
        }
    }
}

pub struct LanguageSpec {
    pub id: LanguageId,
    pub name: &'static str,
    pub language: Language,
    pub highlights: &'static str,
    pub injections: &'static str,
    pub textobjects: &'static str,
}
struct Entry {
    id: LanguageId,
    name: &'static str,
    grammar: fn() -> Language,
    extensions: &'static [&'static str],
    filenames: &'static [&'static str],
    interpreters: &'static [&'static str],
    aliases: &'static [&'static str],
    highlights: &'static str,
    injections: &'static str,
    textobjects: &'static str,
}
impl Entry {
    fn spec(&self) -> LanguageSpec {
        LanguageSpec {
            id: self.id,
            name: self.name,
            language: (self.grammar)(),
            highlights: self.highlights,
            injections: self.injections,
            textobjects: self.textobjects,
        }
    }
}

static LANGUAGES: &[Entry] = &[
    Entry {
        id: LanguageId::Rust,
        name: "rust",
        grammar: || tree_sitter_rust::LANGUAGE.into(),
        extensions: &["rs"],
        filenames: &[],
        interpreters: &[],
        aliases: &["rust", "rs"],
        highlights: concat!(
            include_str!("../queries/rust/highlights.scm"),
            "\n",
            include_str!("../queries/rust/definitions.scm"),
        ),
        injections: include_str!("../queries/rust/injections.scm"),
        textobjects: include_str!("../queries/rust/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Python,
        name: "python",
        grammar: || tree_sitter_python::LANGUAGE.into(),
        extensions: &["py", "pyi", "pyw"],
        filenames: &[],
        interpreters: &["python", "python3"],
        aliases: &["python", "py", "python3"],
        highlights: concat!(
            include_str!("../queries/python/highlights.scm"),
            "\n",
            include_str!("../queries/python/definitions.scm"),
        ),
        injections: include_str!("../queries/python/injections.scm"),
        textobjects: include_str!("../queries/python/textobjects.scm"),
    },
    Entry {
        id: LanguageId::JavaScript,
        name: "javascript",
        grammar: || tree_sitter_javascript::LANGUAGE.into(),
        extensions: &["js", "jsx", "mjs", "cjs"],
        filenames: &[],
        interpreters: &["node", "nodejs"],
        aliases: &["javascript", "js", "node"],
        highlights: concat!(
            include_str!("../queries/javascript/highlights.scm"),
            "\n",
            include_str!("../queries/javascript/definitions.scm"),
            include_str!("../queries/javascript/types.scm"),
        ),
        injections: include_str!("../queries/javascript/injections.scm"),
        textobjects: include_str!("../queries/javascript/textobjects.scm"),
    },
    Entry {
        id: LanguageId::TypeScript,
        name: "typescript",
        grammar: || tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        extensions: &["ts", "mts", "cts"],
        filenames: &[],
        interpreters: &[],
        aliases: &["typescript", "ts"],
        highlights: concat!(
            include_str!("../queries/typescript/highlights.scm"),
            "\n",
            include_str!("../queries/javascript/definitions.scm"),
            include_str!("../queries/typescript/definitions.scm"),
        ),
        injections: include_str!("../queries/javascript/injections.scm"),
        textobjects: include_str!("../queries/typescript/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Tsx,
        name: "tsx",
        grammar: || tree_sitter_typescript::LANGUAGE_TSX.into(),
        extensions: &["tsx"],
        filenames: &[],
        interpreters: &[],
        aliases: &["tsx"],
        highlights: concat!(
            include_str!("../queries/tsx/highlights.scm"),
            "\n",
            include_str!("../queries/javascript/definitions.scm"),
            include_str!("../queries/typescript/definitions.scm"),
        ),
        injections: include_str!("../queries/javascript/injections.scm"),
        textobjects: include_str!("../queries/typescript/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Go,
        name: "go",
        grammar: || tree_sitter_go::LANGUAGE.into(),
        extensions: &["go"],
        filenames: &[],
        interpreters: &[],
        aliases: &["go", "golang"],
        highlights: concat!(
            include_str!("../queries/go/highlights.scm"),
            "\n",
            include_str!("../queries/go/definitions.scm"),
        ),
        injections: include_str!("../queries/go/injections.scm"),
        textobjects: include_str!("../queries/go/textobjects.scm"),
    },
    Entry {
        id: LanguageId::C,
        name: "c",
        grammar: || tree_sitter_c::LANGUAGE.into(),
        extensions: &["c", "h"],
        filenames: &[],
        interpreters: &[],
        aliases: &["c"],
        highlights: concat!(
            include_str!("../queries/c/highlights.scm"),
            "\n",
            include_str!("../queries/c/definitions.scm"),
        ),
        injections: include_str!("../queries/javascript/injections.scm"),
        textobjects: include_str!("../queries/c/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Cpp,
        name: "cpp",
        grammar: || tree_sitter_cpp::LANGUAGE.into(),
        extensions: &["cpp", "cc", "cp", "cxx", "hpp", "hh", "hxx", "ino", "tpp"],
        filenames: &[],
        interpreters: &[],
        aliases: &["cpp", "c++", "cxx"],
        highlights: concat!(
            include_str!("../queries/cpp/highlights.scm"),
            "\n",
            include_str!("../queries/c/definitions.scm"),
            include_str!("../queries/cpp/definitions.scm"),
        ),
        injections: include_str!("../queries/javascript/injections.scm"),
        textobjects: include_str!("../queries/cpp/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Json,
        name: "json",
        grammar: || tree_sitter_json::LANGUAGE.into(),
        extensions: &["json", "jsonc"],
        filenames: &[],
        interpreters: &[],
        aliases: &["json", "jsonc"],
        highlights: include_str!("../queries/json/highlights.scm"),
        injections: "",
        textobjects: "",
    },
    Entry {
        id: LanguageId::Bash,
        name: "bash",
        grammar: || tree_sitter_bash::LANGUAGE.into(),
        extensions: &["sh", "bash", "zsh", "ksh"],
        filenames: &[
            ".bashrc",
            ".bash_profile",
            ".bash_aliases",
            ".bash_logout",
            ".zshrc",
            ".zshenv",
            ".zprofile",
            ".profile",
            "PKGBUILD",
            "APKBUILD",
        ],
        interpreters: &["bash", "sh", "dash", "zsh", "ksh"],
        aliases: &["bash", "sh", "shell", "zsh", "shell-script"],
        highlights: concat!(
            include_str!("../queries/bash/highlights.scm"),
            "\n",
            include_str!("../queries/bash/definitions.scm"),
        ),
        injections: "",
        textobjects: include_str!("../queries/bash/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Fish,
        name: "fish",
        grammar: tree_sitter_fish::language,
        extensions: &["fish"],
        filenames: &[],
        interpreters: &["fish"],
        aliases: &["fish"],
        highlights: concat!(
            include_str!("../queries/fish/highlights.scm"),
            "\n",
            include_str!("../queries/fish/definitions.scm"),
        ),
        injections: "",
        textobjects: include_str!("../queries/fish/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Lua,
        name: "lua",
        grammar: || tree_sitter_lua::LANGUAGE.into(),
        extensions: &["lua"],
        filenames: &[],
        interpreters: &["lua"],
        aliases: &["lua"],
        highlights: concat!(
            include_str!("../queries/lua/highlights.scm"),
            "\n",
            include_str!("../queries/lua/definitions.scm"),
        ),
        injections: "",
        textobjects: include_str!("../queries/lua/textobjects.scm"),
    },
    Entry {
        id: LanguageId::CMake,
        name: "cmake",
        grammar: || tree_sitter_cmake::LANGUAGE.into(),
        extensions: &["cmake"],
        filenames: &["CMakeLists.txt"],
        interpreters: &["cmake"],
        aliases: &["cmake"],
        highlights: concat!(
            include_str!("../queries/cmake/highlights.scm"),
            "\n",
            include_str!("../queries/cmake/definitions.scm"),
        ),
        injections: "",
        textobjects: include_str!("../queries/cmake/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Markdown,
        name: "markdown",
        grammar: || tree_sitter_md::LANGUAGE.into(),
        extensions: &["md", "markdown"],
        filenames: &[],
        interpreters: &[],
        aliases: &["markdown", "md"],
        highlights: include_str!("../queries/markdown/highlights.scm"),
        injections: include_str!("../queries/markdown/injections.scm"),
        textobjects: "",
    },
    Entry {
        id: LanguageId::MarkdownInline,
        name: "markdown.inline",
        grammar: || tree_sitter_md::INLINE_LANGUAGE.into(),
        extensions: &[],
        filenames: &[],
        interpreters: &[],
        aliases: &["markdown.inline", "markdown_inline"],
        highlights: include_str!("../queries/markdown.inline/highlights.scm"),
        injections: include_str!("../queries/markdown.inline/injections.scm"),
        textobjects: "",
    },
    Entry {
        id: LanguageId::MarkdownRustdoc,
        name: "markdown-rustdoc",
        grammar: || tree_sitter_md::LANGUAGE.into(),
        extensions: &[],
        filenames: &[],
        interpreters: &[],
        aliases: &["markdown-rustdoc"],
        highlights: include_str!("../queries/markdown/highlights.scm"),
        injections: concat!(
            include_str!("../queries/markdown/injections.scm"),
            "\n",
            include_str!("../queries/markdown/rustdoc-injections.scm"),
        ),
        textobjects: "",
    },
    Entry {
        id: LanguageId::Java,
        name: "java",
        grammar: || tree_sitter_java::LANGUAGE.into(),
        extensions: &["java"],
        filenames: &[],
        interpreters: &[],
        aliases: &["java"],
        highlights: concat!(
            include_str!("../queries/java/highlights.scm"),
            "\n",
            include_str!("../queries/java/definitions.scm"),
        ),
        injections: include_str!("../queries/java/injections.scm"),
        textobjects: include_str!("../queries/java/textobjects.scm"),
    },
    Entry {
        id: LanguageId::Toml,
        name: "toml",
        grammar: || tree_sitter_toml_ng::LANGUAGE.into(),
        extensions: &["toml"],
        filenames: &[],
        interpreters: &[],
        aliases: &["toml"],
        highlights: include_str!("../queries/toml/highlights.scm"),
        injections: "",
        textobjects: "",
    },
    Entry {
        id: LanguageId::Yaml,
        name: "yaml",
        grammar: || tree_sitter_yaml::LANGUAGE.into(),
        extensions: &["yaml", "yml"],
        filenames: &[],
        interpreters: &[],
        aliases: &["yaml", "yml"],
        highlights: include_str!("../queries/yaml/highlights.scm"),
        injections: "",
        textobjects: "",
    },
    Entry {
        id: LanguageId::Html,
        name: "html",
        grammar: || tree_sitter_html::LANGUAGE.into(),
        extensions: &["html", "htm", "xhtml"],
        filenames: &[],
        interpreters: &[],
        aliases: &["html"],
        highlights: include_str!("../queries/html/highlights.scm"),
        injections: include_str!("../queries/html/injections.scm"),
        textobjects: "",
    },
    Entry {
        id: LanguageId::Css,
        name: "css",
        grammar: || tree_sitter_css::LANGUAGE.into(),
        extensions: &["css"],
        filenames: &[],
        interpreters: &[],
        aliases: &["css"],
        highlights: include_str!("../queries/css/highlights.scm"),
        injections: "",
        textobjects: "",
    },
    Entry {
        id: LanguageId::Lean,
        name: "lean",
        grammar: || tree_sitter_lean::LANGUAGE.into(),
        extensions: &["lean"],
        filenames: &[],
        interpreters: &[],
        aliases: &["lean", "lean4"],
        highlights: tree_sitter_lean::HIGHLIGHTS_QUERY,
        injections: "",
        textobjects: include_str!("../queries/lean/textobjects.scm"),
    },
];

pub fn for_extension(extension: &str) -> Option<LanguageSpec> {
    entry_for_extension(extension).map(Entry::spec)
}

fn entry_for_extension(extension: &str) -> Option<&'static Entry> {
    let extension = extension.strip_prefix('.').unwrap_or(extension);
    LANGUAGES.iter().find(|entry| {
        entry
            .extensions
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(extension))
    })
}

pub(crate) fn for_name(name: &str) -> Option<LanguageSpec> {
    let name = name.trim();
    let name = name
        .strip_prefix("source.")
        .or_else(|| name.strip_prefix("text."))
        .unwrap_or(name);
    LANGUAGES
        .iter()
        .find(|entry| {
            entry
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(name))
        })
        .map(Entry::spec)
}

pub(crate) fn interpreter_of(first_line: &str) -> Option<&str> {
    let mut tokens = first_line.strip_prefix("#!")?.split_whitespace();
    let program = tokens.next()?;
    let program = if basename(program) == Some("env") {
        tokens.find(|token| !token.starts_with('-'))?
    } else {
        program
    };
    basename(program)
}
fn basename(program: &str) -> Option<&str> {
    Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
}
pub(crate) fn for_shebang(first_line: &str) -> Option<LanguageSpec> {
    entry_for_shebang(first_line).map(Entry::spec)
}

fn entry_for_shebang(first_line: &str) -> Option<&'static Entry> {
    let interpreter = interpreter_of(first_line)?;
    LANGUAGES
        .iter()
        .find(|entry| entry.interpreters.contains(&interpreter))
}

/// Exact basename wins over extension, which wins over the bounded shebang.
/// Non-UTF-8 filename bytes never become a lossy path used for I/O.
pub fn detect(path: &Path, first_line: Option<&str>) -> Option<LanguageSpec> {
    detect_id(path, first_line).and_then(LanguageId::spec)
}

/// [`detect`] as an identity — what an analysis key carries — without
/// touching a grammar.
pub fn detect_id(path: &Path, first_line: Option<&str>) -> Option<LanguageId> {
    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
        if let Some(entry) = LANGUAGES.iter().find(|entry| {
            entry
                .filenames
                .iter()
                .any(|filename| filename.eq_ignore_ascii_case(name))
        }) {
            return Some(entry.id);
        }
    }
    path.extension()
        .and_then(|extension| extension.to_str())
        .and_then(entry_for_extension)
        .or_else(|| first_line.and_then(entry_for_shebang))
        .map(|entry| entry.id)
}

/// The language the rope's shebang names, read from its bounded first
/// line. Detection data only: no filesystem, no full-text copy.
pub fn shebang_in(rope: &ropey::Rope) -> Option<LanguageId> {
    entry_for_shebang(&first_line_bounded(rope)).map(|entry| entry.id)
}

/// The rope's first line, capped at 256 bytes so a minified no-newline
/// blob can't turn shebang detection into a full-text copy. Assembled
/// chunk-wise, so a first line spanning rope chunks comes out whole
/// (up to the cap).
pub(crate) fn first_line_bounded(rope: &ropey::Rope) -> String {
    const CAP: usize = 256;
    // only a shebang can match — skip the copy for the common case
    if rope.len_bytes() == 0 || rope.byte(0) != b'#' {
        return String::new();
    }
    let limit = rope.len_bytes().min(CAP);
    let mut line = String::new();
    let mut byte = 0_usize;
    while byte < limit {
        let (chunk, start, ..) = rope.chunk_at_byte(byte);
        let head = chunk.get(byte.saturating_sub(start)..).unwrap_or_default();
        let stop = head.find('\n').unwrap_or(head.len());
        let take = cut_at_boundary(head, stop.min(limit.saturating_sub(byte)));
        if take == 0 {
            break; // the cap cut inside a multibyte char
        }
        line.push_str(head.get(..take).unwrap_or_default());
        if take == stop {
            break; // consumed through the newline (or the whole chunk had none)
        }
        byte = byte.saturating_add(take);
    }
    line
}

/// Largest char-boundary-aligned length of `head` that is at most `want`.
/// A byte cap can land inside a multibyte character; walking back at most
/// three bytes keeps the slice valid UTF-8.
fn cut_at_boundary(head: &str, want: usize) -> usize {
    let mut take = want.min(head.len());
    while take > 0 && !head.is_char_boundary(take) {
        take = take.saturating_sub(1);
    }
    take
}

/// Registry size and positions: the shared compiled-query table is
/// indexed by them.
pub(crate) fn count() -> usize {
    LANGUAGES.len()
}

pub(crate) fn index(id: LanguageId) -> usize {
    LANGUAGES
        .iter()
        .position(|entry| entry.id == id)
        .unwrap_or(LANGUAGES.len())
}

/// The registry name of a language (`rust`, `markdown`): what
/// `[language.<name>]` in `config.toml` uses.
pub(crate) fn name(id: LanguageId) -> Option<&'static str> {
    entry(id).map(|entry| entry.name)
}

/// Every registered language.
#[cfg(test)]
pub(crate) fn all() -> impl Iterator<Item = LanguageId> {
    LANGUAGES.iter().map(|entry| entry.id)
}

fn entry(id: LanguageId) -> Option<&'static Entry> {
    LANGUAGES.iter().find(|entry| entry.id == id)
}

#[cfg(test)]
mod tests;
