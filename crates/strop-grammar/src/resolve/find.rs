//! One line-local scalar search for f/F/t/T and their repeats. No full-line copy.
use strop_core::{id::ByteOffset, Buffer};

pub fn find_character(
    buffer: &Buffer,
    cursor: ByteOffset,
    character: char,
    backward: bool,
    count: usize,
) -> Option<ByteOffset> {
    let line = buffer.line_of(cursor);
    let start = buffer.line_start(line);
    let end = buffer.line_end(line);
    let char_at = |position| buffer.text().char(buffer.text().byte_to_char(position));
    let mut position = buffer.clamp_boundary(cursor.get().min(end));
    let mut matched = 0;
    if backward {
        while position > start {
            let next = buffer.clamp_boundary(position.saturating_sub(1));
            if next >= position {
                break;
            }
            position = next;
            if char_at(position) == character {
                matched += 1;
                if matched == count {
                    return Some(ByteOffset::new(position));
                }
            }
        }
    } else {
        if position < end {
            position = position.saturating_add(char_at(position).len_utf8());
        }
        while position < end {
            let current = char_at(position);
            if current == character {
                matched += 1;
                if matched == count {
                    return Some(ByteOffset::new(position));
                }
            }
            position = position.saturating_add(current.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORPUS: &str = include_str!("../../corpora/vim-find.txt");

    fn unescape(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        out
    }

    /// `f`/`F` with a count from every character start, against Neovim.
    #[test]
    fn find_character_agrees_with_vim_from_every_position() {
        let mut buffer = Buffer::from_text("");
        let mut rows = 0usize;
        let mut wrong = Vec::new();
        for line in CORPUS.lines().filter(|l| !l.starts_with('#')) {
            if let Some(text) = line.strip_prefix("T\t") {
                buffer = Buffer::from_text(&unescape(text));
                continue;
            }
            let [offset, key, count, character, vim] = line.split(' ').collect::<Vec<_>>()[..]
            else {
                panic!("row {line:?}");
            };
            let character = unescape(character).chars().next().unwrap();
            let got = find_character(
                &buffer,
                ByteOffset::new(offset.parse().unwrap()),
                character,
                key == "F",
                count.parse().unwrap(),
            )
            .map_or(-1, |at| at.get() as isize);
            rows += 1;
            if got != vim.parse::<isize>().unwrap() {
                wrong.push(format!("{line}: strop {got}"));
            }
        }
        assert!(rows > 2000, "corpus must load (got {rows} rows)");
        assert!(
            wrong.is_empty(),
            "{} rows differ:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }
}
