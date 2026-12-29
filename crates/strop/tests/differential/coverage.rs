//! Every key `docs/vim-compat.md` documents appears in the corpus.
//!
//! The document is generated from the command table (`strop compat`), so it
//! is the list of what a user can type. A documented key with no case in
//! the comparison is a key nobody checks against Neovim: it fails here until
//! a case is added or [`UNCOVERED`] says why none can exist.
//!
//! "Appears" is deliberately loose: the key, spelled as the corpus spells it,
//! occurs in a case's name or key string, or in the text of a `KNOWN`
//! reason. A one-letter key is therefore satisfied by almost anything; the
//! check is for the keys and commands that no case mentions at all.

use std::collections::BTreeSet;

/// Sections whose keys have no Neovim counterpart: strop's own features
/// (acceptance scripts, #487) or machinery the comparison cannot drive.
const STROP_ONLY_SECTIONS: &[(&str, &str)] = &[
    (
        "Leader (space)",
        "the leader menu is strop's own; Neovim's space moves right",
    ),
    (
        "Panes",
        "pane keys under space are strop's; the ctrl-w and tab-page keys are checked from here too",
    ),
    ("Git", "needs a repository and git buffers; Neovim has none"),
    ("Folder", "the folder buffer is strop's own"),
    ("Pickers", "pickers are strop's own"),
    ("Command line: strop", "commands Neovim does not have"),
];

/// Documented keys with no case, each with the reason none can exist. A
/// listed key that gains a case must be removed.
const UNCOVERED: &[(&str, &str)] = &[
    // The oracle
    ("\"+P", NO_CLIPBOARD),
    ("\"+p", NO_CLIPBOARD),
    ("\"+y", NO_CLIPBOARD),
    (":bd", ONE_BUFFER),
    (":new", ONE_BUFFER),
    (":vne", ONE_BUFFER),
    ("<c-w>n", ONE_BUFFER),
    (":tabnew", ONE_BUFFER),
    (":wq", QUITS),
    (":wqa", QUITS),
    (":qa", QUITS),
    (":st", SUSPENDS),
    (":sus", SUSPENDS),
    (
        ":det",
        "detaching leaves a session server running; verified under a real PTY in tests/terminal_editor/attached_session.rs",
    ),
    ("<c-z>", SUSPENDS),
    (":h", "strop's help is its own buffer; Neovim's is a help window of another text"),
    (":ls", PAGER),
    (":marks", PAGER),
    (":mes", PAGER),
    (":reg", PAGER),
    ("<c-[>", "the same byte as Esc, which every Esc case covers; the script notation has no name for it"),
    ("<c-space>", "a terminal cannot send it to Neovim's feedkeys; completion is strop's own"),
    ("<s-tab>", "strop dedents in Insert; Neovim has no such mapping (the key is covered on the command line)"),
    ("]]", "strop's is the help buffer's section motion; Neovim's looks for a `{` in column 1"),
    ("]c", STROP_ONLY),
    ("]d", STROP_ONLY),
    ("]f", STROP_ONLY),
    ("]M", SYNTAX_TREE),
    ("]m", SYNTAX_TREE),
    ("]q", STROP_ONLY),
    ("alt-i", SYNTAX_TREE),
    ("alt-o", SYNTAX_TREE),
    ("gB", STROP_ONLY),
    ("gb", STROP_ONLY),
    ("mr", "surround is Helix's: acceptance corpus (#487)"),
    ("ms", "surround is Helix's: acceptance corpus (#487)"),
    ("gD", "language server (Reassigned): needs a server"),
    ("grn", "language server: needs a server"),
    ("grr", "language server: needs a server"),
];

const NO_CLIPBOARD: &str = "`nvim -u NONE` has no clipboard provider in the Docker image";
const ONE_BUFFER: &str =
    "the harness ends with `:w` into the fixture, so a case must end in the fixture's buffer; \
     a new, unnamed buffer or tab page has no file name to write";
const QUITS: &str = "quitting leaves nothing to observe";
const SUSPENDS: &str = "suspending stops the process via SIGTSTP; verified under a real PTY in tests/suspend_resume.rs";
const PAGER: &str = "Neovim waits at a hit-enter prompt and the next keys land in it";
const STROP_ONLY: &str = "a key with no Neovim counterpart (git, diagnostics, collections, multi-cursor): acceptance corpus (#487)";
const SYNTAX_TREE: &str = "requires a resident tree-sitter syntax tree (nvim -u NONE runs on plain text without parsers): verified in strop-syntax, strop-grammar/tests/ast_objects.rs, and strop-engine/tests/ast_objects.rs (#351)";

/// A documented key or command and where the document puts it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone)]
struct Documented {
    section: String,
    /// What the corpus would contain: `<c-w>`, `gU`, `:sort`.
    needle: String,
}

fn document() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/vim-compat.md");
    std::fs::read_to_string(path).expect("docs/vim-compat.md")
}

/// The corpus's spelling of a documented key name.
fn key_needle(name: &str) -> Option<String> {
    if let Some(letter) = name.strip_prefix("ctrl-") {
        return Some(format!("<c-{letter}>"));
    }
    let named = match name {
        "enter" => "<cr>",
        "esc" => "<esc>",
        "backspace" => "<bs>",
        "tab" => "<tab>",
        "s-tab" => "<s-tab>",
        "delete" => "<delete>",
        "left" | "right" | "up" | "down" | "home" | "end" => return Some(format!("<{name}>")),
        _ => "",
    };
    if !named.is_empty() {
        return Some(named.to_owned());
    }
    // `"xy`, `"xp`: `x` stands for a register name; the corpus uses `a`.
    if let Some(verb) = name.strip_prefix("\"x") {
        return Some(format!("\"a{verb}"));
    }
    // `f<c>`, `q<a>`, `r<c>`: the key without its argument.
    let name = name.split('<').next().unwrap_or(name);
    // Notes in braces or brackets are not keys.
    if name.is_empty() || name.starts_with(['{', '[']) && name.len() > 1 {
        return None;
    }
    Some(name.to_owned())
}

/// An ex command's needle: `:` and the part that must be typed.
fn ex_needle(token: &str) -> Option<String> {
    let rest = token.strip_prefix(':')?;
    if let Some(filter) = rest.strip_prefix("[range]") {
        // `:[range]!cmd`: the `!` is what a case must contain.
        return Some(filter.chars().take(1).collect());
    }
    let mut chars = rest.chars();
    let first = chars.next()?;
    // `:N`, `:N,M`: a range, not a command.
    if first.is_ascii_uppercase() {
        return None;
    }
    if !first.is_ascii_alphabetic() {
        return Some(format!(":{first}"));
    }
    let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    Some(format!(":{word}"))
}

fn documented() -> Vec<Documented> {
    let mut out = Vec::new();
    let mut section = String::new();
    for line in document().lines() {
        if let Some(title) = line.strip_prefix("## ") {
            title.clone_into(&mut section);
            continue;
        }
        let Some(group) = line
            .strip_prefix("- `✓ ")
            .and_then(|rest| rest.split_once('`'))
            .map(|(group, _)| group)
        else {
            continue;
        };
        if STROP_ONLY_SECTIONS.iter().any(|(name, _)| *name == section) {
            // Panes: only the keys Neovim has are checked.
            if section != "Panes" {
                continue;
            }
        }
        let mut tokens = group.split_whitespace();
        let Some(first) = tokens.next() else { continue };
        if section == "Panes" && first == "space" {
            continue;
        }
        let mut push = |needle: Option<String>| {
            if let Some(needle) = needle {
                out.push(Documented {
                    section: section.clone(),
                    needle,
                });
            }
        };
        if first.starts_with(':') {
            // An ex line lists commands; the rest are arguments.
            push(ex_needle(first));
            for token in tokens.filter(|token| token.starts_with(':')) {
                push(ex_needle(token));
            }
        } else if first == "ctrl-w" {
            push(Some("<c-w>".to_owned()));
            for token in tokens.filter(|token| !matches!(*token, "/" | "—")) {
                push(key_needle(token).map(|key| format!("<c-w>{key}")));
            }
        } else {
            for token in std::iter::once(first).chain(tokens) {
                if token == "/" {
                    continue;
                }
                push(key_needle(token));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn every_documented_key_has_a_case() {
    let mut haystack = String::new();
    for run in super::corpus() {
        haystack.push_str(&run.name);
        haystack.push('\n');
        haystack.push_str(&run.keys);
        haystack.push('\n');
    }
    for (_, reason) in super::divergences::KNOWN {
        haystack.push_str(reason);
        haystack.push('\n');
    }
    let documented = documented();
    assert!(
        documented.len() > 200,
        "parsed only {} documented keys; did vim-compat.md change shape?",
        documented.len()
    );
    let uncovered: BTreeSet<&str> = documented
        .iter()
        .filter(|key| !haystack.contains(&key.needle))
        .map(|key| key.needle.as_str())
        .collect();
    let listed: BTreeSet<&str> = UNCOVERED.iter().map(|(key, _)| *key).collect();
    let missing: Vec<&&str> = uncovered.difference(&listed).collect();
    assert!(
        missing.is_empty(),
        "documented in docs/vim-compat.md with no differential case (add one, \
         or list it in coverage::UNCOVERED with a reason): {missing:?}"
    );
    let stale: Vec<&&str> = listed.difference(&uncovered).collect();
    assert!(
        stale.is_empty(),
        "listed in coverage::UNCOVERED but a case covers it now: {stale:?}"
    );
}
