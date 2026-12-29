//! Prose and comment-block reflow (`gq{motion}`, `gqq`, Visual `gq`, `#1184`).
//!
//! Pure line-block reflow preserving blank lines, fenced code blocks,
//! indentation, Markdown list/blockquote markers with hanging indent, and
//! contiguous line-comment prefixes (`///`, `//!`, `//`, `#`, `--`, `>`),
//! executing all operand line spans in one `Editor::step` undo unit (`REFLOW-1`).

use strop_core::layout::text_width;
use strop_core::{Range, Replacement};

use crate::editor::normal::operators::Operand;
use crate::editor::transact::EditIntent;
use crate::editor::Editor;

#[derive(Debug, Clone, PartialEq, Eq)]
struct LinePrefix {
    indent: String,
    comment: &'static str,
    list_marker: Option<String>,
}

impl LinePrefix {
    fn first_line_prefix(&self, has_content: bool) -> String {
        let mut out = self.indent.clone();
        if !self.comment.is_empty() {
            out.push_str(self.comment);
            if has_content {
                out.push(' ');
            }
        }
        if let Some(marker) = &self.list_marker {
            out.push_str(marker);
        }
        out
    }

    fn continuation_prefix(&self) -> String {
        let mut out = self.indent.clone();
        if !self.comment.is_empty() {
            out.push_str(self.comment);
            out.push(' ');
        }
        if let Some(marker) = &self.list_marker {
            out.extend(std::iter::repeat_n(' ', marker.len()));
        }
        out
    }

    /// Block key used to decide whether two adjacent lines merge into one paragraph.
    fn merge_key(&self) -> (&str, &str) {
        (&self.indent, self.comment)
    }
}

fn split_indent(line: &str) -> (&str, &str) {
    let idx = line
        .bytes()
        .position(|b| b != b' ' && b != b'\t')
        .unwrap_or(line.len());
    (&line[..idx], &line[idx..])
}

fn match_comment_leader(rest: &str) -> (&'static str, &str) {
    for leader in ["///", "//!", "//", "--", "#", ">"] {
        if let Some(after) = rest.strip_prefix(leader) {
            // Only treat as comment/blockquote when followed by space, tab, or EOL
            // (or for `>` / `///` / `//!` / `//` / `--` / `#` directly before text).
            let stripped = after.strip_prefix(' ').unwrap_or(after);
            return (leader, stripped);
        }
    }
    ("", rest)
}

fn match_list_marker(body: &str) -> Option<(String, &str)> {
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = body.strip_prefix(bullet) {
            return Some((bullet.to_owned(), rest));
        }
    }
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        let tail = &body[digits..];
        if let Some(rest) = tail.strip_prefix(". ").or_else(|| tail.strip_prefix(") ")) {
            let marker_len = digits + 2;
            return Some((body[..marker_len].to_owned(), rest));
        }
    }
    None
}

fn is_fence(trimmed: &str) -> bool {
    trimmed.starts_with("```") || trimmed.starts_with("~~~")
}

fn parse_line(line: &str) -> (LinePrefix, &str) {
    let (indent, rest) = split_indent(line);
    let (comment, after_comment) = match_comment_leader(rest);
    let (list_marker, body) = match match_list_marker(after_comment) {
        Some((marker, body)) => (Some(marker), body),
        None => (None, after_comment),
    };
    (
        LinePrefix {
            indent: indent.to_owned(),
            comment,
            list_marker,
        },
        body,
    )
}

fn wrap_words(
    words: &[&str],
    first_prefix: &str,
    cont_prefix: &str,
    textwidth: usize,
    tabstop: usize,
) -> Vec<String> {
    if words.is_empty() {
        return vec![first_prefix.trim_end().to_owned()];
    }
    let limit = textwidth.max(1);
    let mut out = Vec::new();
    let mut current = String::from(first_prefix);
    let mut cur_width = text_width(&current, tabstop).get();
    let mut on_line = 0usize;

    for &word in words {
        let word_width = text_width(word, tabstop).get();
        if on_line == 0 {
            current.push_str(word);
            cur_width = cur_width.saturating_add(word_width);
            on_line = 1;
        } else if cur_width.saturating_add(1).saturating_add(word_width) <= limit {
            current.push(' ');
            current.push_str(word);
            cur_width = cur_width.saturating_add(1).saturating_add(word_width);
            on_line += 1;
        } else {
            out.push(current);
            current = String::from(cont_prefix);
            current.push_str(word);
            cur_width = text_width(&current, tabstop).get();
            on_line = 1;
        }
    }
    out.push(current);
    out
}

fn flush_block(
    out: &mut Vec<String>,
    prefix: &Option<LinePrefix>,
    words: &mut Vec<String>,
    textwidth: usize,
    tabstop: usize,
) {
    let Some(prefix) = prefix else {
        return;
    };
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    let first = prefix.first_line_prefix(!refs.is_empty());
    let cont = prefix.continuation_prefix();
    out.extend(wrap_words(&refs, &first, &cont, textwidth, tabstop));
    words.clear();
}

/// Reflow `lines` to `textwidth` columns (defaulting to 80 when `textwidth == 0`).
pub(crate) fn reflow_lines(lines: &[&str], textwidth: usize, tabstop: usize) -> Vec<String> {
    let limit = if textwidth == 0 {
        crate::config::DEFAULT_TEXTWIDTH
    } else {
        textwidth
    };
    let mut out = Vec::with_capacity(lines.len());
    let mut in_fence = false;
    let mut cur_prefix: Option<LinePrefix> = None;
    let mut cur_words: Vec<String> = Vec::new();

    for &line in lines {
        let trimmed = line.trim();
        if is_fence(trimmed) {
            flush_block(&mut out, &cur_prefix, &mut cur_words, limit, tabstop);
            cur_prefix = None;
            in_fence = !in_fence;
            out.push(line.to_owned());
            continue;
        }
        if in_fence || trimmed.is_empty() {
            flush_block(&mut out, &cur_prefix, &mut cur_words, limit, tabstop);
            cur_prefix = None;
            out.push(line.to_owned());
            continue;
        }

        let (prefix, body) = parse_line(line);
        let body_trimmed = body.trim();
        if body_trimmed.is_empty() {
            // Bare comment divider line (e.g. `///` or `#`): ends current paragraph and stays.
            flush_block(&mut out, &cur_prefix, &mut cur_words, limit, tabstop);
            cur_prefix = None;
            out.push(line.to_owned());
            continue;
        }

        let starts_new = match &cur_prefix {
            None => true,
            Some(prev) => {
                // List markers always start a new item; continuation lines matching
                // the hanging indent of a list item stay in that item.
                if prefix.list_marker.is_some() {
                    true
                } else if prev.list_marker.is_some() {
                    let expected_cont = prev.continuation_prefix();
                    let matches_cont = prefix.comment == prev.comment
                        && (prefix.indent == prev.indent
                            || format!(
                                "{}{}",
                                prefix.indent,
                                if prefix.comment.is_empty() {
                                    ""
                                } else {
                                    prefix.comment
                                }
                            )
                            .trim_end()
                                == expected_cont.trim_end());
                    !matches_cont
                } else {
                    prefix.merge_key() != prev.merge_key()
                }
            }
        };

        if starts_new {
            flush_block(&mut out, &cur_prefix, &mut cur_words, limit, tabstop);
            cur_prefix = Some(prefix);
        }
        cur_words.extend(body_trimmed.split_whitespace().map(str::to_owned));
    }

    flush_block(&mut out, &cur_prefix, &mut cur_words, limit, tabstop);
    out
}

fn effective_textwidth(editor: &Editor) -> usize {
    editor.world.config.textwidth
}

/// Apply `gq` reflow over `operands` in one `Editor::step` undo unit (`REFLOW-1`).
pub(crate) fn apply_reflow(editor: &mut Editor, operands: &[Operand]) {
    if operands.is_empty() {
        return;
    }
    let textwidth = effective_textwidth(editor);
    let tab = editor.cur_indent().tab.max(1);
    let newline = editor.newline_str().to_owned();

    // Collect merged inclusive (first_line, last_line) spans across operands.
    let mut spans: Vec<(usize, usize)> = operands
        .iter()
        .map(|op| {
            let first = editor.buf().line_of(op.range.start);
            let last = editor
                .buf()
                .line_of(
                    op.range
                        .end
                        .get()
                        .saturating_sub(1)
                        .max(op.range.start.get()),
                )
                .min(editor.buf().last_content_line());
            (first, last)
        })
        .collect();
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (s, e) in spans {
        if let Some(last) = merged.last_mut() {
            if s <= last.1.saturating_add(1) {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }

    let mut edits = Vec::new();
    let mut final_line = merged.last().map_or(0, |&(_, e)| e);
    let mut line_delta: isize = 0;

    for (first, last) in &merged {
        let start_byte = editor.buf().line_start(*first);
        let end_byte = editor.buf().line_end(*last);
        let owned: Vec<String> = (*first..=*last)
            .map(|l| {
                let s = editor.buf().line_start(l);
                let e = editor.buf().line_end(l);
                editor.buf().slice_string(Range::charwise(s, e))
            })
            .collect();
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        let reflowed = reflow_lines(&refs, textwidth, tab);
        let replacement_text = reflowed.join(&newline);
        let original_text = editor
            .buf()
            .slice_string(Range::charwise(start_byte, end_byte));
        let old_count = (last - first + 1) as isize;
        let new_count = reflowed.len() as isize;
        line_delta += new_count - old_count;
        final_line = ((*last as isize) + line_delta).max(0) as usize;
        if replacement_text != original_text {
            edits.push(Replacement::new(
                Range::charwise(start_byte, end_byte),
                replacement_text,
            ));
        }
    }

    if !edits.is_empty() {
        editor.step(editor.current(), |editor, _step| {
            editor.apply_placed(edits, EditIntent::Plain);
        });
    }

    let landing_line = final_line.min(editor.buf().last_content_line());
    let start = editor.buf().line_start(landing_line);
    let end = editor.buf().line_end(landing_line);
    let first_non_blank = (start..end)
        .find(|&at| !matches!(editor.buf().byte(at), b' ' | b'\t'))
        .unwrap_or(start);
    editor.set_head(first_non_blank);
    editor.clamp_cursor();
    editor.merge_cursors();
    editor.flash(Range::charwise(editor.head(), editor.head()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflows_plain_prose_respecting_paragraph_breaks_and_long_words() {
        let lines = &[
            "This is a very long sentence",
            "that should be reflowed cleanly into lines.",
            "",
            "Second paragraph with supercalifragilisticexpialidocious word.",
        ];
        let got = reflow_lines(lines, 30, 4);
        assert_eq!(
            got,
            vec![
                "This is a very long sentence",
                "that should be reflowed",
                "cleanly into lines.",
                "",
                "Second paragraph with",
                "supercalifragilisticexpialidocious",
                "word.",
            ]
        );
    }

    #[test]
    fn preserves_comment_prefixes_and_never_merges_different_kinds() {
        let lines = &[
            "    /// First doc comment line that is quite long",
            "    /// and continues onto the next line here.",
            "    ///",
            "    /// Second paragraph in rustdoc.",
            "    // Regular comment stays separate from doc comment.",
        ];
        let got = reflow_lines(lines, 38, 4);
        assert_eq!(
            got,
            vec![
                "    /// First doc comment line that is",
                "    /// quite long and continues onto",
                "    /// the next line here.",
                "    ///",
                "    /// Second paragraph in rustdoc.",
                "    // Regular comment stays separate",
                "    // from doc comment.",
            ]
        );
    }

    #[test]
    fn preserves_markdown_lists_hanging_indent_and_fenced_code_blocks() {
        let lines = &[
            "- first bullet item that wraps across two lines cleanly",
            "- second item",
            "```rust",
            "let very_long_code_line = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];",
            "```",
        ];
        let got = reflow_lines(lines, 32, 4);
        assert_eq!(
            got,
            vec![
                "- first bullet item that wraps",
                "  across two lines cleanly",
                "- second item",
                "```rust",
                "let very_long_code_line = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];",
                "```",
            ]
        );
    }
}
