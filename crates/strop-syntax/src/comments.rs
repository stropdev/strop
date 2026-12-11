use crate::languages::LanguageId;
use std::path::Path;
use strop_core::{Buffer, Range, Replacement};

/// Line-comment token used by visual Ctrl-C. Block-only languages have no
/// line toggle; callers report that limitation rather than rewriting delimiters.
pub(crate) fn line_comment(language: LanguageId) -> Option<&'static str> {
    use LanguageId::*;
    match language {
        Rust | JavaScript | TypeScript | Tsx | Go | C | Cpp | Json | Java => Some("//"),
        Python | Bash | Fish | CMake | Toml | Yaml => Some("#"),
        Lean | Lua => Some("--"),
        Css | Html | Markdown | MarkdownInline | MarkdownRustdoc => None,
    }
}

/// Toggle complete selected lines using the source language's line token.
/// Returns one non-overlapping edit batch, or a visible refusal before editing.
pub fn toggle(
    path: Option<&Path>,
    buffer: &Buffer,
    selected: Range,
) -> Result<Vec<Replacement>, String> {
    let Some(path) = path else {
        return Err("comment toggle needs a recognized file language".into());
    };
    let first = buffer.line_text(0);
    let first = first.lines().next().unwrap_or("").to_owned();
    let Some(language) = crate::languages::detect(path, Some(&first)) else {
        return Err("comment toggle needs a recognized file language".into());
    };
    let Some(token) = line_comment(language.id) else {
        return Err(format!("{} has no line-comment token", language.name));
    };
    let first = buffer.line_of(selected.start.get());
    let last = buffer.line_of(selected.end.get().saturating_sub(1));
    let mut lines = Vec::new();
    for line in first..=last {
        let start = buffer.line_start(line);
        let content = buffer.line_text(line);
        let content = content.trim_end_matches(['\r', '\n']).to_owned();
        let indent = content
            .len()
            .saturating_sub(content.trim_start_matches([' ', '\t']).len());
        lines.push((start, content, indent));
    }
    let uncomment = lines
        .iter()
        .filter(|(_, content, _)| !content.trim().is_empty())
        .all(|(_, content, indent)| {
            content
                .get(*indent..)
                .is_some_and(|rest| rest.starts_with(token))
        });
    let mut edits = Vec::new();
    for (start, content, indent) in lines {
        if content.trim().is_empty() {
            continue;
        }
        if uncomment {
            let at = start.saturating_add(indent);
            let mut end = at.saturating_add(token.len());
            if content.as_bytes().get(indent.saturating_add(token.len())) == Some(&b' ') {
                end = end.saturating_add(1);
            }
            edits.push(Replacement::new(Range::charwise(at, end), ""));
        } else {
            let at = start.saturating_add(indent);
            edits.push(Replacement::new(
                Range::charwise(at, at),
                format!("{token} "),
            ));
        }
    }
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncomment_removes_token_and_optional_space_independently() {
        let buffer = Buffer::from_text("// one\r\n//two\r\n");
        let edits = toggle(
            Some(Path::new("example.rs")),
            &buffer,
            Range::linewise(0, buffer.len_bytes()),
        )
        .unwrap();
        let ranges: Vec<_> = edits
            .iter()
            .map(|edit| {
                (
                    edit.range.start.get(),
                    edit.range.end.get(),
                    edit.text.as_str(),
                )
            })
            .collect();
        assert_eq!(ranges, [(0, 3, ""), (8, 10, "")]);
    }

    fn edits(text: &str) -> Vec<(usize, usize, String)> {
        let buffer = Buffer::from_text(text);
        toggle(
            Some(Path::new("example.rs")),
            &buffer,
            Range::linewise(0, buffer.len_bytes()),
        )
        .unwrap()
        .iter()
        .map(|edit| {
            (
                edit.range.start.get(),
                edit.range.end.get(),
                edit.text.clone(),
            )
        })
        .collect()
    }

    #[test]
    fn commenting_goes_after_each_lines_indent_and_skips_blank_lines() {
        assert_eq!(
            edits("  one\n\n\ttwo\nthree\n"),
            [
                (2, 2, "// ".to_owned()),
                (8, 8, "// ".to_owned()),
                (12, 12, "// ".to_owned())
            ]
        );
    }

    #[test]
    fn uncommenting_ignores_blank_lines_and_takes_one_space_at_most() {
        assert_eq!(
            edits("  // one\n\n\t//two\n// // three\n"),
            [
                (2, 5, String::new()),
                (11, 13, String::new()),
                (17, 20, String::new())
            ]
        );
    }

    #[test]
    fn one_uncommented_line_makes_the_whole_selection_commented() {
        let all = edits("// a\nb\n");
        assert_eq!(all, [(0, 0, "// ".to_owned()), (5, 5, "// ".to_owned())]);
    }
}
